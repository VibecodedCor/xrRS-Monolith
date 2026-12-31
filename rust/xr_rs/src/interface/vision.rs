//! The frames around the people that binoculars and some scopes show (`CUIBinocularsVision`, which scripts make too): who gets one, when
//! it has reached its target, and which color it gets then. Where a frame is comes from [`crate::gear::optics`].

#![allow(clippy::missing_safety_doc)]

use super::game_host::mind;
use super::native;
use super::own::{Base, Held, Own, What};
use super::page::{Control, Kind, Owned, Settings};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::gear::optics::{is_behind, Frame};
use crate::handles::{Sound, TWO_D};
use crate::math::{color::argb, color::subst_alpha, Rect, Vec2};
use core::cell::{Cell, UnsafeCell};
use crate::engine_device::data;
use crate::npc_memory::mind::World;
use crate::object::{Kind as Part, Object};
use crate::scripts::owners::Carrier;
use crate::{creatures, whole};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

type Name = *const c_char;

/// `SOUND_TYPE_NO_SOUND`: creatures do not hear it.
const NO_KIND: u32 = 0;

/// What scripts and weapons set
#[derive(Clone, Copy)]
pub struct Look {
    pub color: u32,
    pub friend: u32,
    pub neutral: u32,
    pub enemy: u32,
    pub speed: f32,
    zoom: f32,
    zoom_radius: f32,
    size: Vec2,
}

unsafe fn find(id: u16) -> Option<Object> {
    whole::game().find_any(id)
}
/// Whom the player sees right now
unsafe fn people_seen(player: Object) -> Vec<u16> {
    let mind = mind(player);
    let all: Vec<usize> = mind.shared().map_or_else(Vec::new, |shared| shared.look(|lists| lists.seen.iter().map(|seen| seen.memory.object).collect()));
    let is_seen = |&it: &usize| it != 0 && mind.sees(it, true, World::of(mind));
    all.into_iter().filter(is_seen).filter_map(|it| Object::new(it as *mut c_void)).map(Object::id).collect()
}
/// `ALife::ERelationType` of somebody to the player. None for mutants and everybody else who can like nobody
unsafe fn relation(who: Object) -> Option<u32> {
    let other = Carrier::of(who).filter(|_| !who.is(Part::BaseMonster))?;
    Some(other.relation(&Carrier::of(creatures::player()?)?))
}

/// The frame around somebody
struct Mark {
    id: u16,
    window: Owned,
    /// Left and right above, then below
    corners: [Control; 4],
    rect: Cell<Rect>,
    has_target: Cell<bool>,
}

impl Mark {
    unsafe fn new(id: u16, pictures: &[CString; 4], look: &Look) -> Mark {
        let window = Owned::new(Kind::Window);
        let corner = |picture: &CString| {
            let c = Control::alone(Kind::Static);
            c.picture(picture);
            c.place(Vec2::ZERO);
            c.resize(look.size);
            c.center();
            c.stretch_picture(true);
            c
        };
        let corners = pictures.each_ref().map(|p| corner(p));
        let [left_above, right_above, left_below, right_below] = corners;
        [left_above, left_below, right_above, right_below].into_iter().for_each(|c| window.0.attach(c));
        let mark = Mark { id, window, corners, rect: Cell::new(Rect::new(0.0, 0.0, 1024.0, 768.0)), has_target: Cell::new(false) };
        mark.tint(subst_alpha(look.color, 128));
        mark
    }

    unsafe fn tint(&self, color: u32) {
        self.corners.iter().for_each(|c| c.tint(color));
    }

    /// Returns whether it has just reached its target.
    unsafe fn update(&self, look: &Look) -> bool {
        self.window.0.show(false);
        let Some((object, bounds)) = find(self.id).and_then(|it| Some((it, it.bounds()?))) else { return false };
        let device = &*data();
        let mut frame: Frame = core::mem::zeroed();
        (frame.low, frame.high, frame.place) = (bounds.min, bounds.max, object.place());
        (frame.camera, frame.time) = (device.numbers.full, device.time.delta);
        [frame.width, frame.height] = crate::graphics::renderer::size();
        (frame.zoom, frame.zoom_radius, frame.speed) = (look.zoom, look.zoom_radius, look.speed);
        frame.least_size = look.size;
        frame.locked = self.has_target.get() as u32;
        frame.rect = self.rect.get();
        frame.decide();
        if frame.is_seen == 0 {
            return false;
        }
        self.rect.set(frame.rect);
        let locks = !self.has_target.get() && frame.locks != 0;
        if locks {
            self.has_target.set(true);
            const FRIEND: u32 = 0;
            const NEUTRAL: u32 = 1;
            const ENEMY: u32 = 2;
            self.tint(match relation(object) {
                Some(ENEMY) => look.enemy,
                Some(NEUTRAL) => look.neutral,
                Some(FRIEND) => look.friend,
                _ => subst_alpha(look.color, 255),
            });
        }
        let Rect { x1, y1, x2, y2 } = frame.rect;
        for (corner, at) in self.corners.iter().zip([(x1, y1), (x2, y1), (x1, y2), (x2, y2)]) {
            corner.place(Vec2::new(at.0, at.1));
        }
        self.window.0.show(true);
        locks
    }
}

