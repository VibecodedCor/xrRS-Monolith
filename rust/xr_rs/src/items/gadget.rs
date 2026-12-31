//! What the devices in the hand do that find or show something: the four detectors and the dosimeter. A
//! [`super::device`] has one of these and calls it at each step.
//! What all devices have in common is in [`super::devices`], what a detector finds in [`super::finder`], and the rules are in [`crate::anomalies::detectors`].

use super::finder::{screen_place, Finds};
use super::hand_calls::Hand;
use super::held_item::{hang, HeldItem, Points};
use super::on_screen::Hands;
use crate::anomalies::artefact;
use crate::anomalies::detectors::{direction, flash_end, Look, Needle};
use crate::graphics::animation::walk::Instance;
use crate::graphics::hands as models;
use crate::handles::{kind, Colors, Light};
use crate::interface::device_screen::Screen;
use crate::math::color::Color;
use crate::math::{Matrix, Vec3};
use crate::mutants::settings::needed;
use crate::object::Object;
use crate::weather_config::{Config, Section};
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use std::sync::OnceLock as OnceCell;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// It only lies in the hand.
    Nothing,
    /// A lamp and beeps
    Simple,
    /// A needle and beeps
    Advanced,
    /// A screen with artefacts
    Elite,
    /// And with anomalies
    Scientific,
    Dosimeter,
}

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// A frame in that it works
pub(super) struct Now {
    /// Where the device is, and who looks at it
    pub at: Vec3,
    pub eyes: Vec3,
    /// In milliseconds and in seconds, and since the last frame
    pub time: u32,
    pub seconds: f32,
    pub passed: f32,
}

/// `setup_firedeps`: where its lamps are. It is in the hands.
pub(super) fn points_of(hand: Hand) -> Points {
    let nowhere = Vec3::ZERO;
    let mut to = Points { particles: Matrix::IDENTITY, muzzle: nowhere, muzzle_2: nowhere, dir: nowhere, shells: nowhere, silencer: nowhere };
    let hands = Hands::now().expect("there are no hands");
    // SAFETY: nobody takes it out of them meanwhile.
    unsafe { HeldItem::points_now(hand.on_screen(), hands, &mut to) };
    to
}

/// What is to be seen on it. It is there from the first time in the hands.
enum Face {
    /// It shines until then, 0 if it does not. The lamps are made in the first frame in the hands.
    Lamp { until: Cell<u32>, lamps: OnceCell<Lamps> },
    /// The bone, once it was in the hands
    Needle(Cell<u16>),
    /// And where that is, from its bone
    Screen(Screen, Matrix),
}

/// `CUIArtefactDetectorSimple`: one shines while it beeps, the other always
struct Lamps {
    flash: Light,
    works: Light,
    flash_bone: u16,
    colors: Option<Colors>,
}

/// It stays where it is once it was in the hands, because a bone knows it.
pub struct Gadget {
    kind: Kind,
    hand: Hand,
    object: Object,
    range: Cell<f32>,
    /// How near an artefact has to be to come into sight
    sight: Cell<f32>,
    artefacts: Option<Box<Finds>>,
    zones: Option<Box<Finds>>,
    face: OnceCell<Face>,
    /// From the eyes to the artefact that the needle shows, 0 for none
    target: Cell<Vec3>,
    needle: Cell<f32>,
}

impl Gadget {
    pub(super) fn new(kind: Kind, hand: Hand, object: Object) -> Gadget {
        let best = match kind {
            Kind::Simple => Some(1),
            Kind::Advanced => Some(2),
            Kind::Elite | Kind::Scientific => Some(3),
            Kind::Nothing | Kind::Dosimeter => None,
        };
        Gadget {
            kind,
            hand,
            object,
            range: Cell::new(0.0),
            sight: Cell::new(0.0),
            artefacts: best.map(|best| Finds::new(Some(best))),
            zones: (kind == Kind::Scientific).then(|| Finds::new(None)),
            face: OnceCell::new(),
            target: Cell::new(Vec3::ZERO),
            needle: Cell::new(0.0),
        }
    }

    /// `Load`
    pub(super) fn read(&self, from: &Section) {
        let Some(artefacts) = &self.artefacts else { return };
        self.range.set(needed(from, c"af_radius"));
        self.sight.set(needed(from, c"af_vis_radius"));
        artefacts.read(from, c"af");
        if let Some(zones) = &self.zones {
            zones.read(from, c"zone");
        }
    }

    /// `shedule_Update`: `at` is where its owner is.
    pub(super) fn looks_around(&self, at: &Vec3, works: bool) {
        for (finds, looks) in [(&self.artefacts, works), (&self.zones, true)] {
            if let (Some(finds), true) = (finds, looks) {
                finds.look_around(at, self.range.get());
            }
        }
    }

