//! What mutants remember: which enemy is the most dangerous, which corpse the nearest, where the last
//! hit came from, and what a noise is worth.
//!
//! [`Knows`](super::knows::Knows) goes by it. Port of a part of `src/xrGame/ai/monsters/fight_rules.cpp`, which was
//! taken out of `monster_enemy_memory.cpp`, `monster_corpse_memory.cpp`, `monster_hit_memory.cpp`,
//! `monster_sound_memory.cpp` and `basemonster/base_monster_feel.cpp`, bit for bit.

use super::fight::whole;
use crate::math::angle::normalize;
use crate::math::scalar::i_floor;
use crate::math::{Vec3, PI, PI_DIV_2, PI_DIV_4};
use core::ffi::c_void;

// ---- enemies and corpses -----------------------------------------------------------------

/// `relation`: `ALife::ERelationType`, 0 for friends.
pub fn danger(relation: u8, from: Vec3, to: Vec3) -> f32 {
    let r = relation as i32;
    (1 + r * r * r) as f32 / (1.0 + from.distance_to(to))
}

#[derive(Clone, Copy, Debug)]
pub struct Threat {
    danger: f32,
    at_home: bool,
}

impl Threat {
    pub fn new(danger: f32, at_home: bool) -> Threat {
        Threat { danger, at_home }
    }
}

/// `find_best_enemy`: those at home first. An enemy without any danger is none.
pub fn most_dangerous(threats: &[Threat]) -> Option<usize> {
    let best = |home_only: bool| {
        let mut best = None;
        let mut most = 0.0;
        for (i, t) in threats.iter().enumerate() {
            if (t.at_home || !home_only) && t.danger > most {
                most = t.danger;
                best = Some(i);
            }
        }
        best
    };
    best(true).or_else(|| best(false))
}

/// `find_best_corpse`
pub fn nearest(places: &[Vec3], from: Vec3) -> Option<usize> {
    let mut best = None;
    let mut least = f32::MAX;
    for (i, place) in places.iter().enumerate() {
        let distance = place.distance_to(from);
        if distance < least {
            least = distance;
            best = Some(i);
        }
    }
    best
}

// ---- hits --------------------------------------------------------------------------------

/// `SMonsterHit`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub who: *const c_void,
    pub time: u32,
    pub side: u32,
    pub place: Vec3,
}

/// The last one. One at time 0 does not count.
pub fn latest(hits: &[Hit]) -> Option<usize> {
    let mut last = None;
    let mut time = 0;
    for (i, hit) in hits.iter().enumerate() {
        if hit.time > time {
            time = hit.time;
            last = Some(i);
        }
    }
    last
}

/// `EHitSide`
pub mod side {
    pub const FRONT: u32 = 0;
    pub const BACK: u32 = 1;
    pub const LEFT: u32 = 2;
    pub const RIGHT: u32 = 3;
}

/// `get_last_hit_dir`: where it came from.
pub fn hit_from(looks: Vec3, from: u32) -> Vec3 {
    let (h, p) = looks.hp();
    let h = match from {
        side::BACK => h + PI,
        side::LEFT => h + PI_DIV_2,
        side::RIGHT => h - PI_DIV_2,
        _ => h,
    };
    Vec3::from_hp(h, p).normalize()
}

/// The beginning of `HitSignal`
pub fn hit_side(dir: Vec3) -> u32 {
    let yaw = normalize(dir.h());
    for (n, side) in [(1.0, side::LEFT), (3.0, side::BACK), (5.0, side::RIGHT)] {
        if yaw >= n * PI_DIV_4 && yaw <= (n + 2.0) * PI_DIV_4 {
            return side;
        }
    }
    side::FRONT
}

// ---- noises ------------------------------------------------------------------------------

/// `ESoundTypes`: a noise is made by something and in some way.
pub(super) mod noise {
    pub const WEAPON: u32 = 0x8000_0000;
    pub const ITEM: u32 = 0x4000_0000;
    pub const MONSTER: u32 = 0x2000_0000;
    pub const WORLD: u32 = 0x0800_0000;

    pub const HIDING: u32 = ITEM | 0x0100_0000;
    pub const TAKING: u32 = ITEM | 0x0080_0000;
    pub const SHOOTING: u32 = WEAPON | 0x0020_0000;
    pub const EMPTY_CLICKING: u32 = WEAPON | 0x0010_0000;
    pub const BULLET_HIT: u32 = WEAPON | 0x0008_0000;
    pub const RECHARGING: u32 = WEAPON | 0x0004_0000;
    pub const DYING: u32 = MONSTER | 0x0002_0000;
    pub const INJURING: u32 = MONSTER | 0x0001_0000;
    pub const STEP: u32 = MONSTER | 0x0000_8000;
    pub const TALKING: u32 = MONSTER | 0x0000_4000;
    pub const ATTACKING: u32 = MONSTER | 0x0000_2000;
    pub const BREAKING: u32 = WORLD | 0x0000_0400;
    pub const COLLIDING: u32 = WORLD | 0x0000_0200;
}

