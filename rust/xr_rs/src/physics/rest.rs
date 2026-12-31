//! What follows a body from step to step, ported from `PHDisabling.cpp` and `PHInterpolation.cpp`:
//!
//! * [`Rest`]: whether it has come to rest and need not be stepped any more, until something moves it
//! * [`Between`]: its last two places, for a frame is drawn between two steps
//!
//! [`super::parts`] and [`super::figure`] have them. The C interface is `src/xrPhysics/xr_rs_ph_rest.h`.

use super::movement::{position_between, rotation_between};
use super::ode::objects::{Body, DISABLED};
use super::ode::step::vector;
use super::world::World;
use crate::math::{Matrix, Quat, Vec3};
use std::ptr::null_mut;

// ---- coming to rest ----------------------------------------------------------------------

/// `SOneDDOParams`: how far it may go and how much its speed may change in a step for it to count as resting
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Limits {
    place: f32,
    speed: f32,
}

impl Limits {
    pub(super) const fn new(place: f32, speed: f32) -> Limits {
        Limits { place, speed }
    }
    pub(super) fn scale(&mut self, by: f32) {
        self.place *= by;
        self.speed *= by;
    }
}

/// `SAllDDOParams`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RestLimits {
    pub(super) place: Limits,
    pub(super) turn: Limits,
    /// `L2frames`: steps between two long tests
    pub(super) frames: u16,
}

impl RestLimits {
    pub(super) const fn new(place: Limits, turn: Limits, frames: u16) -> RestLimits {
        RestLimits { place, turn, frames }
    }
}

/// `reanable_factor`: how much more than the limit counts as moving again
const WAKE_FACTOR: f32 = 1.5;

/// `SDisableUpdateState`: whether a test says the body rests, and whether it says it moves
#[repr(C)]
#[derive(Clone, Copy)]
struct Verdict {
    rests: bool,
    moves: bool,
}

/// `SDisableVector`
#[repr(C)]
#[derive(Clone, Copy)]
struct Drift {
    /// Over all steps since the last long test
    sum: Vec3,
    previous: Vec3,
}

impl Drift {
    const NONE: Drift = Drift { sum: Vec3::ZERO, previous: Vec3::ZERO };

    /// How far it went since the last step. `counted` steps add to the sum.
    #[inline(always)]
    fn update(&mut self, new: Vec3, counted: bool) -> f32 {
        let step = new.sub(self.previous);
        self.previous = new;
        if counted {
            self.sum = self.sum.add(step);
        }
        step.magnitude()
    }

    #[inline(always)]
    fn take(&mut self) -> f32 {
        core::mem::replace(&mut self.sum, Vec3::ZERO).magnitude()
    }
}

/// `CPHDisablingBase`: the place of a body, or its rotation
#[repr(C)]
#[derive(Clone, Copy)]
struct Followed {
    place: Drift,
    speed: Drift,
    limits: Limits,
}

impl Followed {
    const fn new(limits: Limits) -> Self {
        Followed { place: Drift::NONE, speed: Drift::NONE, limits }
    }

    fn start(&mut self, (place, speed): (Vec3, Vec3)) {
        self.place = Drift { sum: Vec3::ZERO, previous: place };
        self.speed = Drift { sum: Vec3::ZERO, previous: speed };
    }

    /// `CPHDisablingBase::CheckState`
    #[inline(always)]
    fn verdict(&self, place: f32, speed: f32) -> Verdict {
        Verdict {
            rests: place < self.limits.place && speed < self.limits.speed,
            moves: place > self.limits.place * WAKE_FACTOR || speed > self.limits.speed * WAKE_FACTOR,
        }
    }
}

/// `XrRsPhRest`: `CPHDisablingFull`, or without `turns` a `CPHDisablingTranslational`
#[repr(C)]
pub struct Rest {
    /// Steps until the long test
    count: u16,
    /// Steps between two long tests
    frames: u16,
    /// `m_last_frame_updated`: no step is looked at twice
    last_step: u16,
    /// From one step to the next
    short: Verdict,
    /// Over all steps since the last long test
    long: Verdict,
    disabled: bool,
    turns: bool,
    place: Followed,
    turn: Followed,
}

