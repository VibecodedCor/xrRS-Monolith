//! The rules by which mutants fight: from how near they strike, when an enemy is out of reach, what
//! their hits do to the actor, their morale, and how they notice being aimed at.
//!
//! Port of a part of `src/xrGame/ai/monsters/fight_rules.cpp`, which was taken out of
//! `melee_checker.cpp`, `monster_enemy_manager.cpp`, `monster_morale.cpp`, `anti_aim_ability.cpp`,
//! `monster_home.cpp`, `monster_cover_manager.cpp` and `basemonster/base_monster*.cpp`, bit for bit.

// The comparisons are written the way C++ has them: that decides what NaN does.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::angle::{difference, normalize, normalize_signed};
use crate::math::scalar::{clamp, deg2rad, is_zero, max, min, trunc};
use crate::math::{crt, Box3, Matrix, Vec3, EPS, PI, PI_DIV_2, PI_DIV_3, PI_DIV_4, PI_DIV_6, PI_DIV_8};
use super::settings::{change, FromScript};
use core::cell::Cell;

/// A C++ `u32(x)` on x64, which goes by way of a 64-bit number.
pub(super) fn whole(x: f32) -> u32 {
    if x.abs() < 9.223_372e18 { x as i64 as u32 } else { 0 }
}

// ---- places and times --------------------------------------------------------------------

/// Near enough in the plane, and not on another floor
pub fn is_beside(from: Vec3, to: Vec3, limit: f32) -> bool {
    (from.y - to.y).abs() < 10.0 && from.distance_to_xz(to) < limit
}

pub fn is_over(since: u32, time: u32, now: u32) -> bool {
    since.wrapping_add(time) < now
}

/// Not in the very last moment, unlike the opposite of [`is_over`]
pub fn is_lasting(since: u32, time: u32, now: u32) -> bool {
    now < since.wrapping_add(time)
}

/// Like [`is_over`], but the other way round for times close to 0
pub fn is_older(when: u32, time: u32, now: u32) -> bool {
    when < now.wrapping_sub(time)
}

// ---- claws -------------------------------------------------------------------------------

pub use super::settings::Reach;
/// `SMeleeTries`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Tries {
    /// Did it hit?
    last: u32,
    before: u32,
    /// To strike from
    distance: f32,
}

impl Tries {
    /// `on_hit_attempt`: who missed twice comes closer the next time, and who hit twice stays farther away.
    pub fn after_strike(&mut self, reach: &Reach, hit: bool) {
        self.before = self.last;
        self.last = hit.into();
        if self.before != self.last {
            return;
        }
        self.distance = if hit {
            if self.distance + reach.step < reach.usual { self.distance + reach.step } else { reach.usual }
        } else if self.distance > reach.nearest + reach.step {
            self.distance - reach.step
        } else {
            reach.nearest
        };
    }
}

/// `get_max_distance`
pub fn reach_in_fight(reach: &Reach, distance: f32) -> f32 {
    reach.farthest - (reach.usual - distance)
}

/// `SMelee`: C++ sets the reach.
#[repr(C)]
pub struct Melee {
    reach: Cell<Reach>,
    tries: Cell<Tries>,
}

impl Melee {
    /// `set_attack_distance`, by a script
    pub(crate) fn set_reach(&self, usual: f32, farthest: f32) {
        change(&self.reach, |reach| {
            reach.usual.take(usual);
            reach.farthest.take(farthest);
        });
    }

    pub(super) fn reads(&self, reach: Reach) {
        self.reach.set(reach);
    }

    /// `init_attack`: as if it had hit twice
    pub fn begins(&self) {
        self.tries.set(Tries { last: 1, before: 1, distance: self.reach.get().usual });
    }

    pub(super) fn after_strike(&self, hit: bool) {
        let mut tries = self.tries.get();
        tries.after_strike(&self.reach.get(), hit);
        self.tries.set(tries);
    }

    /// Nearer than this it strikes.
    pub fn nearest(&self) -> f32 {
        self.tries.get().distance
    }

    /// Farther than this it stops striking.
    pub fn farthest(&self) -> f32 {
        reach_in_fight(&self.reach.get(), self.nearest())
    }
}

// ---- enemies -----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Watch {
    pub place: Vec3,
    pub place_before: Vec3,
    pub me: Vec3,
    /// The same enemy as the last time
    pub the_same: bool,
    pub noticed_now: bool,
    pub last_one_died: bool,
    pub sees_me: bool,
}

/// `FLAG_ENEMY_...`
mod flag {
    pub const DIE: u32 = 1 << 0;
    pub const LOST_SIGHT: u32 = 1 << 1;
    pub const GO_CLOSER: u32 = 1 << 2;
    pub const GO_FARTHER: u32 = 1 << 3;
    pub const GO_CLOSER_FAST: u32 = 1 << 4;
    pub const GO_FARTHER_FAST: u32 = 1 << 5;
    pub const STANDING: u32 = 1 << 6;
    pub const DOESNT_KNOW_ABOUT_ME: u32 = 1 << 9;
    pub const DOESNT_SEE_ME: u32 = 1 << 11;
    pub const STATS_NOT_READY: u32 = 1 << 12;
}

