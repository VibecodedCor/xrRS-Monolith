//! What a whirlwind pulls in, holds, tears apart and throws out, and what a trampoline throws up:
//! `CTeleWhirlwindObject` and `CTeleTrampolinObject`. What mutants lift is in `crate::mutants`.

use crate::handles::{Particles, Sound, ONCE};
use crate::math::random::Shared;
use crate::math::{scalar, Matrix, Random, Vec3};
use crate::mutants::powers::lifted::{State, Thing};
use crate::mutants::settings::{if_there, needed};
use crate::object::{Kind, Object};
use crate::physics::hands::{self, Part, Shell};
use crate::weather_config::Section;
use core::cell::{Cell, RefCell};
use core::ptr::null_mut;
use crate::solids::pieces::tear;
use std::collections::VecDeque;
use std::ffi::CString;

/// What happens to something with a body that can be torn: `CPHDestroyable`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Torn {
    /// Can it be, now?
    IsTearable,
    GoesAway,
    /// Its parts come instead, and somebody gets the blame. How many there are
    FallsApart,
}

pub(crate) unsafe fn is_tearable(object: Object) -> bool {
    tear(object, Torn::IsTearable, 0) != 0
}

/// `CTeleWhirlwind`: what an anomaly whirls around or throws up. The list of the things is a `Lifting` of the mutants.
pub struct Whirlwind {
    /// Of something that is torn
    sound: Option<Sound>,
    particles: Option<CString>,
    /// The number of the anomaly
    pub owner: Cell<u16>,
    pub center: Cell<Vec3>,
    is_trampoline: bool,
    keep_radius: f32,
    throw_power: f32,
    /// What has come to the middle stops there.
    stops: bool,
    leaves_skeleton: bool,
    /// Milliseconds a trampoline lifts
    lifts_for: f32,
    turning: u16,
    /// How the parts of what was torn are thrown, the first one first
    pushes: RefCell<VecDeque<Vec3>>,
}

impl Whirlwind {
    pub fn new() -> Self {
        Whirlwind {
            sound: None,
            particles: None,
            owner: Cell::new(0),
            center: Cell::new(Vec3::ZERO),
            is_trampoline: false,
            keep_radius: 1.0,
            throw_power: 100.0,
            stops: true,
            leaves_skeleton: true,
            lifts_for: 2900.0,
            turning: 0,
            pushes: RefCell::default(),
        }
    }
}

impl Whirlwind {
    /// `CTeleWhirlwind::Load`
    pub fn read(&mut self, from: &Section) {
        const TRAMPOLINE: u16 = 1;
        if let Some(kind) = if_there::<u32>(from, c"tele_type") {
            self.is_trampoline = kind as u16 == TRAMPOLINE;
        }
        self.stops = if_there(from, c"tele_height_fixed").unwrap_or(self.stops);
        self.lifts_for = if_there::<u32>(from, c"tele_time").map_or(self.lifts_for, |time| time as f32);
        self.turning = if_there::<u32>(from, c"tele_rotate_speed").map_or(self.turning, |speed| speed as u16);
        self.leaves_skeleton = if_there(from, c"spawn_skeleton").unwrap_or(self.leaves_skeleton);
        const AS_IT_SAYS: u32 = u32::MAX;
        self.sound = from.ask_name(c"body_tearing_sound", true).map(|name| Sound::of_kind(name, AS_IT_SAYS));
        self.particles = from.ask_name(c"tearing_particles", true).map(Into::into);
        self.throw_power = needed(from, c"throw_out_impulse");
    }

    pub fn forget_pushes(&self) {
        self.pushes.borrow_mut().clear();
    }

    /// `DrawOutImpact`: how strongly the next part of what was torn is pushed
    pub fn next_push(&self) -> Option<f32> {
        self.pushes.borrow_mut().pop_front().map(|push| push.magnitude())
    }

    /// `raise`: a step of the physics for something that is not in the middle yet
    pub unsafe fn raise(&self, thing: &Thing, is_tearable: bool, now: u32, random: &Shared) {
        let Some(shell) = thing.solid() else { return };
        falls(shell, true);
        if self.is_trampoline {
            return self.bounce(thing, shell, now, random);
        }
        let center = self.center.get();
        let mut heaviest = hands::part(shell, 0);
        for part in parts(shell) {
            if hands::mass(heaviest) < hands::mass(part) {
                heaviest = part;
            }
            if !hands::is_part_active(part) {
                continue;
            }
            let mut speed = Vec3::ZERO;
            hands::part_speed(part, &mut speed);
            let mut pull = Pull {
                center,
                place: *hands::center(part),
                speed,
                mass: hands::mass(part),
                strength: thing.strength.get(),
                step: hands::step_time(),
                gravity: hands::gravity(),
                force: Vec3::ZERO,
            };
            random.draw(|random| pull.decide(random));
            hands::part_force(part, &pull.force);
        }
        if is_in_middle(center, *hands::center(heaviest), self.keep_radius, false) && is_tearable {
            if self.stops {
                hands::stop(shell);
            }
            thing.enter(State::Hovers, now);
        }
    }

