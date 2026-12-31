//! Artefacts with a behavior of their own, from `CBastArtefact`, `CMercuryBall`, `CGraviArtefact` and
//! `CBlackGraviArtefact`: one jumps at who is near after it was hit, one rolls about, one hovers above the ground, and one
//! hovers and shows an effect when it is hit.
//!
//! The black one also was to push everything near it, but it never sent a push, so that is gone.

use super::artefacts::choose;
use crate::math::random::Shared;
use crate::math::Vec3;
use crate::mutants::settings::{if_there, needed};
use crate::object::Object;
use crate::weather_config::Section;

/// The artefact in the level, and who is around it
pub trait Body {
    fn place(&self) -> Vec3;
    fn mass(&self) -> f32;
    fn push(&self, dir: Vec3, impulse: f32);
    /// Whether the ground is that near below it
    fn is_near_ground(&self, height: f32) -> bool;
    /// Its particles are seen once.
    fn sparkle(&self);
    fn is_alive(&self, who: Object) -> bool;
    fn middle(&self, who: Object) -> Vec3;
}

/// Now, and how long a frame takes
#[derive(Clone, Copy)]
pub struct Frame {
    pub now: u32,
    pub seconds: f32,
}

// ---- it jumps ----

/// `CBastArtefact`
#[derive(Debug, Default)]
pub struct Jumper {
    /// A hit that is harder wakes it.
    needed: f32,
    radius: f32,
    /// What a jump takes from the energy, and how hard it is
    strike: f32,
    most: f32,
    /// Energy that it loses in a second
    loss: f32,

    energy: f32,
    strikes: bool,
    near: Vec<Object>,
    /// Whom it has hit last, and at whom it jumps
    hit: Option<Object>,
    target: Option<Object>,
}

impl Jumper {
    pub fn read(&mut self, from: &Section) {
        self.needed = needed(from, c"impulse_threshold");
        self.radius = needed(from, c"radius");
        self.strike = needed(from, c"strike_impulse");
        self.most = needed(from, c"energy_max");
        self.loss = needed(from, c"energy_decrease_speed");
    }

    pub fn calm_down(&mut self) {
        self.strikes = false;
        self.near.clear();
        self.hit = None;
        self.target = None;
    }

    /// `Hit`: whether that wakes it
    pub fn wake(&mut self, impulse: f32) -> bool {
        if impulse > self.needed && !self.near.is_empty() {
            self.strikes = true;
            self.hit = None;
            self.target = None;
            let energy = self.energy + self.strike * impulse;
            self.energy = if energy > self.most { self.most } else { energy };
            return true;
        }
        false
    }

    /// `BastCollision`: it has bumped into somebody, and looks for another one.
    pub fn bump(&mut self, into: Object) {
        self.target = None;
        self.hit = Some(into);
        self.strikes = true;
    }

    pub fn forget(&mut self, who: Object) {
        self.near.retain(|&n| n != who);
        for known in [&mut self.hit, &mut self.target] {
            if *known == Some(who) {
                *known = None;
            }
        }
    }

    /// Somebody alive comes near.
    pub fn comes(&mut self, who: Object) {
        self.near.push(who);
    }

    pub fn leaves(&mut self, who: Object) {
        if let Some(i) = self.near.iter().position(|&n| n == who) {
            self.near.remove(i);
        }
    }

    /// How far around it somebody counts as near
    pub fn reach(&self) -> f32 {
        self.radius
    }

    pub fn is_attacking(&self) -> bool {
        self.target.is_some()
    }

    /// It can only be taken when it is calm.
    pub fn is_calm(&self) -> bool {
        self.energy <= 0.0 || self.energy.is_nan()
    }

    /// Somebody else than the one it has hit last, if there is one
    pub fn choose(&self, random: &Shared) -> Option<Object> {
        let near = &self.near;
        if near.len() > 1 {
            let hit = near.iter().position(|&n| Some(n) == self.hit);
            return Some(near[choose(near.len(), hit, random)]);
        }
        near.first().copied()
    }

    /// The energy goes down with time.
    pub fn rest(&mut self, seconds: f32) {
        if self.energy > 0.0 {
            self.energy = self.energy - self.loss * seconds;
        }
    }

    pub fn update(&mut self, body: &impl Body, seconds: f32, random: &Shared) {
        if self.strikes && self.target.is_none() {
            self.target = self.choose(random);
        }
        let strike = self.strike;
        if let Some(target) = self.target {
            if body.is_alive(target) && self.energy > strike {
                self.energy = self.energy - strike;
                let mut dir = body.middle(target).sub(body.place());
                dir.y += random.rand_f_range(-0.05, 0.5);
                body.push(dir, strike * seconds * body.mass());
            } else {
                self.target = None;
                self.strikes = false;
            }
        }
        let energy = self.energy;
        if energy > 0.0 && random.rand_f_range(0.0, 1.0) < energy / (strike * 100.0) {
            body.sparkle();
        }
    }
}