/// Where the body is and how fast
unsafe fn place_of(body: *const Body) -> (Vec3, Vec3) {
    (vector(&(*body).pos), vector(&(*body).speed))
}

/// A vector that turns with the body, and how fast it turns
unsafe fn turn_of(body: *const Body) -> (Vec3, Vec3) {
    let r = &(*body).r;
    (Vec3::new(r[9], r[2], r[4]), vector(&(*body).turn))
}

/// All have to rest, and one is enough to move.
fn both(a: Option<Verdict>, b: Verdict) -> Verdict {
    a.map_or(b, |a| Verdict { rests: b.rests && a.rests, moves: b.moves || a.moves })
}

impl Rest {
    /// `turns`: whether it is looked at too
    pub(super) fn new(limits: &RestLimits, turns: bool) -> Self {
        let none = Verdict { rests: false, moves: false };
        Rest {
            count: limits.frames.wrapping_add(World::steps_to_rest()),
            frames: limits.frames,
            last_step: u16::MAX,
            short: none,
            long: none,
            disabled: false,
            turns,
            place: Followed::new(limits.place),
            turn: Followed::new(limits.turn),
        }
    }

    pub(super) fn limit(&mut self, limits: &RestLimits) {
        self.place.limits = limits.place;
        self.turn.limits = limits.turn;
        self.frames = limits.frames;
    }

    /// The end of all `Reinit`: it rests if its body does.
    unsafe fn start(&mut self, body: *const Body) {
        self.count = self.frames.wrapping_add(World::steps_to_rest());
        let rests = (*body).flags & DISABLED != 0;
        self.short = Verdict { rests, moves: !rests };
        self.long = self.short;
    }

    /// `CPHDisablingTranslational::Reinit`: the body has been put somewhere else.
    pub(super) unsafe fn start_place(&mut self, body: *const Body) {
        self.place.start(place_of(body));
        self.start(body);
    }

    /// `CPHDisablingRotational::Reinit`
    pub(super) unsafe fn start_turn(&mut self, body: *const Body) {
        self.turn.start(turn_of(body));
        self.start(body);
    }

    /// `CPHDisablingFull::Reinit`
    pub(super) unsafe fn start_all(&mut self, body: *const Body) {
        self.turn.start(turn_of(body));
        self.start_place(body);
    }

    /// `CBaseDisableData::CheckState`
    #[inline(always)]
    fn follow(&mut self, v: Verdict) {
        self.disabled = if self.disabled { !v.moves } else { v.rests };
    }

    /// `Disabling`: looks at a step of the body. Whether to stop simulating it
    pub(super) unsafe fn step(&mut self, body: *const Body) -> bool {
        let world = &*super::world::world();
        if world.is_frozen || self.last_step == world.steps_short {
            return false;
        }
        self.last_step = world.steps_short;
        self.count = self.count.wrapping_sub(1);
        let frames = self.frames as f32;
        let counted = self.count < self.frames;
        let look = |f: &mut Followed, (place, speed): (Vec3, Vec3)| {
            let (place, speed) = (f.place.update(place, counted), f.speed.update(speed, counted));
            f.verdict(place * frames, speed * frames)
        };
        let turn = self.turns.then(|| look(&mut self.turn, turn_of(body)));
        self.short = both(turn, look(&mut self.place, place_of(body)));
        self.follow(self.short);

        if self.count == 0 {
            let look = |f: &mut Followed| {
                let (place, speed) = (f.place.take() / frames, f.speed.take() / frames);
                f.verdict(place, speed)
            };
            let turn = self.turns.then(|| look(&mut self.turn));
            self.long = both(turn, look(&mut self.place));
            self.follow(self.long);
            self.count = self.frames;
        }
        let (force, torque) = (vector(&(*body).force), vector(&(*body).torque));
        if force.dot(force) > 0.0 || torque.dot(torque) > 0.0 {
            self.disabled = false;
        }
        if (*body).flags & DISABLED == 0 && !self.disabled && world.rest_count != self.count % *(*world.settings).rest_count {
            // In step with the others
            self.count = self.frames.wrapping_add(world.rest_count);
        }
        self.disabled
    }
}