    /// `OnH_B_Independent`
    pub(super) fn is_dropped(&self) {
        [&self.artefacts, &self.zones].into_iter().flatten().for_each(|finds| finds.clear());
    }

    // ---- in the hands ----

    /// `on_a_hud_attach`. `from` is the section of the device.
    pub(super) fn is_taken(&self, from: &Section) {
        if self.kind == Kind::Nothing {
            return;
        }
        let screen = |screen| Face::Screen(screen, screen_place(from));
        self.face.get_or_init(|| match self.kind {
            Kind::Simple => Face::Lamp { until: Cell::new(0), lamps: OnceCell::new() },
            Kind::Elite => screen(Screen::detector(c"elite")),
            Kind::Scientific => screen(Screen::detector(c"scientific")),
            Kind::Dosimeter => screen(Screen::dosimeter()),
            _ => Face::Needle(Cell::new(NO_BONE)),
        });
        if self.kind == Kind::Advanced {
            let bone = self.bone(c"screen_bone");
            if let Some(Face::Needle(kept)) = self.face.get() {
                kept.set(bone);
            }
            let whom = core::ptr::from_ref(self).cast_mut().cast();
            unsafe {
                models::tie(self.body(), bone, models::CUSTOM, turn_needle, whom, false);
                self.needle.set((*models::bone(self.body(), bone)).hpb().0);
            }
        }
    }

    /// `on_b_hud_detach`
    pub(super) fn is_put_away(&self) {
        if self.kind == Kind::Advanced {
            unsafe { models::untie(self.body(), self.bone(c"screen_bone")) };
        }
    }

    /// `ResetUI`, when it is switched off
    pub(super) fn shows_nothing(&self) {
        self.target.set(Vec3::ZERO);
        if let Some(Face::Screen(screen, _)) = self.face.get() {
            screen.clear();
        }
    }

    /// What the hands have of it
    fn held(&self) -> *mut HeldItem {
        self.hand.on_screen()
    }

    /// Its model in the hands
    fn body(&self) -> models::Bones {
        unsafe { (*self.held()).bones.cast() }
    }

    fn bone(&self, name: &CStr) -> u16 {
        unsafe { models::find(self.body(), name.as_ptr()) }
    }

    fn show(&self, bone: u16, seen: bool) {
        unsafe { models::show(self.body(), bone, seen, true) }
    }

    pub(super) fn is_in_hands(&self) -> bool {
        self.hand.is_on_screen()
    }