/// The flags of `CMonsterEnemyManager::update`. "Fast" is for less than 1.2 metres, as in C++.
pub fn enemy_flags(w: &Watch) -> u32 {
    let mut flags = if w.last_one_died { flag::DIE } else { 0 };
    if !w.sees_me {
        flags |= flag::DOESNT_SEE_ME;
    }
    if !w.the_same {
        return flags | flag::STATS_NOT_READY;
    }
    if !w.noticed_now {
        flags |= flag::LOST_SIGHT;
    }
    let (now, before) = (w.place.distance_to(w.me), w.place_before.distance_to(w.me));
    let moved = (now - before).abs();
    if moved < 0.2 {
        flags |= flag::STANDING;
        if !w.sees_me {
            flags |= flag::DOESNT_KNOW_ABOUT_ME;
        }
        return flags;
    }
    let (goes, goes_fast) =
        if now < before { (flag::GO_CLOSER, flag::GO_CLOSER_FAST) } else { (flag::GO_FARTHER, flag::GO_FARTHER_FAST) };
    flags | goes | if moved < 1.2 { goes_fast } else { 0 }
}

/// `SEyes`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Eyes {
    pub(in crate::mutants) place: Vec3,
    pub(in crate::mutants) yaw: f32,
    pub(in crate::mutants) pitch: f32,
    /// In degrees
    pub(in crate::mutants) fov: f32,
    pub(in crate::mutants) range: f32,
}

/// `is_faced`: somebody near is seen in a wider angle.
pub fn sees(eyes: &Eyes, to: Vec3) -> bool {
    let distance = eyes.place.distance_to(to);
    if distance > eyes.range {
        return false;
    }
    let half = normalize_signed(eyes.fov * PI / 180.0).abs();
    let wide = normalize_signed((half + crt::atanf(1.0 / distance).abs()) / 2.0);
    let high = normalize_signed(wide);
    let (yaw, pitch) = eyes.place.sub(to).mul(-1.0).hp();
    let away = |a: f32, b: f32| difference(normalize_signed(a), normalize_signed(b));
    away(eyes.yaw, yaw) <= wide && away(eyes.pitch, pitch) <= high
}

/// Is somebody too far from the vertex the level has for them?
pub fn is_off_the_grid(place: Vec3, vertex: Vec3) -> bool {
    let aside = vertex.distance_to_xz(place);
    (aside > 0.5 && (vertex.y - place.y).abs() > 3.0) || aside > 1.2
}

/// `SOutOfReach`: since when and until when an enemy could not be reached, 0 if it can.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct OutOfReach {
    pub first: u32,
    last: u32,
}

impl OutOfReach {
    /// The end of `update_enemy_accessible_and_at_home_info`: three seconds within reach end it.
    pub fn watch(&mut self, now: u32, out_of_reach: bool) {
        if out_of_reach {
            if self.first == 0 {
                self.first = now;
            }
            self.last = now;
        } else if self.last != 0 && now.wrapping_sub(self.last) > 3000 {
            *self = OutOfReach::default();
        }
    }
}

/// To which side a mutant that runs past an enemy turns its head: 0 ahead, 1 left, 2 right
/// (`post_fsm_update`).
pub fn run_and_look(way: Vec3, to_enemy: Vec3) -> u32 {
    if !(to_enemy.magnitude() > 3.0) {
        return 0;
    }
    let (runs, looks) = (way.h(), to_enemy.h());
    let away = difference(looks, runs);
    if away > PI_DIV_3 && away < 5.0 * PI_DIV_6 {
        1 + (normalize_signed(runs - looks) > 0.0) as u32
    } else {
        0
    }
}

/// `get_attack_rebuild_time`. Dogs have their own.
pub fn rebuild_time(from: Vec3, to: Vec3) -> u32 {
    whole(20.0 * from.distance_to(to)).wrapping_add(100)
}

// ---- hits --------------------------------------------------------------------------------

pub struct Pierced {
    pub power: f32,
    /// The skin
    pub through: bool,
}

/// `CBaseMonster::Hit`: what is left of a bullet behind the skin.
pub fn pierce(power: f32, armor_piercing: f32, skin: f32, share: f32) -> Pierced {
    if !is_zero(skin, EPS) && armor_piercing > skin {
        let left = (armor_piercing - skin) / armor_piercing;
        Pierced { power: power * if left < share { share } else { left }, through: true }
    } else {
        Pierced { power: power * share, through: false }
    }
}

/// `SClaws`: the marks on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Claws {
    pub heading: f32,
    pub x: f32,
    pub y: f32,
}

pub fn claws(looks: Vec3, hit: Vec3) -> Claws {
    let heading = -looks.h() + hit.mul(-1.0).h();
    Claws { heading, x: 500.0 * crt::sinf(heading), y: 400.0 * crt::cosf(heading) }
}

