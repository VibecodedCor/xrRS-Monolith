//! The condition of somebody alive: health, power, radiation, wounds and what the configs say about them. From
//! `CEntityCondition` and `CWound` in `src/xrGame`, which are faces of [`Condition`]. The rules are in [`crate::hit`],
//! what only the player has is in [`crate::actor_condition`].
//!
//! C++ reads and writes the numbers in place (`SCondition` in `src/xrGame/EntityCondition.h`), also while Rust waits for a
//! script. So nothing here keeps a reference over a call to C++.

use crate::actor_condition::Player;
use crate::core_code::stream::{Error, Reader};
use crate::hit::{self, bleeding, heal, kind, pass_time, Body, Change, Hit, Life, Sizes, Subject, Wound, NO_BONE};
use crate::materials::is_true;
use crate::math::random::Random;
use crate::math::scalar::clamp;
use crate::net_packet::{self, NetPacket};
use crate::num;
use crate::object::Object;
use crate::stop::{self, until_thrown};
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

/// `SCondition`. C++ sees everything up to `last_hitter_id`.
#[repr(C)]
pub struct Condition {
    pub(crate) health: f32,
    pub(crate) max_health: f32,
    pub(crate) body: Body,
    pub(crate) change: Change,
    /// What a hit is multiplied with, by its kind
    pub(crate) immunities: Sizes,
    /// Who has less power times health than this limps, if they can.
    limping_threshold: f32,
    can_limp: u32,
    /// `wounds` for C++
    wound_list: *const Box<Wound>,
    wound_count: u32,
    /// Only the player has one.
    pub(crate) player: Option<Box<Player>>,
    /// Who hit it last, and the number that one had. Itself, if that one has gone
    pub(crate) last_hitter: Option<Object>,
    pub(crate) last_hitter_id: u16,
    /// To be changed only with [`Self::wound_of`] and [`Self::keep_wounds`]
    pub(crate) wounds: Vec<Box<Wound>>,
    /// The player whose it is. None for others
    whose: Option<Object>,
}

/// `WOUND_MAX`
const WOUND_MAX: f32 = 10.0;

impl Condition {
    pub(crate) fn new() -> Self {
        let body = Body {
            power: 1.0,
            psy_health: 1.0,
            morale: 1.0,
            power_max: 1.0,
            radiation_max: 1.0,
            psy_health_max: 1.0,
            morale_max: 1.0,
            min_wound_size: 1e-5,
            health_hit_part: 1.0,
            power_hit_part: 0.5,
            hit_bone_scale: 1.0,
            wound_bone_scale: 1.0,
            can_be_harmed: 1,
            ..Body::default()
        };
        Self {
            health: 1.0,
            max_health: 1.0,
            body,
            change: Change::default(),
            immunities: [1.0; kind::COUNT],
            limping_threshold: 0.0,
            can_limp: 0,
            wound_list: null(),
            wound_count: 0,
            player: None,
            last_hitter: None,
            last_hitter_id: 0,
            wounds: Vec::new(),
            whose: None,
        }
    }

    /// The player gets the part that only they have.
    pub(crate) fn is_of_player(&mut self, who: Object, now: f32) {
        (self.whose, self.player) = (Some(who), Some(Box::new(Player::new(now))));
    }

    /// The player whose it is
    pub(crate) fn whose(&self) -> Object {
        self.whose.expect("only of the player")
    }

    /// `reinit`
    pub(crate) fn begin_again(&mut self) {
        (self.last_hitter, self.last_hitter_id) = (None, 0);
        self.health = 1.0;
        self.max_health = 1.0;
        self.body = Body {
            power: 1.0,
            radiation: 0.0,
            psy_health: 1.0,
            morale: 1.0,
            power_max: 1.0,
            radiation_max: 1.0,
            psy_health_max: 1.0,
            morale_max: 1.0,
            delta_health: 0.0,
            delta_power: 0.0,
            delta_radiation: 0.0,
            delta_psy_health: 0.0,
            delta_circumspection: 0.0,
            delta_morale: 0.0,
            health_lost: 0.0,
            last_time: 0,
            time_valid: 0,
            ..self.body
        };
        self.clear_wounds();
        if let Some(player) = &mut self.player {
            player.begin_again();
        }
    }