/// `TSoundDangerValue`: the lower, the more dangerous.
mod means {
    pub const WEAPON_SHOOTING: u32 = 0;
    pub const MONSTER_ATTACKING: u32 = 1;
    pub const WEAPON_BULLET_RICOCHET: u32 = 2;
    pub const WEAPON_RECHARGING: u32 = 3;
    pub const WEAPON_TAKING: u32 = 4;
    pub const WEAPON_HIDING: u32 = 5;
    pub const WEAPON_EMPTY_CLICKING: u32 = 7;
    pub const MONSTER_DYING: u32 = 8;
    pub const MONSTER_INJURING: u32 = 9;
    pub const MONSTER_WALKING: u32 = 10;
    pub const MONSTER_TALKING: u32 = 13;
    pub const DOOR_OPENING: u32 = 14;
    pub const OBJECT_BREAKING: u32 = 16;
    pub const OBJECT_FALLING: u32 = 17;
    pub const NOTHING: u32 = 18;
}

fn is(kind: u32, what: u32) -> bool {
    kind & what == what
}

pub struct Heard {
    /// So close that it counts as one
    pub is_hit: bool,
    pub power: f32,
}

/// The middle of `feel_sound_new`. Weapons that fall down when their owner dies do not matter.
pub fn hear(kind: u32, power: f32, distance: f32, range: f32, from_somebody: bool) -> Option<Heard> {
    if distance > range || (!from_somebody && is(kind, noise::HIDING)) {
        return None;
    }
    Some(Heard {
        is_hit: is(kind, noise::BULLET_HIT) && distance < 2.0,
        power: if is(kind, noise::SHOOTING) { 1.0 } else { power },
    })
}

/// `ConvertSoundType`
pub fn noise_danger(kind: u32) -> u32 {
    if ![noise::WEAPON, noise::MONSTER, noise::WORLD].iter().any(|&by| is(kind, by)) {
        return means::NOTHING;
    }
    [
        (noise::RECHARGING, means::WEAPON_RECHARGING),
        (noise::SHOOTING, means::WEAPON_SHOOTING),
        (noise::TAKING, means::WEAPON_TAKING),
        (noise::HIDING, means::WEAPON_HIDING),
        (noise::EMPTY_CLICKING, means::WEAPON_EMPTY_CLICKING),
        (noise::BULLET_HIT, means::WEAPON_BULLET_RICOCHET),
        (noise::DYING, means::MONSTER_DYING),
        (noise::INJURING, means::MONSTER_INJURING),
        (noise::STEP, means::MONSTER_WALKING),
        (noise::TALKING, means::MONSTER_TALKING),
        (noise::ATTACKING, means::MONSTER_ATTACKING),
        (noise::BREAKING, means::OBJECT_BREAKING),
        (noise::COLLIDING, means::OBJECT_FALLING),
    ]
    .iter()
    .find(|(what, _)| is(kind, *what))
    .map_or(means::NOTHING, |&(_, danger)| danger)
}

/// `SoundElem`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    pub who: *const c_void,
    /// `TSoundDangerValue`
    pub danger: u32,
    pub place: Vec3,
    pub power: f32,
    pub time: u32,
    /// The higher, the more it matters
    pub value: i32,
}

impl Noise {
    /// `here`: where the one is that hears it
    pub fn new(who: *const c_void, kind: u32, place: Vec3, power: f32, time: u32, here: Vec3) -> Noise {
        let mut noise = Noise { who, danger: noise_danger(kind), place, power, time, value: 0 };
        noise.value = noise.worth(time, here);
        noise
    }

    /// `CalcValue`. How dangerous the kind of noise is does not count: the engine takes the same
    /// for all kinds.
    pub fn worth(&self, now: u32, here: Vec3) -> i32 {
        let seconds = now.wrapping_sub(self.time) / 1000;
        (8 * means::NOTHING as i32)
            .wrapping_sub(i_floor(here.distance_to(self.place)))
            .wrapping_sub(i_floor(seconds as f32).wrapping_mul(2))
            .wrapping_add(i_floor(self.power).wrapping_mul(50))
    }

    /// The beginning of `HearSound`
    pub fn is_remembered(&self) -> bool {
        self.danger < means::DOOR_OPENING && !(self.danger == means::MONSTER_WALKING && self.who.is_null())
    }

    /// The same noise once more
    fn replaces(&self, old: &Noise) -> bool {
        self.who == old.who && self.danger == old.danger && self.time >= old.time
    }
}

/// The next one in the memory that a new noise takes the place of
pub fn next_replaced(noises: &[Noise], from: u32, new: &Noise) -> Option<usize> {
    let from = from as usize;
    noises.get(from..)?.iter().position(|old| new.replaces(old)).map(|i| from + i)
}

/// `GetSound`: the first one of the highest value.
pub fn worst(noises: &[Noise]) -> usize {
    let mut best = 0;
    for (i, noise) in noises.iter().enumerate() {
        if noises[best].value < noise.value {
            best = i;
        }
    }
    best
}

/// The mutant feels threatened by it.
pub fn is_alarming(danger: u32) -> bool {
    danger <= means::WEAPON_EMPTY_CLICKING
}

/// `check_help_sound`: only one that is everything at once.
pub fn calls_for_help(kind: u32) -> bool {
    is(kind, noise::ATTACKING | noise::INJURING | noise::DYING)
}

/// `set_state_sound`: the more there are, the more rarely each one is heard.
pub fn voice_delay(usual: u32, voices: u32) -> u32 {
    whole(usual as f32 * (voices as f32).sqrt())
}

// ---- C interface: src/xrGame/ai/monsters/fight_rules.cpp ---------------------------------