    /// `CTeleTrampolinObject::raise`: only the heaviest part is moved.
    unsafe fn bounce(&self, thing: &Thing, shell: Shell, now: u32, random: &Shared) {
        let mut heaviest = hands::part(shell, 0);
        for part in parts(shell).filter(|&part| hands::is_part_active(part)) {
            if hands::mass(heaviest) < hands::mass(part) {
                heaviest = part;
            }
        }
        let mut trampoline = Trampoline {
            height: (*hands::center(heaviest)).y,
            target: thing.height.get(),
            time: now.wrapping_sub(thing.raised.get()),
            turning: self.turning.into(),
            lasts: self.lifts_for,
            turns: 0.0,
            what: LIFTS,
            dir: Vec3::ZERO,
        };
        random.draw(|random| trampoline.decide(random));
        hands::set_part_spin(heaviest, &Vec3::new(0.0, trampoline.turns, 0.0));
        if trampoline.what == LIFTS {
            hands::set_part_speed(heaviest, &trampoline.dir);
        } else {
            const FAR: f32 = 10000000.0;
            hands::part_force(heaviest, &trampoline.dir.mul(FAR));
        }
    }

    /// `keep`: a step for something that is held in the middle
    pub unsafe fn hold(&self, thing: &Thing, now: u32) {
        if self.is_trampoline {
            return;
        }
        let Some(shell) = thing.solid() else { return };
        falls(shell, false);
        let mut heaviest = hands::part(shell, 0);
        for part in parts(shell) {
            if hands::mass(heaviest) < hands::mass(part) {
                heaviest = part;
            }
        }
        hands::set_part_torque(heaviest, &Vec3::new(0.0, 500.0, 0.0));
        if !is_in_middle(self.center.get(), *hands::center(heaviest), self.keep_radius, true) {
            if self.stops {
                hands::stop(shell);
            }
            hands::fall(shell, true);
            thing.enter(State::Rises, now);
        }
    }

    /// `release`: a trampoline just lets go, a whirlwind tears it or throws it out.
    pub unsafe fn release(&self, thing: &Thing, now: u32, random: &Shared) {
        let Some(object) = thing.object().filter(|object| !object.goes()) else { return };
        let Some(shell) = thing.solid() else { return };
        if !self.is_trampoline {
            hands::fall(shell, true);
            let mut out = ThrowOut {
                center: self.center.get(),
                place: object.position(),
                power: self.throw_power,
                radius: object.radius().unwrap_or(0.0),
                dir: Vec3::ZERO,
                impulse: 0.0,
                is_torn: 0,
            };
            random.draw(|random| out.decide(random));
            if out.is_torn == 0 || !self.tear(object, out.dir, out.impulse) {
                hands::hit(shell, &out.dir, out.impulse);
            }
        }
        thing.enter(State::Free, now);
    }

    /// `destroy_object`. False if it is nothing that can be torn.
    unsafe fn tear(&self, object: Object, dir: Vec3, impulse: f32) -> bool {
        if !is_tearable(object) {
            return false;
        }
        tear(object, Torn::GoesAway, 0);
        if self.leaves_skeleton {
            let parts = tear(object, Torn::FallsApart, self.owner.get());
            let push = dir.mul(impulse * 10.0);
            self.pushes.borrow_mut().extend((0..parts).map(|_| push));
        }
        if object.is(Kind::EntityAlive) {
            let mut place = upwards();
            place.c = object.position();
            if let Some(particles) = &self.particles {
                Particles::burst(particles, null_mut(), &place, &Vec3::ZERO);
            }
            if let Some(sound) = &self.sound {
                sound.play_by_at(object.address(), &self.center.get(), ONCE);
            }
        }
        true
    }
}

unsafe fn parts(shell: Shell) -> impl Iterator<Item = Part> {
    (0..hands::part_count(shell)).map(move |i| hands::part(shell, i))
}

/// No air is in its way.
unsafe fn falls(shell: Shell, gravity: bool) {
    hands::resist_air(shell, 0.0, 0.0);
    hands::fall(shell, gravity);
}

// ---- the whirlwind -------------------------------------------------------------------------

/// `CTeleWhirlwindObject::raise`: the force that pulls one part to the middle.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pull {
    pub center: Vec3,
    pub place: Vec3,
    pub speed: Vec3,
    pub mass: f32,
    pub strength: f32,
    /// Seconds of a step of the physics.
    pub step: f32,
    pub gravity: f32,
    pub force: Vec3,
}