struct Vision {
    pictures: [CString; 4],
    look: UnsafeCell<Look>,
    marks: RefCell<Vec<Mark>>,
    /// When somebody is found, and when a frame has reached its target
    sounds: RefCell<[Option<Sound>; 2]>,
}

impl Vision {
    fn play(&self, which: usize) {
        if let Some(sound) = &self.sounds.borrow()[which] {
            // SAFETY: it belongs to nobody
            unsafe { sound.play_by(null_mut(), TWO_D) };
        }
    }
    unsafe fn look_around(&self, window: Control) {
        let look = &*self.look.get();
        let Some(player) = creatures::player() else { return };
        let camera = (*data()).numbers.direction;
        let mut seen = people_seen(player);
        seen.retain(|&id| {
            let who = find(id).filter(|who| who.is(Part::EntityAlive));
            who.is_some_and(|who| creatures::health(who) > 0.0 && !is_behind(who.position(), player.position(), camera))
        });
        for &id in &seen {
            if !self.marks.borrow().iter().any(|m| m.id == id) {
                let mark = Mark::new(id, &self.pictures, look);
                window.attach(mark.window.0);
                self.marks.borrow_mut().push(mark);
                self.play(0);
            }
        }
        self.marks.borrow_mut().retain(|m| seen.contains(&m.id));
        for mark in self.marks.borrow().iter() {
            if mark.update(look) {
                self.play(1);
            }
        }
    }
}

impl Own for Vision {
    fn what(&self) -> What {
        What::Vision
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        if !shown {
            let old = self.marks.take();
            drop(old);
        }
    }
    unsafe fn update(&self, base: Base) {
        self.look_around(base.control());
    }
}

/// `pictures`: of the corners, left and right above, then below
pub unsafe fn make(pictures: [CString; 4], size: Vec2) -> Face {
    let on = |[r, g, b]: [u32; 3]| argb(0x80, r, g, b);
    let look = Look {
        color: argb(255, 178, 178, 178),
        friend: on([0, 0xff, 0]),
        neutral: on([0xff, 0xff, 0x80]),
        enemy: on([0xff, 0, 0]),
        speed: 8.0,
        zoom: 1.0,
        zoom_radius: 0.0,
        size,
    };
    let own = Vision { pictures, look: UnsafeCell::new(look), marks: RefCell::default(), sounds: RefCell::default() };
    native::make_with(Kind::Window, Held::new(Kind::Window, Rc::new(own)), 0.0)
}
/// As a section of the settings says
pub unsafe fn make_of(section: &CStr) -> Face {
    let pictures = [c"ui_binoculars_vision_lt", c"ui_binoculars_vision_rt", c"ui_binoculars_vision_lb", c"ui_binoculars_vision_rb"];
    let w = make(pictures.map(CStr::to_owned), Vec2::new(11.0, 11.0));
    let settings = Settings(section);
    look(w).speed = settings.number(c"vis_frame_speed");
    look(w).color = settings.fine_color(c"vis_frame_color");
    for (is_target, line) in [(false, c"found_snd"), (true, c"catch_snd")] {
        set_sound(w, is_target, if settings.has(line) { settings.text(line) } else { c"" });
    }
    w
}
/// What scripts and weapons may change at any time
pub unsafe fn look<'a>(w: Face) -> &'a mut Look {
    let own = Held::own::<Vision>(native::held(w));
    &mut *own.look.get()
}
pub unsafe fn set_sound(w: Face, is_target: bool, file: &CStr) {
    let own = Held::own::<Vision>(native::held(w));
    let sound = (!file.is_empty() && file != c"none").then(|| Sound::of_kind(file, NO_KIND));
    own.sounds.borrow_mut()[is_target as usize] = sound;
}

// ---- for weapons, declared in src/xrGame/xr_rs_vision.h ----

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_vision_of(section: Name) -> Face {
    make_of(CStr::from_ptr(section))
}
/// The screen is magnified around its center, in a circle of this radius, in heights of the screen.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_vision_zoom(w: Face, zoom: f32, radius: f32) {
    (look(w).zoom, look(w).zoom_radius) = (zoom, radius);
}