    /// `change_v`: what a second changes.
    pub(crate) fn change_v(&self, asleep: bool) -> Change {
        match &self.player {
            Some(player) if asleep => player.change_asleep,
            _ => self.change,
        }
    }

    // ---- wounds

    fn show_wounds(&mut self) {
        self.wound_list = self.wounds.as_ptr();
        self.wound_count = self.wounds.len() as u32;
    }

    /// The wound of that bone. If there is none, there is now.
    pub(crate) fn wound_of(&mut self, bone: u16) -> &mut Wound {
        let i = self.wounds.iter().position(|w| w.bone == bone).unwrap_or_else(|| {
            self.wounds.push(Box::new(Wound::new(bone)));
            self.show_wounds();
            self.wounds.len() - 1
        });
        &mut self.wounds[i]
    }

    pub(crate) fn keep_wounds(&mut self, which: impl FnMut(&Box<Wound>) -> bool) {
        self.wounds.retain(which);
        self.show_wounds();
    }

    /// `LoadCondition`: from the section of somebody, or from the one that it names
    pub(crate) fn read_of(&mut self, somebody: &Section) {
        match somebody.ask_name(c"condition_sect", false) {
            Some(name) => self.read(&somebody.other(name)),
            None => self.read(somebody),
        }
    }

    /// `CEntityCondition::IsLimping`
    pub(crate) fn limps(&self) -> bool {
        self.can_limp != 0 && self.body.power * self.health <= self.limping_threshold
    }

    pub(crate) fn clear_wounds(&mut self) {
        self.keep_wounds(|_| false);
        self.body.bleeding = 0;
    }

    /// `ChangeBleeding`
    pub(crate) fn heal(&mut self, by: f32) {
        heal(&mut self.wounds, by, self.body.min_wound_size);
    }

    pub(crate) fn bleeding(&self) -> f32 {
        bleeding(&self.wounds, self.body.bleed_speed)
    }

    // ---- medicine

    /// `ApplyInfluence`
    pub(crate) fn swallow(&mut self, m: &Medicine, on_server: bool) {
        match &mut self.player {
            // It never becomes less, so nothing else is taken from then on.
            Some(player) if !(m.time_total < 0.0) => player.medicine = Medicine { time_current: m.time_total, ..*m },
            _ => self.take(m, on_server),
        }
    }

    pub(crate) fn take(&mut self, m: &Medicine, on_server: bool) {
        let harmed = on_server && self.body.can_be_harmed != 0;
        self.body.delta_health += if harmed || m.health > 0.0 { m.health } else { 0.0 };
        self.body.delta_power += m.power;
        self.body.delta_radiation += m.radiation;
        self.heal(m.wounds_heal);
        self.body.power_max = clamp(self.body.power_max + m.max_power_up, 0.1, 1.0);
        if let Some(player) = &mut self.player {
            player.eat(m.satiety, m.alcohol);
        }
    }

    // ---- configs

    /// `LoadCondition`
    fn read(&mut self, from: &Section) {
        self.change = read_change(from, false);
        let b = &mut self.body;
        b.min_wound_size = number(from, c"min_wound_size");
        b.health_hit_part = number(from, c"health_hit_part");
        b.power_hit_part = number(from, c"power_hit_part");
        self.can_limp = from.ask_text(c"use_limping_state", false).is_some_and(|text| is_true(text.to_bytes())).into();
        self.limping_threshold = number_or(from, c"limping_threshold", 0.5);
        self.read_two_hits(from);
        self.body.bleed_speed = number_or(from, c"bleed_speed_k", 1.0);
        if let Some(player) = &mut self.player {
            player.read(from);
        }
    }

    /// `LoadTwoHitsDeathParams`
    fn read_two_hits(&mut self, from: &Section) {
        self.body.kill_hit_threshold = number_or(from, c"killing_hit_treshold", 0.0);
        self.body.last_chance_health = number_or(from, c"last_chance_health", 0.0);
        self.body.invulnerable_time_delta = number_or(from, c"invulnerable_time", 0.0) / 1000.0;
    }

    /// Seconds of the last step, `fdelta_time`
    pub(crate) fn passed(&self) -> f32 {
        self.body.delta_time
    }

    // ---- saves

