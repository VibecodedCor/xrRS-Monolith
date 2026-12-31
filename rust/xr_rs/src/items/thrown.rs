//! What Rust holds of what is thrown by hand (`CMissile`, `CBolt`) and of grenades (`CGrenade`): the forces and timers of
//! their configs, how hard and where they go, and what a grenade has touched. The rules are in [`crate::gear::throws`], and what they do
//! in [`super::missile`].

use crate::game_sound::{item, item_count};
use crate::gear::throws::{self, Key, Launch};
use crate::math::{Matrix, Random, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::weather_config::Section;
use std::ffi::CString;

/// No time to end at
pub const NEVER: u32 = u32::MAX;

/// `XrRsThrown`, that C++ reads
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Thrown {
    /// Where it starts from
    pub start: Matrix,
    pub direction: Vec3,
    /// Of the one who throws, seen from the eyes
    pub point: Vec3,
    pub aim: Vec3,
    pub force: f32,
    pub force_min: f32,
    /// Of a throw with the usual force
    pub force_const: f32,
    pub force_max: f32,
    /// In a second
    pub force_grows: f32,
    pub ends_at: u32,
    /// How long after the throw it ends
    pub ends_after: u32,
    /// `ef_weapon_type`
    pub kind: u32,
    pub thrower: u16,
    /// Does not wait any more
    pub throws: bool,
    pub usual_force: bool,
    /// The one in the hands has left them
    pub is_away: bool,
}

const _: () = assert!(size_of::<Thrown>() == 140);

impl Thrown {
    pub const NEW: Thrown = Thrown {
        start: Matrix::IDENTITY,
        direction: Vec3::new(0.0, 1.0, 0.0),
        point: Vec3::ZERO,
        aim: Vec3::ZERO,
        force: 0.0,
        force_min: 0.0,
        force_const: 0.0,
        force_max: 0.0,
        force_grows: 0.0,
        ends_at: NEVER,
        ends_after: 0,
        kind: u32::MAX,
        thrower: u16::MAX,
        throws: false,
        usual_force: false,
        is_away: false,
    };

    /// `CMissile::Load`: the bones that are not to be seen once it flies
    pub fn read(&mut self, from: &Section) -> Vec<CString> {
        let vector = |key| {
            let [x, y, z] = needed(from, key);
            Vec3::new(x, y, z)
        };
        self.force_min = needed(from, c"force_min");
        self.force_const = needed(from, c"force_const");
        self.force_max = needed(from, c"force_max");
        self.force_grows = needed(from, c"force_grow_speed");
        self.ends_after = needed(from, c"destroy_time");
        self.point = vector(c"throw_point");
        self.aim = vector(c"throw_dir");
        self.kind = if_there(from, c"ef_weapon_type").unwrap_or(u32::MAX);
        let line = from.ask_text(c"checkout_bones", false).unwrap_or_default().to_bytes();
        (0..item_count(line)).filter_map(|i| CString::new(item(line, i, 128)).ok()).collect()
    }

    /// `reinit`
    pub fn reset(&mut self) {
        self.throws = false;
        self.usual_force = false;
        self.force = 0.0;
        self.ends_at = NEVER;
    }

    /// `net_Spawn`
    pub fn spawned(&mut self) {
        self.direction = Vec3::new(0.0, 1.0, 0.0);
        self.start = Matrix::IDENTITY;
    }

    /// `Action`: the next state, or [`throws::NONE`]
    pub fn key(&mut self, state: u32, holds: bool, down: bool) -> u32 {
        let mut key = Key { state, holds: holds as u32, down: down as u32, throws: self.throws as u32, ..Default::default() };
        key.decide();
        self.usual_force = key.usual_force != 0;
        self.throws = key.throws != 0;
        key.next
    }

    /// `UpdateCL`, while the arm is back. True once it is to be thrown.
    pub fn waits(&mut self, milliseconds: u32, by_player: bool) -> bool {
        if !self.throws && by_player {
            self.force = throws::grow(self.force, self.force_grows, milliseconds, self.force_min, self.force_max);
        }
        self.throws
    }

    /// `setup_throw_params`
    pub fn aims(&mut self, from: Vec3, dir: Vec3) {
        self.start = throws::start(from, dir);
        self.direction = self.start.k;
    }

    /// `Throw`: the one that flies gets all it needs from the one in the hands.
    pub fn hand_over(&mut self, flies: &mut Thrown, force: f32) {
        flies.direction = self.direction;
        flies.start = self.start;
        flies.force = force;
        self.force = self.force_min;
    }

    /// `activate_physic_shell`: its velocity and how it turns
    pub fn launch(&self, carried: Vec3, spins: bool, random: &mut Random) -> (Vec3, Vec3) {
        let mut launch = Launch { direction: self.direction, force: self.force, carried, spins: spins as u32, ..Default::default() };
        launch.decide(random);
        (launch.velocity, launch.spin)
    }

    pub fn end_in(&mut self, now: u32, delay: u32) {
        self.ends_at = throws::ends_at(now, delay);
    }

    /// `time_from_begin_throw`
    pub fn flies_for(&self, now: u32) -> i32 {
        throws::flies_for(now, self.ends_after, self.ends_at)
    }

    /// `shedule_Update`: true once
    pub fn is_over(&mut self, now: u32) -> bool {
        let over = self.ends_at <= now;
        if over {
            self.ends_at = NEVER;
        }
        over
    }
}

/// What a grenade knows of what it has touched
#[derive(Clone, Copy)]
pub struct Grenade {
    pub position: Vec3,
    pub velocity: Vec3,
    pub normal: Vec3,
    /// Goes off as soon as it touches something
    pub on_contact: bool,
    pub touched: bool,
    /// Went off because it touched something
    pub by_contact: bool,
}

impl Grenade {
    pub const NEW: Grenade = Grenade {
        position: Vec3::ZERO,
        velocity: Vec3::ZERO,
        normal: Vec3::new(0.0, 1.0, 0.0),
        on_contact: false,
        touched: false,
        by_contact: false,
    };

    /// `CGrenade::Load`: the script to call when it explodes
    pub fn read(&mut self, from: &Section) -> CString {
        self.on_contact = if_there(from, c"explode_on_contact").unwrap_or(false);
        from.ask_text(c"on_grenade_explode", false).unwrap_or_default().to_owned()
    }

    /// `GrenadeContactCallback`
    pub fn waits_for_contact(&self) -> bool {
        self.on_contact && !self.touched
    }

    pub fn touch(&mut self, position: Vec3, velocity: Vec3, normal: Vec3) {
        self.touched = true;
        (self.position, self.velocity, self.normal) = (position, velocity, normal);
    }

    /// `ContactUpdateCL`: true if it has touched something since the last time
    pub fn goes_off(&mut self) -> bool {
        self.by_contact |= self.touched;
        core::mem::take(&mut self.touched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gear::throws::state::{READY, THROW_START};

    #[test]
    fn a_held_throw_goes_to_the_one_that_flies() {
        let (mut t, mut flies) = (Thrown::NEW, Thrown::NEW);
        (t.force_min, t.force_max, t.force_grows, t.force) = (5.0, 20.0, 10.0, 5.0);
        assert_eq!(t.key(0, true, true), THROW_START);
        assert!(!t.waits(500, true) && t.force == 10.0);
        assert!(!t.waits(500, false) && t.force == 10.0);
        assert_eq!(t.key(READY, true, false), throws::state::THROW);
        assert!(t.waits(500, true) && t.force == 10.0);
        t.aims(Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 0.0, 1.0));
        t.hand_over(&mut flies, 10.0);
        assert!(t.force == 5.0 && flies.force == 10.0 && flies.start.c.y == 2.0);
        flies.end_in(100, 50);
        assert!(!flies.is_over(149) && flies.is_over(150) && !flies.is_over(151));
    }

    #[test]
    fn a_grenade_goes_off_once() {
        let mut g = Grenade { on_contact: true, ..Grenade::NEW };
        assert!(g.waits_for_contact() && !g.goes_off() && !g.by_contact);
        g.touch(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        assert!(!g.waits_for_contact() && g.goes_off() && g.by_contact && !g.goes_off() && g.by_contact);
    }
}