// ---- it rolls ----

/// `CMercuryBall`
#[derive(Debug, Default)]
pub struct Roller {
    /// Milliseconds between two decisions
    interval: u32,
    least: f32,
    most: f32,
    decided_at: u64,
}

impl Roller {
    pub fn read(&mut self, from: &Section) {
        self.interval = needed(from, c"time_to_update");
        self.least = needed(from, c"impulse_min");
        self.most = needed(from, c"impulse_max");
    }

    pub fn update(&mut self, body: &impl Body, frame: Frame, random: &Shared) {
        let now = u64::from(frame.now);
        if now.wrapping_sub(self.decided_at) <= self.interval.into() {
            return;
        }
        self.decided_at = now;
        if random.rand_f_range(0.0, 1.0) > 0.6 {
            // z comes first, as Microsoft's compiler does it
            let z = random.rand_f_range(-0.5, 0.5);
            let x = random.rand_f_range(-0.5, 0.5);
            let impulse = random.rand_f_range(self.least, self.most) * frame.seconds * body.mass();
            body.push(Vec3::new(x, 0.0, z), impulse);
        }
    }
}

// ---- it hovers ----

/// `CGraviArtefact` and `CBlackGraviArtefact`
#[derive(Debug, Default)]
pub struct Hoverer {
    /// 0 if it does not hover
    height: f32,
    /// The black one: a hit that is harder makes it sparkle.
    needed: Option<f32>,
    is_hit: bool,
}

impl Hoverer {
    pub fn read(&mut self, from: &Section) {
        self.height = if_there(from, c"jump_height").unwrap_or(self.height);
        if let Some(least) = &mut self.needed {
            *least = needed(from, c"impulse_threshold");
        }
    }

    pub fn wake(&mut self, impulse: f32) -> bool {
        let wakes = self.needed.is_some_and(|needed| impulse > needed);
        self.is_hit = self.is_hit || wakes;
        wakes
    }

    pub fn update(&mut self, body: &impl Body, seconds: f32) {
        let height = self.height;
        if height != 0.0 && body.is_near_ground(height) {
            body.push(Vec3::new(0.0, 1.0, 0.0), 30.0 * seconds * body.mass());
        }
        if core::mem::take(&mut self.is_hit) {
            body.sparkle();
        }
    }
}

// ---- all of them ----

/// What an artefact of these kinds is like and what it does now
pub enum Lively {
    Jumps(Jumper),
    Rolls(Roller),
    Hovers(Hoverer),
}

impl Lively {
    /// `CBlackGraviArtefact`
    pub fn sparkling() -> Lively {
        Lively::Hovers(Hoverer { needed: Some(0.0), ..Default::default() })
    }

    pub fn read(&mut self, from: &Section) {
        match self {
            Lively::Jumps(l) => l.read(from),
            Lively::Rolls(l) => l.read(from),
            Lively::Hovers(l) => l.read(from),
        }
    }

    /// Whether a hit wakes it, which does not push it then
    pub fn wake(&mut self, impulse: f32) -> bool {
        match self {
            Lively::Jumps(l) => l.wake(impulse),
            Lively::Rolls(_) => false,
            Lively::Hovers(l) => l.wake(impulse),
        }
    }

    /// A frame. `is_there`: it lies in the level and is seen.
    pub fn update(&mut self, body: &impl Body, is_there: bool, frame: Frame, random: &Shared) {
        if let Lively::Jumps(l) = self {
            l.rest(frame.seconds);
        }
        match self {
            _ if !is_there => {}
            Lively::Jumps(l) => l.update(body, frame.seconds, random),
            Lively::Rolls(l) => l.update(body, frame, random),
            Lively::Hovers(l) => l.update(body, frame.seconds),
        }
    }

    pub fn jumper(&mut self) -> Option<&mut Jumper> {
        if let Lively::Jumps(l) = self { Some(l) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_wakes_only_with_somebody_near() {
        let mut jumper = Jumper { needed: 5.0, strike: 10.0, most: 70.0, ..Default::default() };
        let places = [0u64; 2];
        let [someone, other] = [0, 1].map(|i| Object::new((&raw const places[i]).cast_mut().cast()).unwrap());
        assert!(!jumper.wake(6.0));
        jumper.near.push(someone);
        assert!(!jumper.wake(5.0) && jumper.wake(6.0));
        assert_eq!((jumper.energy, jumper.strikes), (60.0, true));
        jumper.wake(6.0);
        assert_eq!(jumper.energy, 70.0);
        jumper.strikes = false;
        jumper.bump(someone);
        assert!(jumper.strikes);
        jumper.near.push(other);
        jumper.target = Some(other);
        jumper.forget(someone);
        assert!(jumper.near == [other] && jumper.hit.is_none() && jumper.target == Some(other));
        jumper.forget(other);
        assert!(jumper.near.is_empty() && jumper.target.is_none());
    }
}