impl Pull {
    pub fn decide(&mut self, random: &mut Random) {
        let mut center = self.center;
        let to_center = center.sub(self.place);
        let away = (to_center.x * to_center.x + to_center.z * to_center.z).sqrt();
        if away > 1.0 {
            center.y /= away;
        }
        let to_center = center.sub(self.place);
        let away = to_center.magnitude();
        let (accel, dir) = if away < 0.01 {
            let dir = Vec3::random_dir(random);
            (0.0, dir)
        } else {
            (self.strength / away / away / away, to_center.mul(1.0 / away))
        };
        // Where it is after the next step
        let next_speed = self.speed.add(dir.mul(accel * self.step));
        let next_place = self.place.add(next_speed.mul(self.step));
        let next_away = center.sub(next_place).magnitude();
        let how_fast = next_speed.magnitude();
        self.force = if next_away > away && next_speed.dot(dir) > 0.0 && how_fast > 0.1 {
            // It would fly over the middle, so it stops where it is nearest to that
            let way = next_speed.mul(1.0 / how_fast);
            let needed_speed = way.mul(to_center.dot(way)).mul(1.0 / self.step);
            needed_speed.sub(self.speed).mul(self.mass / self.step)
        } else {
            dir.mul(accel * self.mass)
        };
        self.force.y += self.gravity * self.mass;
    }
}

/// `CTeleWhirlwindObject::release`: how something is thrown out, and whether it is torn apart.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ThrowOut {
    pub center: Vec3,
    pub place: Vec3,
    pub power: f32,
    /// How big it is.
    pub radius: f32,
    pub dir: Vec3,
    pub impulse: f32,
    pub is_torn: u32,
}

impl ThrowOut {
    pub fn decide(&mut self, random: &mut Random) {
        let from_center = self.place.sub(self.center);
        let away = from_center.magnitude();
        if away > 0.2 {
            self.dir = from_center.mul(1.0 / away);
            self.impulse = self.power / away / away;
        } else {
            self.dir = Vec3::random_dir(random);
            self.impulse = self.power * 10.0;
        }
        self.is_torn = (away < 2.0 * self.radius) as u32;
    }
}

/// Whether the heaviest part has come to the middle, or left it again if it was `held` there.
pub fn is_in_middle(center: Vec3, place: Vec3, radius: f32, held: bool) -> bool {
    let away = center.sub(place).magnitude();
    if held {
        !(away > radius * 1.5)
    } else {
        away < radius
    }
}

/// The effect of something that is torn apart: it looks up.
pub fn upwards() -> Matrix {
    let up = Vec3::new(0.0, 1.0, 0.0).normalize();
    let (j, i) = up.orthonormal_basis();
    let (h, p, b) = Matrix::from_axes(i, j, up, Vec3::ZERO).hpb();
    Matrix::from_hpb(h, p, b)
}

// ---- the trampoline ------------------------------------------------------------------------

/// Goes on lifting and turning.
pub const LIFTS: u32 = 0;
/// Throws it away.
pub const THROWS: u32 = 1;

/// `CTeleTrampolinObject::raise`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Trampoline {
    pub height: f32,
    pub target: f32,
    /// Milliseconds since it is lifted.
    pub time: u32,
    pub turning: u32,
    /// Milliseconds it is lifted.
    pub lasts: f32,
    /// Answer: how fast it turns around the vertical.
    pub turns: f32,
    /// Answer: [`LIFTS`] or [`THROWS`]
    pub what: u32,
    /// Answer: the speed, or the way it is thrown.
    pub dir: Vec3,
}

impl Trampoline {
    pub fn decide(&mut self, random: &mut Random) {
        let (time, turning) = (self.time as f32, self.turning as f32);
        self.turns = scalar::clamp(time * turning, 0.0, turning);
        if time <= self.lasts {
            self.what = LIFTS;
            let up = self.target - self.height;
            self.dir = Vec3::new(0.0, if up <= 0.0 { 0.0 } else { up }, 0.0);
        } else {
            self.what = THROWS;
            self.dir = Vec3::random_dir(random);
            self.dir.y = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_to_the_middle() {
        let mut random = Random::default();
        let mut pull = Pull {
            center: Vec3::new(0.0, 5.0, 0.0),
            place: Vec3::new(1.0, 5.0, 0.0),
            speed: Vec3::ZERO,
            mass: 2.0,
            strength: 100.0,
            step: 0.01,
            gravity: 0.0,
            force: Vec3::ZERO,
        };
        pull.decide(&mut random);
        assert_eq!((pull.force.x, pull.force.y), (-200.0, 0.0));
        pull.place = pull.center;
        pull.decide(&mut random);
        assert_eq!(pull.force.x.abs(), 0.0);
        assert_ne!(random, Random::default());
    }

    #[test]
    fn trampoline() {
        let mut t = Trampoline { height: 1.0, target: 3.0, time: 2, turning: 1, lasts: 100.0, turns: 0.0, what: 9, dir: Vec3::ZERO };
        t.decide(&mut Random::default());
        assert_eq!((t.what, t.turns, t.dir.y), (LIFTS, 1.0, 2.0));
        t.time = 101;
        t.decide(&mut Random::default());
        assert_eq!((t.what, t.dir.y), (THROWS, 1.0));
    }
}