    /// The section of its model for the hands. SAFETY: only for as long as the device is in the hands.
    unsafe fn hands<'a>(&self, config: &'a Config) -> Section<'a> {
        Section::new(config, unsafe { (*self.held()).section() })
    }

    // ---- while it works ----

    /// `UpdateWork`
    pub(super) fn works(&self, now: &Now, config: &Config) {
        self.shows_nothing();
        match self.kind {
            Kind::Nothing | Kind::Dosimeter => {}
            Kind::Simple | Kind::Advanced => self.beeps(now),
            Kind::Elite | Kind::Scientific => self.shows_signs(now),
        }
        match self.face.get() {
            Some(Face::Lamp { until, lamps }) if self.is_in_hands() => self.shines(until, lamps, now, config),
            Some(Face::Needle(bone)) if self.is_in_hands() => self.turns_needle(bone.get(), now),
            Some(Face::Screen(screen, _)) => screen.update(),
            _ => {}
        }
    }

    /// Looks at an artefact in range, and lets it be seen if it is near enough. `nearest`: how far the nearest one is until now
    fn look_at(&self, finds: &Finds, thing: *mut c_void, now: &Now, nearest: &mut f32) -> Look {
        let artefact = finds.artefact(thing);
        let mut look = Look {
            detector: now.at,
            artefact: artefact.at,
            carried: artefact.carried as u32,
            can_hide: artefact.can_hide as u32,
            sight: self.sight.get(),
            nearest: *nearest,
            ..Look::default()
        };
        look.decide();
        *nearest = look.nearest;
        if look.appears != 0 {
            unsafe { artefact::is_found(Object::new(thing).expect("an artefact that was found")) };
        }
        look
    }

    /// `UpdateAf` of the two that beep
    fn beeps(&self, now: &Now) {
        let Some(finds) = &self.artefacts else { return };
        let (mut distance, mut which) = (f32::MAX, None);
        for (i, thing) in finds.things().enumerate() {
            let is_nearest = self.look_at(finds, thing, now, &mut distance).is_nearest != 0;
            if is_nearest || which.is_none() {
                which = Some(i);
            }
        }
        // The first one, if all of them are carried
        let Some(which) = which else { return };
        if self.kind == Kind::Advanced {
            if let Some(thing) = finds.thing(which) {
                self.target.set(direction(now.eyes, finds.artefact(thing).at));
            }
        }
        let beep = finds.beep(which, distance, self.range.get(), now.passed);
        if beep.beeps != 0 {
            let kind = finds.kind(which);
            finds.play(kind, self.object.address());
            if self.kind == Kind::Simple {
                self.flashes(Some(flash_end(now.time, beep.part)));
            }
            finds.set_pitch(kind, beep.pitch);
        }
    }

    /// `UpdateAf` of the two with a screen
    fn shows_signs(&self, now: &Now) {
        let (Some(finds), Some(Face::Screen(screen, _))) = (&self.artefacts, self.face.get()) else { return };
        let object = |thing| Object::new(thing).expect("something that was found");
        let name = |thing| object(thing).section();
        let mut nearest = f32::MAX;
        for thing in finds.things() {
            let look = self.look_at(finds, thing, now, &mut nearest);
            if look.counts != 0 {
                let name = name(thing);
                let sign = if self.kind == Kind::Elite { c"af_sign" } else { name.c_str().unwrap_or_default() };
                screen.show(look.artefact, sign);
            }
        }
        for thing in self.zones.iter().flat_map(|zones| zones.things()) {
            screen.show(object(thing).position(), name(thing).c_str().unwrap_or_default());
        }
    }

    /// `Flash`: until then, or not any more
    fn flashes(&self, end: Option<u32>) {
        let Some(Face::Lamp { until, lamps }) = self.face.get() else { return };
        let Some(lamps) = lamps.get() else { return };
        if !self.is_in_hands() {
            return;
        }
        self.show(lamps.flash_bone, end.is_some());
        until.set(end.unwrap_or(0));
        if end.is_some() != lamps.flash.shines() {
            lamps.flash.shine(end.is_some());
        }
    }

    /// `CUIArtefactDetectorSimple::update`
    fn shines(&self, until: &Cell<u32>, lamps: &OnceCell<Lamps>, now: &Now, config: &Config) {
        // SAFETY: it is in the hands.
        let lamps = lamps.get_or_init(|| self.new_lamps(&unsafe { self.hands(config) }));
        if until.get() != 0 && until.get() < now.time {
            self.flashes(None);
        }
        let points = points_of(self.hand);
        let (flash, works) = (points.muzzle, points.muzzle_2);
        if lamps.flash.shines() {
            lamps.flash.move_to(&flash);
        }
        lamps.works.move_to(&works);
        if !lamps.works.shines() {
            lamps.works.shine(true);
        }
        if let Some(colors) = &lamps.colors {
            lamps.works.set_color(&Color::from_windows(colors.at(now.seconds)));
        }
    }

    /// `setup_internals`
    fn new_lamps(&self, from: &Section) -> Lamps {
        let lamp = |range| {
            let light = Light::new();
            light.set_shadow(false);
            light.set_kind(kind::POINT);
            light.set_range(needed(from, range));
            light.set_in_hands(true);
            light
        };
        let (flash, works) = (lamp(c"flash_light_range"), lamp(c"onoff_light_range"));
        let (flash_bone, works_bone) = (self.bone(c"light_bone_2"), self.bone(c"light_bone_1"));
        self.show(flash_bone, false);
        self.show(works_bone, true);
        Lamps { flash, works, flash_bone, colors: Colors::find(c"det_on_off") }
    }

    /// `CUIArtefactDetectorAdv::update`
    fn turns_needle(&self, bone: u16, now: &Now) {
        if bone == NO_BONE {
            return;
        }
        let detector = unsafe { (*self.held()).place };
        let mut needle = Needle { detector, target: self.target.get(), passed: now.passed, angle: self.needle.get(), visible: 0 };
        needle.decide();
        self.needle.set(needle.angle);
        let seen = needle.visible != 0;
        if seen != unsafe { models::is_seen(self.body(), bone) } {
            self.show(bone, seen);
        }
    }

    /// `render_item_3d_ui`
    pub(super) fn draws(&self, config: &Config) {
        let Some(Face::Screen(screen, from_bone)) = self.face.get() else { return };
        let is_detector = self.kind != Kind::Dosimeter;
        // SAFETY: only what is in the hands is drawn.
        let other = is_detector.then(|| unsafe { self.hands(config) }.ask_name(c"detector_ui_bone", false)).flatten();
        let bone = self.bone(other.unwrap_or(c"cover"));
        let place = unsafe { hang(&(*self.held()).place, &*models::bone(self.body(), bone), from_bone) };
        screen.draw(&place, if is_detector { self.range.get() } else { 0.0 });
    }
}

/// [`Gadget::is_taken`] gave it the detector, which takes it back before it leaves the hands.
unsafe extern "C-unwind" fn turn_needle(bone: *mut Instance) {
    let gadget = &*(*bone).callback_param().cast::<Gadget>();
    let place = bone.cast::<Matrix>(); // the matrix comes first
    place.write_unaligned(place.read_unaligned().mul_43(&Matrix::rotate_y(Needle::shown(gadget.needle.get()))));
}