    fn save(&self, to: &mut NetPacket) -> net_packet::Result<()> {
        let alive = self.health > 0.0;
        to.w_u8(alive.into())?;
        if alive {
            for x in [self.body.power, self.body.radiation, self.body.morale, self.body.psy_health] {
                to.w_float(x)?;
            }
            to.w_u8(self.wounds.len() as u8)?;
            for wound in &self.wounds {
                to.w_u8(wound.bone as u8)?;
                for size in wound.sizes {
                    to.w_float_q8(size, 0.0, WOUND_MAX)?;
                }
            }
        }
        match &self.player {
            Some(player) => player.save(to),
            None => Ok(()),
        }
    }

    fn load(&mut self, from: &mut Saved, on_server: bool) {
        self.body.time_valid = 0;
        if from.u8() != 0 {
            let b = &mut self.body;
            for x in [&mut b.power, &mut b.radiation, &mut b.morale, &mut b.psy_health] {
                *x = from.float();
            }
            self.clear_wounds();
            for _ in 0..from.u8() {
                let mut wound = Box::new(Wound::new(NO_BONE));
                wound.bone = from.u8().into();
                wound.sizes = wound.sizes.map(|_| net_packet::unpack8(from.u8(), 0.0, WOUND_MAX));
                self.wounds.push(wound);
            }
            self.show_wounds();
        }
        crate::actor_condition::load(self, from, on_server);
    }
}

/// `SMedicineInfluenceValues`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Medicine {
    pub(crate) health: f32,
    pub(crate) power: f32,
    pub(crate) satiety: f32,
    pub(crate) radiation: f32,
    pub(crate) wounds_heal: f32,
    pub(crate) max_power_up: f32,
    pub(crate) alcohol: f32,
    pub(crate) time_total: f32,
    pub(crate) time_current: f32,
}

impl Medicine {
    pub(crate) fn of(from: &Section) -> Self {
        Self {
            health: number(from, c"eat_health"),
            power: number(from, c"eat_power"),
            satiety: number(from, c"eat_satiety"),
            radiation: number(from, c"eat_radiation"),
            wounds_heal: clamp(number(from, c"wounds_heal_perc"), 0.0, 1.0),
            max_power_up: number_or(from, c"eat_max_power", 0.0),
            alcohol: number_or(from, c"eat_alcohol", 0.0),
            time_total: number_or(from, c"apply_time_sec", -1.0),
            time_current: -1.0,
        }
    }
}

// ---- reading --------------------------------------------------------------------------------

fn parse(text: &CStr) -> f32 {
    num::atof(text.to_bytes()) as f32
}

/// `r_float`: the game stops if there is no such line.
pub(crate) fn number(from: &Section, key: &CStr) -> f32 {
    parse(from.ask_text(key, true).unwrap_or_default())
}

/// `READ_IF_EXISTS`
pub(crate) fn number_or(from: &Section, key: &CStr, usual: f32) -> f32 {
    from.ask_text(key, false).map_or(usual, parse)
}

/// `SConditionChangeV::load`
pub(crate) fn read_change(from: &Section, asleep: bool) -> Change {
    let key = |awake: &'static CStr, sleeping: &'static CStr| if asleep { sleeping } else { awake };
    Change {
        circumspection: 0.01,
        radiation: number(from, key(c"radiation_v", c"radiation_v_sleep")),
        radiation_health: number(from, key(c"radiation_health_v", c"radiation_health_v_sleep")),
        morale: number(from, key(c"morale_v", c"morale_v_sleep")),
        psy_health: number(from, key(c"psy_health_v", c"psy_health_v_sleep")),
        bleeding: number(from, key(c"bleeding_v", c"bleeding_v_sleep")),
        wound_incarnation: number(from, key(c"wound_incarnation_v", c"wound_incarnation_v_sleep")),
        health_restore: number_or(from, key(c"health_restore_v", c"health_restore_v_sleep"), 0.0),
    }
}

/// `CHitImmunity`: what a section says about each kind of hit.
const IMMUNITIES: [(u32, &CStr); 9] = [
    (kind::BURN, c"burn_immunity"),
    (kind::STRIKE, c"strike_immunity"),
    (kind::SHOCK, c"shock_immunity"),
    (kind::WOUND, c"wound_immunity"),
    (kind::RADIATION, c"radiation_immunity"),
    (kind::TELEPATIC, c"telepatic_immunity"),
    (kind::CHEMICAL_BURN, c"chemical_burn_immunity"),
    (kind::EXPLOSION, c"explosion_immunity"),
    (kind::FIRE_WOUND, c"fire_wound_immunity"),
];

