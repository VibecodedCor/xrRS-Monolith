//! Rockets and grenades from launchers, Rust as a whole ([`crate::whole`]): the numbers of the engine and the light, from where and how fast
//! one starts, who has fired it, how it flies and pushes its body, where it has touched something, how it explodes, and what is seen and
//! heard of it. From `CExplosiveRocket` and `CCustomRocket`. The rules are in [`crate::gear::rockets`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, which is there as long as its rocket is used.

use super::explosion;
use super::explosive::Charge;
use crate::engine_device::{data, is_level_ready};
use crate::gear::rockets::{self, BackOut, Body, Flame, Push, COLLIDED, FLYING, INACTIVE, MOVE_EFFECTS, RUN_ENGINE};
use crate::handles::{Light, Particles, Sound, LOOPED};
use crate::math::color::Color;
use crate::math::{Matrix, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::object::Object;
use crate::physics::made;
use crate::physics::hands::{self, Contact, Toucher};
use crate::physics::objects::{Own, Updated};
use crate::weather_config::Section;
use crate::whole::{is, Deed, Me, What, Whole};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::addr_of_mut;
use std::ffi::CString;
use std::sync::Mutex;

pub struct Rocket {
    start: Matrix,
    velocity: Vec3,
    spin: Vec3,
    touched_at: Vec3,
    explodes_at: f32,
    /// [`rockets::INACTIVE`] and the like
    state: u32,
    /// Milliseconds that are left
    burns: i32,
    /// Fired, not only dropped
    pub(super) launched: bool,
    has_engine: bool,
    touched: bool,
    /// The one in whose hands the launcher was
    pub(super) owner: Option<Object>,

    me: Me,
    object: Object,
    /// What its class has of the explosion
    pub(super) blast: Charge,
    /// The world of the physics tells it of each step while the engine burns.
    steps: Updated,
    /// Milliseconds
    burns_for: i32,
    /// In a second
    impulse: f32,
    impulse_up: f32,
    seen: Seen,
}

/// The addresses of all objects that are rockets, and of what they have here. What touches one may be another one.
static ALL: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn all() -> std::sync::MutexGuard<'static, Vec<(usize, usize)>> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// The rocket that an object is
pub(super) fn rocket_of(object: Option<Object>) -> Option<*mut Rocket> {
    let object = object?.address() as usize;
    all().iter().find(|one| one.0 == object).map(|one| one.1 as *mut Rocket)
}

static OWN: Own = Own { tune: |r| unsafe { (*r.cast::<Rocket>()).push() }, update: |_| {}, forget: |_, _| {} };

const ENGINE_PARTICLES: usize = 0;
const FLIGHT_PARTICLES: usize = 1;

/// What is seen and heard of it while it flies
struct Seen {
    /// Color and range of its light, if it has one
    shines: Option<(Color, f32)>,
    light: Option<Light>,
    sound: Option<Sound>,
    names: [Option<CString>; 2],
    particles: [Option<Particles>; 2],
    /// Of the flame in the last frame
    speed: Vec3,
}

impl Seen {
    fn new() -> Seen {
        Seen { shines: None, light: None, sound: None, names: [None, None], particles: [None, None], speed: Vec3::ZERO }
    }

    /// `reinit`
    fn begins(&mut self) {
        let light = Light::new();
        light.set_shadow(true);
        self.light = Some(light);
        self.particles = [None, None];
        self.speed = Vec3::ZERO;
    }

    fn own_light(&self) -> Option<(&Light, &(Color, f32))> {
        self.light.as_ref().zip(self.shines.as_ref())
    }

    fn goes_dark(&self) {
        if let Some((light, _)) = self.own_light() {
            light.shine(false);
        }
    }

    /// `UpdateParticles`: the sound goes along, and the flame and the smoke are behind it.
    fn follow(&mut self, place: &Matrix, now: Vec3) {
        if let Some(sound) = self.sound.as_ref().filter(|sound| sound.plays()) {
            sound.move_to(&place.c);
        }
        if self.particles.iter().all(Option::is_none) {
            return;
        }
        let mut flame = Flame { place: *place, speed: self.speed, now };
        flame.decide();
        self.speed = flame.speed;
        for particles in self.particles.iter().flatten() {
            particles.move_to(&flame.place, &flame.speed);
        }
    }

    /// `StartEngineParticles`, `StartFlyParticles`
    fn smokes(&mut self, which: usize, place: &Matrix, now: Vec3) {
        let Some(name) = &self.names[which] else { return };
        self.particles[which] = Some(Particles::new(name, false));
        self.follow(place, now);
        if let Some(particles) = &self.particles[which] {
            particles.play();
        }
    }

    /// The last of it stays until its end.
    fn burns_out(&mut self, which: usize) {
        if let Some(particles) = self.particles[which].take() {
            particles.fade_away();
        }
    }
}

impl Rocket {
    /// `reload`
    fn read(&mut self, from: &Section) {
        self.state = INACTIVE;
        self.has_engine = needed(from, c"engine_present");
        if self.has_engine {
            self.burns_for = needed(from, c"engine_work_time");
            self.impulse = needed(from, c"engine_impulse");
            self.impulse_up = needed(from, c"engine_impulse_up");
        }
        self.seen.shines = needed::<bool>(from, c"lights_enabled").then(|| {
            let [r, g, b] = needed(from, c"trail_light_color");
            (Color { r, g, b, a: 1.0 }, needed(from, c"trail_light_range"))
        });
        // What the config does not name stays as it was. SAFETY: texts of a config are there while it is read.
        let text = |key| if_there::<*const c_char>(from, key).filter(|text| !text.is_null()).map(|text| unsafe { CStr::from_ptr(text) });
        for (name, key) in self.seen.names.iter_mut().zip([c"engine_particles", c"fly_particles"]) {
            if let Some(new) = text(key) {
                *name = (!new.is_empty()).then(|| new.to_owned());
            }
        }
        if let Some(name) = text(c"snd_fly_sound") {
            self.seen.sound = Some(Sound::new(name));
        }
    }

    /// `reinit`
    fn begins(&mut self) {
        self.seen.begins();
        self.owner = None;
    }

    /// `SetLaunchParams`, and who has done it
    pub(super) unsafe fn launch(&mut self, start: &Matrix, velocity: Vec3, by: u16) {
        (self.start, self.velocity, self.spin) = (*start, velocity, Vec3::ZERO);
        let time = self.me.with_section(|from| needed(from, c"force_explode_time"));
        self.explodes_at = rockets::blows_up_at(self.me.now().0, time);
        (*self.blast.at()).blast.by = by;
    }

    /// `create_physic_shell`: a box with a ball at each end
    unsafe fn makes_body(&mut self) {
        assert!(self.object.body().is_none(), "a rocket has its body already");
        let bounds = self.object.bounds().expect("the model of a rocket");
        let half = bounds.max.sub(bounds.min).mul(0.5);
        let mut body = Body { center: bounds.min.add(half), half, front: Vec3::ZERO, front_radius: 0.0, back: Vec3::ZERO, back_radius: 0.0 };
        body.decide();
        made::rocket(self.object, &body);
    }

    /// `activate_physic_shell`: somebody lets go of it, and it flies as it was launched.
    pub(crate) unsafe fn fly_as_launched(&mut self) {
        assert!(self.object.parent().is_some() && self.object.body().is_none(), "a rocket that nobody holds is launched");
        self.makes_body();
        let body = self.object.body().expect("the body of a rocket");
        if hands::is_active(body) {
            return;
        }
        hands::launch(body, &self.start, &self.velocity, &self.spin);
        hands::update(body);
        self.object.set_place(*hands::frame(body));
        hands::belong_to(body, self.object.holder());
        hands::tell_touch(body, Some(touches));
        hands::hush_level(body);
        hands::resist_air(body, 0.0, 0.0);
        hands::keep_speed(body, 1.0, 1.0);
        hands::trace(body);
    }

    /// `OnH_A_Independent`: `StartFlying` and `StartEngine`
    unsafe fn flies(&mut self) {
        self.object.show(true);
        let (place, now) = (self.object.place(), self.object.speed());
        if let Some(sound) = self.seen.sound.as_ref().filter(|sound| sound.exists()) {
            sound.play_at(&place.c, LOOPED);
        }
        self.seen.smokes(FLIGHT_PARTICLES, &place, now);
        if let Some((light, (color, range))) = self.seen.own_light() {
            light.set_color(color);
            light.set_range(*range);
            light.move_to(&place.c);
            light.shine(true);
        }

        self.state = rockets::launched(self.has_engine);
        if self.has_engine {
            self.burns = self.burns_for;
            self.seen.smokes(ENGINE_PARTICLES, &place, now);
            assert!(self.object.body().is_some(), "the engine of a rocket without a body");
            hands::hear_steps(&mut self.steps, true);
        }
    }

    /// `StopEngine`
    unsafe fn stop_engine(&mut self) {
        (self.state, self.burns) = (FLYING, 0);
        self.seen.goes_dark();
        self.seen.burns_out(ENGINE_PARTICLES);
        self.push_no_more();
    }

    /// Before its body goes
    unsafe fn push_no_more(&mut self) {
        hands::hear_steps(&mut self.steps, false);
    }

    /// `StopFlying`
    unsafe fn stops(&mut self) {
        self.stop_engine();
        if let Some(sound) = self.seen.sound.as_ref().filter(|sound| sound.exists()) {
            sound.stop();
        }
        self.seen.burns_out(FLIGHT_PARTICLES);
        self.seen.goes_dark();
    }

    /// `UpdateCL`. `now`: seconds, `passed`: milliseconds
    unsafe fn update(&mut self, now: f32, passed: u32) {
        if rockets::stops(self.state, self.touched) {
            self.comes_to_rest();
        }
        let work = rockets::frame(self.state);
        if work & RUN_ENGINE != 0 {
            self.burn(passed);
        }
        if work & MOVE_EFFECTS != 0 {
            let (place, speed) = (self.object.place(), self.object.speed());
            if let Some((light, _)) = self.seen.own_light().filter(|(light, _)| light.shines()) {
                light.move_to(&place.c);
            }
            self.seen.follow(&place, speed);
        }
        if rockets::is_late(self.state, self.explodes_at, now) {
            self.touch(self.object.position(), self.object.direction());
        }
    }

    /// `PlayContact`
    unsafe fn comes_to_rest(&mut self) {
        self.stops();
        self.state = COLLIDED;
        self.touched = false;
        if let Some(body) = self.object.body() {
            hands::set_speed(body, &Vec3::ZERO);
            hands::set_spin(body, &Vec3::ZERO);
            hands::tell_touch(body, None);
            hands::wake(body, false);
        }
        self.object.set_position(self.touched_at);
    }

    /// `UpdateEngine`
    unsafe fn burn(&mut self, passed: u32) {
        if self.object.body().is_none() || !self.object.is_visible() {
            crate::configs::log(format!("! the engine of rocket [{}] runs without a body or unseen", self.object.id()).as_bytes());
        }
        match rockets::burn(self.burns, passed) {
            Some(left) => self.burns = left,
            None => self.stop_engine(),
        }
    }

    /// `UpdateEnginePh`: the impulses of the engine in one step of the physics, along the rocket, against its flight at the tail, and up
    unsafe fn push(&mut self) {
        let body = self.object.body().expect("the engine of a rocket without a body");
        let (step, flight) = (hands::step_time(), self.object.speed());
        let push = |dir, impulse| Push { dir, impulse, step };
        let mut all = [push(self.object.direction(), self.impulse), push(flight, self.impulse), push(Vec3::ZERO, self.impulse_up)];
        all[0].along();
        all[1].against();
        all[2].up();
        hands::hit(body, &all[0].dir, all[0].impulse);
        hands::hit_in_root(body, &Vec3::new(0.0, 0.0, -2.0), &all[1].dir, all[1].impulse);
        hands::hit(body, &all[2].dir, all[2].impulse);
    }

    /// `Contact`: it has touched something, or its time is over, and explodes if it was fired.
    unsafe fn touch(&mut self, at: Vec3, up: Vec3) {
        if self.state == COLLIDED {
            return;
        }
        if rockets::explodes(self.state, self.launched) {
            explosion::announce(self.blast.at(), self.object, at, up);
        }
        self.touched = true;
        self.touched_at = at;
    }

    /// `ObjectContactCallback`, for the one of both that is a rocket. `of`: the other one
    unsafe fn hits(&mut self, of: Option<Object>, passable: bool, up: Vec3, touch: *const Contact, sides: [Option<Toucher>; 2], is_first: bool) {
        let is_owner = of.is_some() && of == self.owner;
        if !rockets::counts(passable, self.touched, is_owner, self.owner.is_some()) {
            return;
        }
        let mut at = self.object.position();
        if let Some(own) = sides[usize::from(!is_first)].filter(|own| own.was_at.x != f32::NEG_INFINITY) {
            at = own.was_at;
        }
        // In the level it may be behind a wall by now.
        if let [Some(own), None] | [None, Some(own)] = sides {
            if own.is_pushed {
                let mut back = BackOut { place: at, speed: self.object.speed(), normal: Vec3::ZERO, depth: 0.0 };
                back.depth = hands::before_wall(touch, sides[0].is_none(), &mut back.normal);
                back.decide();
                at = back.place;
            }
        }
        self.touch(at, up);

        let body = self.object.body().expect("the body of a rocket");
        hands::collide(body, false);
        hands::stop(body);
        hands::fall(body, false);
        self.object.enable(false);
    }
}

impl Whole for Rocket {
    const IS: u32 = is::LIVELY | is::WITHOUT_CELLS;
    const WANTS: u32 = What::Reads.bit()
        | What::ReadsAgain.bit()
        | What::BeginsAgain.bit()
        | What::Forgets.bit()
        | What::BeforeLetGo.bit()
        | What::AfterLetGo.bit();

    unsafe fn new(me: Me) -> Rocket {
        Rocket {
            start: Matrix::IDENTITY,
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            touched_at: Vec3::ZERO,
            explodes_at: 0.0,
            state: INACTIVE,
            burns: 0,
            launched: false,
            has_engine: false,
            touched: false,
            owner: None,
            me,
            object: me.object,
            blast: Charge::new(false),
            steps: Updated::of(&OWN),
            burns_for: 0,
            impulse: 0.0,
            impulse_up: 0.0,
            seen: Seen::new(),
        }
    }

    unsafe fn does(it: *mut Rocket, deed: Deed) -> bool {
        let (me, object, blast) = ((*it).me, (*it).object, (*it).blast.at());
        match deed.what {
            What::Reads => {
                me.usual(deed);
                explosion::read(blast, deed.text());
            }
            What::ReadsAgain => {
                me.usual(deed);
                me.with_section_of_game(deed.text(), |from| (*it).read(from));
            }
            What::BeginsAgain => {
                me.usual(deed);
                (*it).begins();
            }
            What::Comes => {
                (*it).state = INACTIVE;
                let is_there = me.usual(deed);
                (*it).start = object.place();
                let size = object.bounds().map_or(Vec3::ZERO, |bounds| bounds.max.sub(bounds.min));
                (*blast).blast.size = rockets::blast_size(size);
                return is_there;
            }
            What::Goes => {
                (*blast).forget();
                (*it).push_no_more();
                me.usual(deed);
                (*it).stops();
            }
            What::Forgets => {
                if let Some(gone) = Object::new(deed.with()) {
                    explosion::forget(blast, gone);
                }
                me.usual(deed);
            }
            What::BeforeLetGo => {
                me.usual(deed);
                (*it).owner = object.parent().map(Object::root);
            }
            What::AfterLetGo => {
                me.usual(deed);
                if (*it).launched && is_level_ready() {
                    (*it).flies();
                }
            }
            What::Frame => {
                if (*it).state == COLLIDED {
                    explosion::frame(blast, object);
                }
                me.usual(deed);
                (*it).update(me.now().0, (*data()).time.delta_ms);
            }
            What::Event => {
                explosion::hears(blast, object, deed.packet(), deed.which);
                me.usual(deed);
            }
            What::Useful => return (*it).state == INACTIVE,
            _ => return me.usual(deed),
        }
        true
    }
}

impl Drop for Rocket {
    fn drop(&mut self) {
        // SAFETY: nobody else has it any more.
        unsafe { self.push_no_more() };
        let me = addr_of_mut!(*self) as usize;
        all().retain(|one| one.1 != me);
    }
}

/// `ObjectContactCallback`: it goes through everything, but may explode.
unsafe extern "C-unwind" fn touches(collide: *mut bool, is_first: bool, touch: *mut Contact, one: *mut c_void, other: *mut c_void) {
    *collide = false;
    let sides = [false, true].map(|second| {
        let mut side = Toucher { holder: core::ptr::null_mut(), was_at: Vec3::ZERO, is_pushed: false };
        hands::toucher(touch, second, &mut side).then_some(side)
    });
    let [first, second] = sides.map(|side| side.and_then(|side| Object::of_holder(side.holder)));
    let mut up = Vec3::ZERO;
    hands::touch_normal(touch, &mut up);
    let (rocket, material) = match (rocket_of(first), rocket_of(second)) {
        (Some(rocket), _) => (rocket, other),
        (None, Some(rocket)) => {
            up = up.neg();
            (rocket, one)
        }
        _ => return,
    };
    let me = (*rocket).object;
    let of = first.filter(|&object| object != me).or(second);
    (*rocket).hits(of, hands::is_passable(material), up, touch, sides, is_first);
}

// ---- C interface, declared in src/xrGame/xr_rs_explosive.h ----

/// From now on it can be found.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rocket_is_made(it: *mut Rocket) {
    (*it).steps.game = it.cast();
    all().push(((*it).object.address() as usize, it as usize));
}

/// `create_physic_shell`
pub(crate) unsafe fn makes_body(it: *mut Rocket) {
    (*it).makes_body();
}
