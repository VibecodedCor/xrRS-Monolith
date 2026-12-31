//! What a rat hears, bites, eats and looks like: `ai_rat_feel.cpp`, `ai_rat_fire.cpp`, `ai_rat_animations.cpp`

use super::{direction, Attack, Own, Rat};
use crate::area::touching;
use crate::math::angle::difference;
use crate::math::random::Shared;
use crate::math::scalar::similar;
use crate::math::obb::Obb;
use crate::math::{crt, Matrix, Vec3, EPS, EPS_L, PI_DIV_2, PI_DIV_3, PI_DIV_4, PI_DIV_6};
use crate::mutants::beast::{game, Who};
use crate::object::Object;
use core::ptr::null;

/// Kinds of sounds, `ai_sounds.h`
pub(super) const BULLET_HIT: u32 = 0x8008_0000;
pub(super) const SHOOTING: u32 = 0x8020_0000;
const DYING: u32 = 0x2002_0000;
const ATTACKING: u32 = 0x2000_2000;

/// How many of [`pose`] there are
pub(super) const POSES: usize = 9;

/// Its animations
mod pose {
    pub const DIES_0: u32 = 0;
    pub const DIES_1: u32 = 1;
    pub const BITES: u32 = 2;
    pub const IDLE: u32 = 3;
    pub const RUNS_ATTACK: u32 = 4;
    pub const RUNS: u32 = 5;
    pub const WALKS: u32 = 6;
    pub const TURNS_LEFT: u32 = 7;
    pub const TURNS_RIGHT: u32 = 8;
}

impl Rat {
    /// `feel_sound_new`: does it remember this one, and what is its morale then?
    pub(crate) unsafe fn hears(&self, who: Who, kind: u32, power: &mut f32) {
        let own = self.own.get();
        let links = self.links();
        let is = |k: u32| kind & k == k;
        if is(SHOOTING) {
            *power = 1.0;
        }
        let is_loud = *power >= self.settings.get().sound_threshold;
        if !is_loud || who == self.me() || !(own.heard_at <= (*links.present).thought_at.get() || own.loudness <= *power) {
            return;
        }
        let source = if game().life_of(who).is_some() { who } else { null() };
        self.own.set(Own { heard: kind, heard_at: game().now(), loudness: *power, source, ..own });
        let spawn = self.spawn.get();
        let morale = &mut (*links.being).morale;
        if is(DYING) {
            *morale += spawn.morale_death;
        } else if is(SHOOTING) && self.enemy().is_none() {
            *morale += spawn.morale_fear;
        } else if is(ATTACKING) {
            *morale += spawn.morale_success;
        }
    }

    /// `Exec_Action`: into which direction does it bite now, if it does?
    pub(super) fn bites(&self, now: u32, at: Vec3, victim: Option<Vec3>) -> Option<Vec3> {
        let own = self.own.get();
        let victim = victim?;
        if own.attack != Attack::Begins || now.wrapping_sub(own.bitten_at) <= self.spawn.get().bite_interval {
            return None;
        }
        self.own.set(Own { bitten_at: now, ..own });
        Some(direction(victim.sub(at)))
    }

    /// Is no other rat within the box of this one?
    pub(super) unsafe fn has_room(&self, reach: f32) -> bool {
        let boxed = |of: Object| {
            let (middle, halfsize) = of.bounds()?.center_half_size();
            let place = of.place();
            Some(Obb { halfsize, ..Obb::ZERO }.with_xform(&Matrix { c: place.transform_tiny(middle), ..place }))
        };
        let Some(own) = boxed(self.object) else { return true };
        let others = touching(self.object.position(), reach);
        !others.into_iter().filter(|&other| other != self.object && other.class() == self.object.class()).filter_map(boxed).any(|other| own.overlaps(&other))
    }

    pub(super) fn choose_pose(&self, is_alive: bool, yaw: f32, to_yaw: f32, random: &Shared) -> u32 {
        let own = self.own.get();
        if !is_alive {
            return match own.pose {
                pose::DIES_0 | pose::DIES_1 => own.pose,
                _ if random.rand_i_range(0, 2) != 0 => pose::DIES_1,
                _ => pose::DIES_0,
            };
        }
        if own.bites {
            return pose::BITES;
        }
        let spawn = self.spawn.get();
        if difference(to_yaw, yaw) <= PI_DIV_6 * 0.5 {
            return if own.speed < 0.2 {
                pose::IDLE
            } else if (own.speed - spawn.attack).abs() < EPS_L {
                pose::RUNS_ATTACK
            } else if (own.speed - spawn.fast).abs() < EPS_L {
                pose::RUNS
            } else {
                pose::WALKS
            };
        }
        let (to, from) = (-to_yaw, -yaw);
        if crt::sinf(to) * crt::cosf(from) - crt::sinf(from) * crt::cosf(to) <= 0.0 {
            pose::TURNS_LEFT
        } else {
            pose::TURNS_RIGHT
        }
    }

    /// `get_custom_pitch_speed`: how fast it leans at its speed
    pub(super) fn leans(&self) -> Option<f32> {
        let (speed, spawn) = (self.own.get().speed, self.spawn.get());
        [(0.0, PI_DIV_6), (spawn.slow, PI_DIV_4), (spawn.fast, PI_DIV_3), (spawn.attack, PI_DIV_2)]
            .into_iter()
            .find(|&(other, _)| similar(speed, other, EPS))
            .map(|(_, leans)| leans)
    }
}