/// `LoadImmunities`, or `AddImmunities` if `add`: then a line may be missing.
pub(crate) fn read_immunities(from: &Section, add: bool, to: &mut Sizes) {
    for (kind, key) in IMMUNITIES {
        let x = &mut to[kind as usize];
        *x = if add { *x + number_or(from, key, 0.0) } else { number(from, key) };
    }
    to[kind::LIGHT_BURN as usize] = to[kind::BURN as usize];
}

/// What is read of a save. Behind its end there are zeros.
pub(crate) struct Saved<'a> {
    from: Reader<'a>,
    ended: bool,
}

impl<'a> Saved<'a> {
    fn new(data: &'a [u8]) -> Result<Self, Error> {
        Ok(Self { from: Reader::new(data)?, ended: false })
    }
    fn read<T: Default>(&mut self, how: impl FnOnce(&mut Reader<'a>) -> Result<T, Error>) -> T {
        if !self.ended {
            match how(&mut self.from) {
                Ok(x) => return x,
                Err(_) => self.ended = true,
            }
        }
        T::default()
    }
    pub(crate) fn u8(&mut self) -> u8 {
        self.read(Reader::r_u8)
    }
    pub(crate) fn u16(&mut self) -> u16 {
        self.read(Reader::r_u16)
    }
    pub(crate) fn float(&mut self) -> f32 {
        self.read(Reader::r_float)
    }
}

// ---- C interface, declared for C++ in src/xrGame/xr_rs_condition.h ---------------------------

#[cfg(any(not(windows), feature = "rigs"))]
/// `XrRsLifeCalls`: the C++ functions behind [`Life`].
#[repr(C)]
pub struct LifeCalls {
    armor: unsafe extern "C" fn(*mut c_void, f32, *mut u32) -> f32,
    /// Returns the kind of hit, or [`THROWN`].
    before: unsafe extern "C" fn(*mut c_void, *mut f32, f32) -> u32,
    /// Not 0 if a script threw.
    losing: unsafe extern "C" fn(*mut c_void, u32, f32) -> i32,
    /// `::Random`
    random: *mut Random,
}

#[cfg(any(not(windows), feature = "rigs"))]
/// Not a kind of hit: a script threw.
const THROWN: u32 = u32::MAX;

#[cfg(any(not(windows), feature = "rigs"))]
struct CLife<'a> {
    calls: &'a LifeCalls,
    ctx: *mut c_void,
}

// The safety of all of these rests on the C++ side keeping to the header.
#[cfg(any(not(windows), feature = "rigs"))]
impl Life for CLife<'_> {
    fn armor(&mut self, power: f32, add_wound: bool) -> (f32, bool) {
        let mut wounds = add_wound.into();
        let power = unsafe { (self.calls.armor)(self.ctx, power, &mut wounds) };
        (power, wounds != 0)
    }
    fn before(&mut self, mut power: f32, part: f32) -> (f32, u32) {
        let kind = unsafe { (self.calls.before)(self.ctx, &mut power, part) };
        stop::if_thrown(kind == THROWN);
        (power, kind)
    }
    fn random(&mut self) -> &mut Random {
        unsafe { &mut *self.calls.random }
    }
    fn losing(&mut self, how: u32, health: f32) {
        stop::if_thrown(unsafe { (self.calls.losing)(self.ctx, how, health) } != 0)
    }
}

/// To be given to [`xr_rs_condition_free`].
#[no_mangle]
pub extern "C" fn xr_rs_condition_new() -> *mut Condition {
    Box::into_raw(Box::new(Condition::new()))
}

/// # Safety
/// `c` must come from [`xr_rs_condition_new`], and nothing may use it any more.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_free(c: *mut Condition) {
    drop(Box::from_raw(c));
}

/// # Safety
/// `c` must come from [`xr_rs_condition_new`]. The same goes for all of these.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_reinit(c: *mut Condition) {
    (*c).begin_again();
}