/// `CMonsterHome`: the middle one of the three circles around a home. The wanted one if it lies between the
/// others, or else halfway.
pub fn middle_radius(least: f32, most: f32, wanted: f32, is_given: bool) -> f32 {
    if !is_given || wanted > most || wanted < least {
        least + (most - least) / 2.0
    } else {
        wanted
    }
}

/// For how many milliseconds a hit keeps the actor from running
pub fn stagger(hit: f32, factor: f32) -> u32 {
    const LONGEST: f32 = 2.0;
    trunc(clamp(hit * LONGEST, 0.0, LONGEST) * factor * 1000.0) as u32
}

/// The number of the camera effect for a hit from a side
pub fn hit_effect(looks: Vec3, hit: Vec3) -> i32 {
    let away = difference(looks.h(), hit.h());
    let up = looks.cross(hit).y > 0.0;
    let mut edge = PI_DIV_8;
    if away <= edge {
        return 2;
    }
    for (above, below) in [(5, 7), (3, 1), (4, 6)] {
        edge += PI_DIV_4;
        if away <= edge {
            return if up { above } else { below };
        }
    }
    if away > edge { 0 } else { -1 }
}

// ---- morale ------------------------------------------------------------------------------

pub fn morale(now: f32, change: f32) -> f32 {
    clamp(now + change, 0.0, 1.0)
}

/// `CMonsterMorale::update_schedule`
pub fn morale_later(now: f32, speed: f32, time: u32) -> f32 {
    morale(now, speed * time as f32 / 1000.0)
}

// ---- being aimed at ----------------------------------------------------------------------

pub fn is_ahead(from: Vec3, dir: Vec3, to: Vec3) -> bool {
    to.sub(from).angle_to(dir) < deg2rad(70.0)
}

/// By which angle somebody aims past a mutant as large as from its middle to its head
pub fn aims_past(eyes: Vec3, dir: Vec3, center: Vec3, head: Vec3) -> f32 {
    let to_center = center.sub(eyes);
    max(0.0, to_center.angle_to(dir) - to_center.angle_to(head.sub(eyes)))
}

/// How much a mutant feels aimed at
#[derive(Clone, Copy, Debug)]
pub struct Attention {
    pub level: f32,
    /// By which the actor aims past it
    pub angle: f32,
}

/// `SAttentionSpeeds`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AttentionSpeeds {
    pub max_angle: f32,
    pub gain: f32,
    pub loss: f32,
}

impl Attention {
    /// The end of `anti_aim_ability::update_schedule`
    pub fn notice(&mut self, speeds: &AttentionSpeeds, angle: f32, may_notice: bool, time: u32) {
        let average = min(speeds.max_angle, (angle + self.angle) / 2.0);
        let closeness = (speeds.max_angle - average) / speeds.max_angle;
        let gain = if may_notice { closeness * closeness * speeds.gain } else { 0.0 };
        self.level = clamp(self.level + (gain - speeds.loss) * (time as f32 / 1000.0), 0.0, 1.0);
        self.angle = angle;
    }
}

// ---- home, and looking around --------------------------------------------------------------

/// How far from the middle to go between two circles
pub fn ring(inner: f32, outer: f32) -> f32 {
    inner + (outer - inner) / 2.0 - (outer - inner) / 10.0
}

pub fn place_aside(from: Vec3, dir: Vec3, angle: f32, distance: f32) -> Vec3 {
    let (heading, pitch) = dir.hp();
    from.add(Vec3::from_hp(normalize(heading + angle), pitch).mul(distance))
}

pub fn next_look(heading: f32, step: f32) -> f32 {
    normalize(heading + step)
}

/// Not more than a quarter turn aside
pub fn is_looking(heading: f32, middle: f32) -> bool {
    difference(heading, middle) < PI_DIV_2
}

/// Between two directions, the first of which is to the left
pub fn middle_look(from: f32, to: f32) -> f32 {
    normalize(from + difference(from, to) / 2.0)
}

/// `get_screen_space_coverage_diagonal`
pub fn size_on_screen(around: &Box3, view: &Matrix, place: &Matrix) -> f32 {
    let to_screen = view.mul(place);
    let (mut low, mut high) = ([f32::MAX; 2], [-f32::MAX; 2]);
    for corner in around.corners() {
        let p = to_screen.transform(corner);
        low = [min(low[0], p.x), min(low[1], p.y)];
        high = [max(high[0], p.x), max(high[1], p.y)];
    }
    ((high[0] - low[0]) * (high[1] - low[1])).sqrt()
}

// ---- C interface: src/xrGame/ai/monsters/fight_rules.cpp ---------------------------------

#[no_mangle]
pub extern "C" fn xr_rs_mfight_hit_effect(looks: &Vec3, hit: &Vec3) -> i32 {
    hit_effect(*looks, *hit)
}