// ---- between two steps -------------------------------------------------------------------

/// `CCycleConstStorage` for two: `first` is the older one.
#[repr(C)]
struct Two<T> {
    all: [T; 2],
    first: i32,
}

impl<T: Copy> Two<T> {
    fn push(&mut self, new: T) {
        self.all[self.first as usize] = new;
        self.first ^= 1;
    }

    fn at(&mut self, i: usize) -> &mut T {
        &mut self.all[(self.first as usize + i) % 2]
    }
}

/// `XrRsPhBetween`: `CPHInterpolation`
#[repr(C)]
pub struct Between {
    /// Null until it has got one
    body: *const Body,
    places: Two<Vec3>,
    turns: Two<Quat>,
}

unsafe fn quat_of(body: *const Body) -> Quat {
    let q = &(*body).q;
    Quat { w: -q[0], x: q[1], y: q[2], z: q[3] }
}

impl Between {
    pub(super) const NEW: Between = Between {
        body: null_mut(),
        places: Two { all: [Vec3::ZERO; 2], first: 0 },
        turns: Two { all: [Quat { x: 0.0, y: 0.0, z: 0.0, w: 0.0 }; 2], first: 0 },
    };

    pub(super) unsafe fn set_body(&mut self, body: *const Body) {
        if !body.is_null() {
            self.body = body;
            self.reset_place();
            self.reset_turn();
        }
    }

    pub(super) unsafe fn reset_place(&mut self) {
        self.places.all = [vector(&(*self.body).pos); 2];
    }

    pub(super) unsafe fn reset_turn(&mut self) {
        self.turns.all = [quat_of(self.body); 2];
    }

    pub(super) unsafe fn step_place(&mut self) {
        self.places.push(vector(&(*self.body).pos));
    }

    pub(super) unsafe fn step_turn(&mut self) {
        self.turns.push(quat_of(self.body));
    }

    pub(super) unsafe fn place(&mut self) -> Vec3 {
        let t = World::share_of_step();
        position_between(*self.places.at(0), *self.places.at(1), t)
    }

    pub(super) unsafe fn turn(&mut self) -> Matrix {
        let t = World::share_of_step();
        rotation_between(*self.turns.at(0), *self.turns.at(1), t)
    }

    /// Number `i` from the older one
    pub(super) fn get(&mut self, i: usize) -> Option<(Vec3, Quat)> {
        (!self.body.is_null()).then(|| (*self.places.at(i), *self.turns.at(i)))
    }

    pub(super) fn set(&mut self, i: usize, place: Option<Vec3>, turn: Option<Quat>) {
        if self.body.is_null() {
            return;
        }
        if let Some(place) = place {
            *self.places.at(i) = place;
        }
        if let Some(turn) = turn {
            *self.turns.at(i) = turn;
        }
    }
}

// ---- C interface: src/xrPhysics/xr_rs_ph_rest.h ------------------------------------------------

// The first two are only for the test rig.

/// # Safety
/// See [`xr_rs_ph_rest_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_rest_start(rest: &mut Rest, body: *const Body) {
    rest.start_place(body);
}

/// # Safety
/// See [`xr_rs_ph_rest_init`]. It needs a world.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_rest_step(rest: &mut Rest, body: *const Body) -> bool {
    rest.step(body)
}

const _: () = assert!(size_of::<RestLimits>() == 20 && size_of::<Rest>() == 124 && size_of::<Between>() == 72);

/// Changes nothing if there was no body yet.
///
/// # Safety
/// See [`xr_rs_ph_rest_init`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_ph_between_get(between: &mut Between, i: u32, out: *mut Vec3) {
    if let Some((place, _)) = between.get(i as usize) {
        *out = place;
    }
}

pub(crate) fn xr_rs_ph_between_set(between: &mut Between, i: u32, place: &Vec3) {
    between.set(i as usize, Some(*place), None);
}