/// `LoadCondition`, with `two_hits` only `LoadTwoHitsDeathParams`
///
/// # Safety
/// `config` must keep to `xr_rs_config.h`, and `name` end with a zero byte.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_read(c: *mut Condition, config: *const Config, name: *const c_char, two_hits: u32) {
    until_thrown(|| {
        let entity = Section::new(&*config, CStr::from_ptr(name));
        if two_hits != 0 {
            (*c).read_two_hits(&entity);
        } else {
            (*c).read_of(&entity);
        }
    });
}

/// Also for things that are not alive: `to` has a number for each kind of hit.
///
/// # Safety
/// As [`xr_rs_condition_read`]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_immunities_read(config: *const Config, name: *const c_char, add: u32, to: *mut Sizes) {
    until_thrown(|| read_immunities(&Section::new(&*config, CStr::from_ptr(name)), add != 0, &mut *to));
}

#[cfg(any(not(windows), feature = "rigs"))]
/// Returns 0 if there is no such kind of hit. `wound` gets the one that the hit made or made worse, or null.
///
/// # Safety
/// The pointers must point to what they say and keep to `xr_rs_condition.h`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_hit(
    c: *mut Condition,
    calls: *const LifeCalls,
    ctx: *mut c_void,
    h: *const Hit,
    on_server: u32,
    wound: *mut *mut Wound,
) -> i32 {
    let mut known = true;
    until_thrown(|| match hit::hit(&mut Subject::new(c, on_server != 0, false), &mut CLife { calls: &*calls, ctx }, &*h) {
        Some(it) => *wound = it,
        None => known = false,
    });
    known.into()
}

/// # Safety
/// See [`xr_rs_condition_reinit`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_bleeding(c: *const Condition) -> f32 {
    (*c).bleeding()
}

/// Returns 0 if the packet is full.
///
/// # Safety
/// See [`xr_rs_condition_reinit`]. `to` must be a `NET_Packet`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_save(c: *const Condition, to: *mut NetPacket) -> i32 {
    (*c).save(&mut *to).is_ok().into()
}

/// Returns how many bytes it has read. `ended` gets 1 if there were too few.
///
/// # Safety
/// See [`xr_rs_condition_reinit`]. `data` must point to `size` bytes, if there are any.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_condition_load(c: *mut Condition, data: *const u8, size: u32, on_server: u32, ended: *mut u32) -> u32 {
    let data = if size == 0 { &[] } else { core::slice::from_raw_parts(data, size as usize) };
    let Ok(mut from) = Saved::new(data) else {
        *ended = 1;
        return 0;
    };
    (*c).load(&mut from, on_server != 0);
    *ended = from.ended.into();
    from.from.tell() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn layout() {
        assert_eq!((offset_of!(Condition, body), offset_of!(Condition, change), offset_of!(Condition, immunities)), (8, 184, 216));
        assert_eq!((offset_of!(Condition, wound_list), offset_of!(Condition, player), size_of::<Medicine>()), (272, 288, 36));
    }

    #[test]
    fn wounds_come_and_go() {
        let mut c = Condition::new();
        c.wound_of(3).add(0.5, kind::WOUND);
        let first: *const Wound = c.wound_of(3);
        c.wound_of(4).healed = 1;
        assert_eq!((c.wound_count, c.wound_of(3) as *const Wound), (2, first));
        c.keep_wounds(|w| w.healed == 0);
        assert_eq!((c.wound_count, unsafe { &**c.wound_list } as *const Wound), (1, first));
        c.begin_again();
        assert_eq!(c.wound_count, 0);
    }

    #[test]
    fn a_save_that_ends_early_is_read_as_zeros() {
        let mut c = Condition::new();
        c.wound_of(7).add(10.0, kind::STRIKE);
        c.body.power = 0.25;
        let mut packet = NetPacket::new();
        c.save(&mut packet).unwrap();
        let bytes = packet.bytes().to_vec();
        assert_eq!(bytes.len(), 1 + 16 + 1 + 12);
        let mut read = Condition::new();
        let mut from = Saved::new(&bytes).unwrap();
        read.load(&mut from, true);
        assert!(!from.ended && read.body.power == 0.25 && read.wounds[0].bone == 7 && read.wounds[0].total() > 9.99);
        let mut from = Saved::new(&bytes[..20]).unwrap();
        read.load(&mut from, true);
        assert!(from.ended && read.wounds.len() == 1 && read.wounds[0].total() == 0.0);
    }
}
