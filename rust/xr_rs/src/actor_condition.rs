//! The actor's power, hunger, alcohol and boosters over time, when they are too tired to walk, what
//! artefacts and clothes do to them, and what armour leaves of a hit. Ported from
//! `src/xrGame/ActorCondition.cpp`, `CustomOutfit.cpp`, `ActorHelmet.cpp` and the parts of
//! `Actor.cpp` about artefacts.
//!
//! The numbers are in a [`Player`], which is the part of a [`Condition`] that only the player has. Nothing here asks the
//! game: C++ gives everything that is needed.

use crate::condition::{number, number_or, read_change, Condition, Medicine, Saved};
use crate::hit::{kind, power_loss, Body, Change};
use crate::items::{bones::Bones, carried};
use crate::math::scalar::{clamp, max, min};
use crate::math::EPS;
use crate::net_packet::{self, NetPacket};
use crate::object::Object;
use crate::weather_config::Section;
use core::ffi::CStr;
use core::ptr::null;

/// `ALife::EInfluenceType`
mod zone {
    pub const RADIATION: usize = 0;
    pub const FIRE: usize = 1;
    pub const ACID: usize = 2;
    pub const PSY: usize = 3;
    pub const ELECTRA: usize = 4;
    pub const COUNT: usize = 5;
}

/// `CActorCondition::m_condition_flags`: which callbacks the scripts have had.
mod flag {
    pub const POWER: u16 = 1 << 0;
    pub const MAX_POWER: u16 = 1 << 1;
    pub const BLEEDING: u16 = 1 << 2;
    pub const SATIETY: u16 = 1 << 3;
    pub const RADIATION: u16 = 1 << 4;
    pub const WEAPON_JAMMED: u16 = 1 << 5;
    pub const PSY_HEALTH: u16 = 1 << 6;
    /// Not a callback: carries too much to walk.
    pub const TOO_HEAVY: u16 = 1 << 7;
    pub const TOO_HEAVY_TOLD: u16 = 1 << 8;
}

/// A number for when the actor is awake and one for when they sleep.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Speed {
    pub(crate) awake: f32,
    pub(crate) asleep: f32,
}

impl Speed {
    pub(crate) fn at(self, asleep: bool) -> f32 {
        if asleep {
            self.asleep
        } else {
            self.awake
        }
    }
}

/// Something holds from `begin` down, and stops above `end`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Limits {
    begin: f32,
    end: f32,
}

/// `SActorBody`: the numbers that only the actor has.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Actor {
    /// Only scripts use it.
    pub(crate) psy_bar: f32,
    pub(crate) alcohol: f32,
    pub(crate) v_alcohol: Speed,
    pub(crate) satiety: f32,
    pub(crate) satiety_change: f32,
    pub(crate) v_satiety: Speed,
    pub(crate) v_satiety_power: Speed,
    pub(crate) v_satiety_health: Speed,
    pub(crate) satiety_critical: f32,
    pub(crate) power_leak: Speed,
    pub(crate) jump_power: f32,
    pub(crate) stand_power: f32,
    pub(crate) walk_power: f32,
    pub(crate) jump_weight_power: f32,
    pub(crate) walk_weight_power: f32,
    pub(crate) overweight_walk: f32,
    pub(crate) overweight_jump: f32,
    pub(crate) accel: f32,
    pub(crate) sprint: f32,
    pub(crate) max_walk_weight: f32,
    pub(crate) carry_weight_boost: f32,
    pub(crate) zone_max_power: [f32; zone::COUNT],
    pub(crate) zone_danger: [f32; zone::COUNT],
    /// Up to when monsters and materials have had their influence.
    pub(crate) time_affected: f32,
    pub(crate) max_power_restore_speed: f32,
    pub(crate) max_wound_protection: f32,
    pub(crate) max_fire_wound_protection: f32,
    pub(crate) limping_power: Limits,
    pub(crate) walk_limits: Limits,
    pub(crate) sprint_limits: Limits,
    pub(crate) limping_health: Limits,
    pub(crate) flags: u16,
    pub(crate) limping: u8,
    pub(crate) cannot_walk: u8,
    pub(crate) cannot_sprint: u8,
}

/// `SActorCondition`: what the actor has besides a [`Condition`]. C++ sees everything up to `boosters`.
#[repr(C)]
pub struct Player {
    pub(crate) actor: Actor,
    /// What a second changes while they sleep
    pub(crate) change_asleep: Change,
    /// Taken last, if it works for some time
    pub(crate) medicine: Medicine,
    /// `boosters` for C++
    booster_list: *const Booster,
    booster_count: u32,
    /// One of a kind, in the order of their kinds. To be changed only with [`Self::put_booster`] and [`Self::keep_boosters`]
    boosters: Vec<Booster>,
    pub(crate) thresholds: Thresholds,
    /// The end has begun, and as long as its effect runs they have this health.
    pub(crate) end: Option<Option<f32>>,
}

impl Player {
    pub(crate) fn new(now: f32) -> Self {
        let actor =
            Actor { satiety: 1.0, max_walk_weight: 50.0, zone_max_power: [1.0; zone::COUNT], time_affected: now, ..Actor::default() };
        let medicine = Medicine { time_current: -1.0, ..Medicine::default() };
        Self {
            actor,
            change_asleep: Change::default(),
            medicine,
            booster_list: null(),
            booster_count: 0,
            boosters: Vec::new(),
            thresholds: Thresholds::default(),
            end: None,
        }
    }

    pub(crate) fn has_boosters(&self) -> bool {
        !self.boosters.is_empty()
    }

    /// In the order of their kinds
    pub(crate) fn boosters(&self) -> &[Booster] {
        &self.boosters
    }
    pub(crate) fn booster(&self, at: u32) -> Option<Booster> {
        self.boosters.get(at as usize).copied()
    }

    /// `reinit`
    pub(crate) fn begin_again(&mut self) {
        self.actor.limping = 0;
        self.actor.satiety = 1.0;
    }

    /// `ChangeSatiety`, `ChangeAlcohol`
    pub(crate) fn eat(&mut self, satiety: f32, alcohol: f32) {
        self.actor.satiety_change += satiety;
        self.actor.alcohol += alcohol;
    }

    fn show_boosters(&mut self) {
        self.booster_list = self.boosters.as_ptr();
        self.booster_count = self.boosters.len() as u32;
    }

    fn find_booster(&self, kind: u32) -> Result<usize, usize> {
        self.boosters.binary_search_by_key(&(kind as i32), |b| b.kind as i32)
    }

    fn put_booster(&mut self, b: Booster) {
        match self.find_booster(b.kind) {
            Ok(i) => self.boosters[i] = b,
            Err(i) => self.boosters.insert(i, b),
        }
        self.show_boosters();
    }

    fn keep_boosters(&mut self, which: impl FnMut(&mut Booster) -> bool) {
        self.boosters.retain_mut(which);
        self.show_boosters();
    }

    /// `CActorCondition::LoadCondition`
    pub(crate) fn read(&mut self, from: &Section) {
        self.change_asleep = read_change(from, true);
        let n = |key| number(from, key);
        self.actor = Actor {
            jump_power: n(c"jump_power"),
            stand_power: n(c"stand_power"),
            walk_power: n(c"walk_power"),
            jump_weight_power: n(c"jump_weight_power"),
            walk_weight_power: n(c"walk_weight_power"),
            overweight_walk: n(c"overweight_walk_k"),
            overweight_jump: n(c"overweight_jump_k"),
            accel: n(c"accel_k"),
            sprint: n(c"sprint_k"),
            limping_health: Limits { begin: n(c"limping_health_begin"), end: n(c"limping_health_end") },
            limping_power: Limits { begin: n(c"limping_power_begin"), end: n(c"limping_power_end") },
            walk_limits: Limits { begin: n(c"cant_walk_power_begin"), end: n(c"cant_walk_power_end") },
            sprint_limits: Limits { begin: n(c"cant_sprint_power_begin"), end: n(c"cant_sprint_power_end") },
            power_leak: Speed { awake: n(c"max_power_leak_speed"), asleep: n(c"max_power_leak_speed_sleep") },
            v_alcohol: Speed { awake: n(c"alcohol_v"), asleep: n(c"alcohol_v_sleep") },
            satiety_critical: clamp(n(c"satiety_critical"), 0.0, 1.0),
            v_satiety: Speed { awake: n(c"satiety_v"), asleep: n(c"satiety_v_sleep") },
            v_satiety_power: Speed { awake: n(c"satiety_power_v"), asleep: n(c"satiety_power_v_sleep") },
            v_satiety_health: Speed { awake: n(c"satiety_health_v"), asleep: n(c"satiety_health_v_sleep") },
            max_walk_weight: n(c"max_walk_weight"),
            carry_weight_boost: 0.0,
            // In the order of `zone`
            zone_max_power: [
                n(c"radio_zone_max_power"),
                n(c"fire_zone_max_power"),
                n(c"acid_zone_max_power"),
                n(c"psi_zone_max_power"),
                n(c"electra_zone_max_power"),
            ],
            max_power_restore_speed: n(c"max_power_restore_speed"),
            max_wound_protection: number_or(from, c"max_wound_protection", 1.0),
            max_fire_wound_protection: number_or(from, c"max_fire_wound_protection", 1.0),
            ..self.actor
        };
        let a = &self.actor;
        for limits in [&a.limping_health, &a.limping_power, &a.walk_limits, &a.sprint_limits] {
            assert!(limits.begin <= limits.end, "the condition of the player: a limit ends before it begins");
        }
        self.thresholds = Thresholds::read(&from.other(c"tutorial_conditions_thresholds"));
    }

    /// `CActorCondition::save`
    pub(crate) fn save(&self, to: &mut NetPacket) -> net_packet::Result<()> {
        to.w_float(self.actor.alcohol)?;
        to.w_u16(self.actor.flags)?;
        to.w_float(self.actor.satiety)?;
        let m = &self.medicine;
        for x in [m.health, m.power, m.satiety, m.radiation, m.wounds_heal, m.max_power_up, m.alcohol, m.time_total, m.time_current] {
            to.w_float(x)?;
        }
        to.w_u8(self.boosters.len() as u8)?;
        for b in &self.boosters {
            to.w_u8(b.kind as u8)?;
            to.w_float(b.value)?;
            to.w_float(b.time)?;
        }
        Ok(())
    }
}

/// `CActorCondition::load`, if it is the actor
pub(crate) fn load(c: &mut Condition, from: &mut Saved, on_server: bool) {
    let Some(player) = &mut c.player else { return };
    player.actor.alcohol = from.float();
    player.actor.flags = from.u16();
    player.actor.satiety = from.float();
    let m = &mut player.medicine;
    for x in [
        &mut m.health,
        &mut m.power,
        &mut m.satiety,
        &mut m.radiation,
        &mut m.wounds_heal,
        &mut m.max_power_up,
        &mut m.alcohol,
        &mut m.time_total,
        &mut m.time_current,
    ] {
        *x = from.float();
    }
    for _ in 0..from.u8() {
        let (kind, value, time) = (from.u8().into(), from.float(), from.float());
        put_booster(c, Booster { time, value, kind });
        if on_server {
            boost(&mut who(c, 1), kind, value);
        }
    }
}

fn put_booster(c: &mut Condition, b: Booster) {
    if let Some(player) = &mut c.player {
        player.put_booster(b);
    }
}

/// The actor
pub struct Who<'a> {
    body: &'a mut Body,
    health: f32,
    actor: &'a mut Actor,
    change: [&'a mut Change; 2],
    on_server: bool,
    asleep: bool,
}

impl Who<'_> {
    fn speed(&self, v: Speed) -> f32 {
        v.at(self.asleep)
    }
    /// `CanBeHarmed`
    fn can_be_harmed(&self) -> bool {
        self.on_server && self.body.can_be_harmed != 0
    }
    /// What medicines let them carry more
    pub(crate) fn carries_more(&self) -> f32 {
        self.actor.carry_weight_boost
    }
    pub(crate) fn alcohol(&self) -> f32 {
        self.actor.alcohol
    }
    /// The scripts have been told that the weapon jams.
    pub(crate) fn knows_of_weapon(&self) -> bool {
        self.actor.flags & flag::WEAPON_JAMMED != 0
    }
    /// `SetMaxPower`
    fn set_max_power(&mut self, x: f32) {
        self.body.set_max_power(x);
    }
}

// ---- power -------------------------------------------------------------------------------

/// `XrRsEffortCosts`: what an effort costs by the console
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Costs {
    pub(crate) factor: f32,
    pub(crate) bias: f32,
    /// `g_progressive_stamina_cost`: the cost of walking grows with the weight.
    pub(crate) progressive: bool,
}

impl Costs {
    /// `worn`: the factors of the outfit, the helmet and the backpack
    pub(crate) fn with(self, worn: [Option<f32>; 3]) -> Worn {
        Worn { worn, costs: self }
    }
}

/// How much less an effort costs with what is worn
pub struct Worn {
    worn: [Option<f32>; 3],
    costs: Costs,
}

impl Worn {
    /// `CEntityCondition::HitPowerEffect`
    fn cost(&self, power: f32) -> f32 {
        power_loss(power, self.worn, self.costs.factor, self.costs.bias)
    }
}

/// What takes power
#[derive(Clone, Copy, Debug)]
pub enum Effort {
    /// `PowerHit`: this much, less what clothes save if `worn`.
    Hit { power: f32, worn: bool },
    /// `ConditionJump`. `weight` is a share of what can be carried.
    Jump { weight: f32 },
    /// `ConditionWalk`
    Walk { weight: f32, accel: bool, sprint: bool },
    /// `ConditionStand`
    Stand,
}

pub fn effort(w: &mut Who, worn: &Worn, e: Effort) {
    let a = &*w.actor;
    let over = |weight: f32, factor: f32| if weight > 1.0 { factor } else { 1.0 };
    let cost = match e {
        Effort::Hit { power, worn: false } => power,
        Effort::Hit { power, worn: true } => worn.cost(power),
        Effort::Jump { weight } => worn.cost(a.jump_power + a.jump_weight_power * weight * over(weight, a.overweight_jump)),
        Effort::Walk { weight, accel, sprint } => {
            let by_weight = if worn.costs.progressive {
                a.walk_weight_power * a.overweight_walk * weight
            } else {
                a.walk_weight_power * weight * over(weight, a.overweight_walk)
            };
            let pace = match (accel, sprint) {
                (false, _) => 1.0,
                (true, false) => a.accel,
                (true, true) => a.sprint,
            };
            worn.cost((a.walk_power + by_weight) * (w.body.delta_time * pace))
        }
        Effort::Stand => a.stand_power * w.body.delta_time,
    };
    w.body.power = clamp(w.body.power - cost, 0.0, 1.0);
}

/// What the actor did since the last update
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub rides: bool,
    pub moves: bool,
    pub accel: bool,
    pub sprint: bool,
    pub weight: f32,
    pub max_weight: f32,
}

/// Walking and standing take power, and over the hours the actor tires. Riding, they rest.
pub fn live(w: &mut Who, worn: &Worn, m: &Moment) {
    if m.rides {
        w.set_max_power(1.0);
    } else {
        let e = if m.moves {
            Effort::Walk { weight: m.weight / m.max_weight, accel: m.accel, sprint: m.sprint }
        } else {
            Effort::Stand
        };
        effort(w, worn, e);
        let share = 1.0 + min(m.weight, m.max_weight) / m.max_weight + max(0.0, (m.weight - m.max_weight) / 10.0);
        let leak = w.speed(w.actor.power_leak);
        w.set_max_power(w.body.power_max - leak * w.body.delta_time * share);
    }
    sober_up(w);
}

/// Alcohol wears off.
pub fn sober_up(w: &mut Who) {
    let v = w.speed(w.actor.v_alcohol);
    w.actor.alcohol = clamp(w.actor.alcohol + v * w.body.delta_time, 0.0, 1.0);
}

/// `CActorCondition::UpdateSatiety`: hunger grows, and gives or takes health and power.
/// `god_mode` is the cheat that still lets the actor get hungry.
pub fn satiety(w: &mut Who, god_mode: bool) {
    let time = w.body.delta_time;
    let v_power = w.speed(w.actor.v_satiety_power);
    let v = w.speed(w.actor.v_satiety);
    let a = &mut *w.actor;
    a.satiety = clamp(a.satiety + a.satiety_change, 0.0, 1.0);
    a.satiety_change = 0.0;
    if a.satiety > 0.0 {
        a.satiety = clamp(a.satiety - v * time, 0.0, 1.0);
    }

    let (now, critical) = (a.satiety, a.satiety_critical);
    let share = (now - critical) / if now >= critical { 1.0 - critical } else { critical };
    if w.can_be_harmed() && !god_mode {
        w.body.delta_health += w.speed(w.actor.v_satiety_health) * share * time;
        w.body.delta_power += v_power * now * time;
    }
}

// ---- boosters ----------------------------------------------------------------------------

/// `EBoostParams`
mod boost_type {
    pub const HEALTH: u32 = 0;
    pub const POWER: u32 = 1;
    pub const RADIATION: u32 = 2;
    pub const BLEEDING: u32 = 3;
    pub const MAX_WEIGHT: u32 = 4;
    pub const RADIATION_PROTECTION: u32 = 5;
    pub const TELEPATIC_PROTECTION: u32 = 6;
    pub const CHEMICAL_BURN_PROTECTION: u32 = 7;
    pub const BURN_IMMUNITY: u32 = 8;
    pub const SHOCK_IMMUNITY: u32 = 9;
    pub const RADIATION_IMMUNITY: u32 = 10;
    pub const TELEPATIC_IMMUNITY: u32 = 11;
    pub const CHEMICAL_BURN_IMMUNITY: u32 = 12;
    pub const EXPLOSION_IMMUNITY: u32 = 13;
    pub const STRIKE_IMMUNITY: u32 = 14;
    pub const FIRE_WOUND_IMMUNITY: u32 = 15;
    pub const WOUND_IMMUNITY: u32 = 16;
}

/// The line of a config that has the value of a booster, by its kind
const BOOSTER_KEYS: [&CStr; 17] = [
    c"boost_health_restore",
    c"boost_power_restore",
    c"boost_radiation_restore",
    c"boost_bleeding_restore",
    c"boost_max_weight",
    c"boost_radiation_protection",
    c"boost_telepat_protection",
    c"boost_chemburn_protection",
    c"boost_burn_immunity",
    c"boost_shock_immunity",
    c"boost_radiation_immunity",
    c"boost_telepat_immunity",
    c"boost_chemburn_immunity",
    c"boost_explosion_immunity",
    c"boost_strike_immunity",
    c"boost_fire_wound_immunity",
    c"boost_wound_immunity",
];

/// `SBooster`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Booster {
    pub(crate) time: f32,
    pub(crate) value: f32,
    pub(crate) kind: u32,
}

/// What a booster of this type changes, by `value`.
pub fn boost(w: &mut Who, kind: u32, value: f32) {
    let b = &mut *w.body;
    let one = match kind {
        boost_type::HEALTH => return w.change.iter_mut().for_each(|c| c.health_restore += value),
        boost_type::RADIATION => return w.change.iter_mut().for_each(|c| c.radiation += value),
        boost_type::BLEEDING => return w.change.iter_mut().for_each(|c| c.wound_incarnation += value),
        boost_type::POWER => {
            w.actor.v_satiety_power.awake += value;
            w.actor.v_satiety_power.asleep += value;
            return;
        }
        boost_type::MAX_WEIGHT => &mut w.actor.carry_weight_boost,
        boost_type::RADIATION_PROTECTION => &mut b.radiation_protection,
        boost_type::TELEPATIC_PROTECTION => &mut b.telepatic_protection,
        boost_type::CHEMICAL_BURN_PROTECTION => &mut b.chemical_burn_protection,
        boost_type::BURN_IMMUNITY => &mut b.burn_immunity,
        boost_type::SHOCK_IMMUNITY => &mut b.shock_immunity,
        boost_type::RADIATION_IMMUNITY => &mut b.radiation_immunity,
        boost_type::TELEPATIC_IMMUNITY => &mut b.telepatic_immunity,
        boost_type::CHEMICAL_BURN_IMMUNITY => &mut b.chemical_burn_immunity,
        boost_type::EXPLOSION_IMMUNITY => &mut b.explosion_immunity,
        boost_type::STRIKE_IMMUNITY => &mut b.strike_immunity,
        boost_type::FIRE_WOUND_IMMUNITY => &mut b.fire_wound_immunity,
        boost_type::WOUND_IMMUNITY => &mut b.wound_immunity,
        _ => return,
    };
    *one += value;
}

/// How many kinds there are (`eBoostMaxCount`). Saves can have others, which do nothing and never end.
/// Somebody who eats or drinks
pub struct Eater {
    who: Object,
    condition: *mut Condition,
}

impl Eater {
    /// Somebody who is a [`Kind::EntityAlive`](crate::object::Kind::EntityAlive)
    pub(crate) fn new(who: Object) -> Self {
        Eater { who, condition: who.as_living().condition }
    }

    unsafe fn sounds(&self, thing: &Section) {
        if let Some(player) = crate::player::Player::of(self.who).filter(|_| self.who.is_local() && crate::things::viewer() == Some(self.who)) {
            player.voice().uses(thing);
        }
    }

    /// `CEatableItem::UseBy`: what the config says of the thing. Only the player has boosters, and no other medicine as long as one works.
    pub(crate) unsafe fn eats(&self, thing: &Section) {
        let medicine = Medicine::of(thing);
        let of_player = (*self.condition).player.as_ref();
        if of_player.is_none_or(|player| !(player.medicine.time_current > 0.0)) {
            self.sounds(thing);
            (*self.condition).swallow(&medicine, true);
        }
        if (*self.condition).player.is_none() {
            return;
        }
        for (kind, key) in (0..).zip(BOOSTER_KEYS) {
            if thing.ask_text(key, false).is_none() {
                continue;
            }
            let booster = Booster { time: number(thing, c"boost_time"), value: number(thing, key), kind };
            if booster.value > 0.0 {
                self.sounds(thing);
                boost_for_a_while(&mut *self.condition, crate::player::Player::of(self.who).map_or(1, |player| player.life_flags()), booster);
            }
        }
    }
}

const KINDS: i32 = BOOSTER_KEYS.len() as i32;

/// `CActorCondition::UpdateBoosters`: time passes for the boosters at work.
pub(crate) fn pass_boosters(c: &mut Condition, flags: u32, time_factor: f32) {
    let passed = c.body.delta_time / time_factor;
    let mut ended = Vec::new();
    if let Some(player) = &mut c.player {
        player.keep_boosters(|b| {
            if b.kind as i32 >= KINDS {
                return true;
            }
            b.time -= passed;
            let ends = b.time <= 0.0;
            if ends {
                ended.push(*b);
            }
            !ends
        });
    }
    lose(c, flags, &ended);
}

/// These boosters do nothing any more.
fn lose(c: &mut Condition, flags: u32, boosters: &[Booster]) {
    let mut w = who(c, flags);
    if w.on_server {
        for b in boosters {
            boost(&mut w, b.kind, -b.value);
        }
    }
}

/// `ClearBoosters`: as if the time of all of them had run out.
pub(crate) fn lose_all(c: &mut Condition, flags: u32) {
    let mut all = Vec::new();
    if let Some(player) = &mut c.player {
        all.clone_from(&player.boosters);
        player.keep_boosters(|_| false);
    }
    lose(c, flags, &all);
}

/// `CActorCondition::ApplyBooster`: whether the new booster takes the place of the old one of the
/// same type. The one that does more over its time stays.
pub fn take_booster(w: &mut Who, new: &Booster, old: Option<&Booster>) -> bool {
    if let Some(old) = old {
        if new.value * new.time < old.value * old.time {
            return false;
        }
        if w.on_server {
            boost(w, old.kind, -old.value);
        }
    }
    if w.on_server {
        boost(w, new.kind, new.value);
    }
    true
}

// ---- thresholds --------------------------------------------------------------------------

/// What the actor is too tired for: 0 to walk (`IsCantWalk`), 1 to sprint (`IsCantSprint`), 2 to
/// walk without a limp (`IsLimping`).
pub fn tired(w: &mut Who, what: u32) -> bool {
    let (power, health, a) = (w.body.power, w.health, &mut *w.actor);
    let holds = |x: f32, limits: Limits| (x < limits.begin, x > limits.end);
    let ((begins, ends), state) = match what {
        0 => (holds(power, a.walk_limits), &mut a.cannot_walk),
        1 => (holds(power, a.sprint_limits), &mut a.cannot_sprint),
        _ => {
            let (by_power, by_health) = (holds(power, a.limping_power), holds(health, a.limping_health));
            ((by_power.0 || by_health.0, by_power.1 && by_health.1), &mut a.limping)
        }
    };
    if begins {
        *state = 1;
    } else if ends {
        *state = 0;
    }
    *state != 0
}

/// `CActorCondition::IsCantWalkWeight`
pub fn too_heavy(w: &mut Who, weight: f32, max_weight: f32) -> bool {
    let heavy = weight > max_weight;
    if heavy {
        w.actor.flags |= flag::TOO_HEAVY;
    } else {
        w.actor.flags &= !flag::TOO_HEAVY;
    }
    heavy
}

/// From where on the scripts are told: `[tutorial_conditions_thresholds]`
#[derive(Clone, Copy, Debug, Default)]
pub struct Thresholds {
    power: f32,
    max_power: f32,
    bleeding: f32,
    satiety: f32,
    radiation: f32,
    weapon_jammed: f32,
    psy_health: f32,
}

impl Thresholds {
    fn read(from: &Section) -> Thresholds {
        let n = |key| number(from, key);
        Thresholds {
            power: n(c"power"),
            max_power: n(c"max_power"),
            bleeding: n(c"bleeding"),
            satiety: n(c"satiety"),
            radiation: n(c"radiation"),
            weapon_jammed: n(c"weapon_jammed"),
            psy_health: n(c"psy_health"),
        }
    }
}

/// `CActorCondition::UpdateTutorialThresholds`: which callback of the scripts is due, from 1. Each
/// comes once, and only one at a time. `weapon` is the condition of the one in hand.
pub fn next_event(w: &mut Who, t: &Thresholds, bleeding: f32, weapon: f32) -> Option<u32> {
    let (b, a) = (&*w.body, &mut *w.actor);
    let events = [
        (flag::POWER, b.power < t.power),
        (flag::MAX_POWER, b.power_max < t.max_power),
        (flag::BLEEDING, bleeding > t.bleeding),
        (flag::SATIETY, a.satiety < t.satiety),
        (flag::RADIATION, b.radiation > t.radiation),
        (flag::PSY_HEALTH, b.psy_health < t.psy_health),
        (flag::TOO_HEAVY_TOLD, a.flags & flag::TOO_HEAVY != 0),
        (flag::WEAPON_JAMMED, weapon < t.weapon_jammed),
    ];
    let i = events.iter().position(|&(told, reached)| reached && a.flags & told == 0)?;
    a.flags |= events[i].0;
    Some(i as u32 + 1)
}

// ---- influences --------------------------------------------------------------------------

/// Seconds between two hits by influences.
const ROUND: f32 = 0.1;

/// How many hits by influences are due. At most the last three are made up for.
pub fn influence_rounds(w: &mut Who, now: f32) -> u32 {
    let at = &mut w.actor.time_affected;
    if *at + ROUND > now {
        return 0;
    }
    *at = clamp(*at, now - ROUND * 3.0, now);
    let mut rounds = 0;
    while *at + ROUND < now {
        *at += ROUND;
        rounds += 1;
    }
    rounds
}

/// What a monster does to those near it
#[derive(Clone, Copy, Debug)]
pub struct Influence {
    pub radiation: f32,
    pub psy: f32,
    pub fire: f32,
}

/// What the material under the actor's feet and monsters do in a round. 0 if it is not worth a hit.
pub fn influence(material: f32, monsters: &[Influence]) -> Influence {
    let start = Influence { radiation: material, psy: 0.0, fire: 0.0 };
    let sum = monsters.iter().fold(start, |sum, m| Influence {
        radiation: sum.radiation + m.radiation,
        psy: sum.psy + m.psy,
        fire: sum.fire + m.fire,
    });
    let damage = |x: f32| if x * ROUND > EPS { x * ROUND } else { 0.0 };
    Influence { radiation: damage(sum.radiation), psy: damage(sum.psy), fire: damage(sum.fire) }
}

/// `CActorCondition::GetZoneMaxPower`: the power that the interface shows as full.
pub fn zone_max_power(a: &Actor, hit: u32) -> f32 {
    let zone = match hit {
        kind::RADIATION => zone::RADIATION,
        kind::BURN | kind::LIGHT_BURN => zone::FIRE,
        kind::CHEMICAL_BURN => zone::ACID,
        kind::TELEPATIC => zone::PSY,
        kind::SHOCK => zone::ELECTRA,
        kind::WOUND => return a.max_wound_protection,
        _ => return 1.0,
    };
    a.zone_max_power[zone]
}

/// `CActorCondition::SetZoneDanger`
pub fn set_danger(a: &mut Actor, zone: usize, danger: f32) {
    if let Some(x) = a.zone_danger.get_mut(zone) {
        *x = clamp(danger, 0.0, 1.0);
    }
}

/// `CActorCondition::GetZoneDanger` of all zones but radiation
pub fn danger(a: &Actor) -> f32 {
    clamp(a.zone_danger[1..].iter().fold(0.0, |sum, x| sum + x), 0.0, 1.5)
}

/// `DisableSprint`
pub fn stops_sprint(hit: u32) -> bool {
    hit != kind::TELEPATIC && !by_field(hit)
}

/// `PlayHitSound`
pub fn makes_sound(hit: u32, damage: f32) -> bool {
    hit != kind::TELEPATIC && (!by_field(hit) || damage > 0.017)
}

/// `HitSlowmo`: how much a hit slows the actor down.
pub fn slowmo(hit: u32, damage: f32) -> f32 {
    if hit == kind::WOUND || hit == kind::STRIKE {
        clamp(damage, 0.0, 1.0)
    } else {
        0.0
    }
}

fn by_field(hit: u32) -> bool {
    matches!(hit, kind::RADIATION | kind::BURN | kind::LIGHT_BURN | kind::CHEMICAL_BURN)
}

// ---- artefacts and armour ----------------------------------------------------------------

/// What an artefact, an outfit or a helmet does in a second.
#[derive(Clone, Copy, Debug, Default)]
pub struct Effect {
    /// Only of an artefact: how much of the rest it still does.
    pub condition: f32,
    pub bleeding: f32,
    pub health: f32,
    pub power: f32,
    pub satiety: f32,
    pub radiation: f32,
}

/// `CActor::UpdateArtefactsOnBeltAndOutfit`, without what it does for wounds.
pub fn wear(w: &mut Who, artefacts: &[Effect], outfit: Option<&Effect>, helmet: Option<&Effect>, time: f32) {
    let (harmed, immunity) = (w.can_be_harmed(), w.body.radiation_immunity);
    let mut change = |health: f32, power: f32, satiety: f32, radiation: f32| {
        // `ChangeHealth`
        w.body.delta_health += if harmed || health > 0.0 { health } else { 0.0 };
        w.body.delta_power += power;
        w.actor.satiety_change += satiety;
        w.body.delta_radiation += radiation;
    };
    for a in artefacts {
        let mut radiation = a.radiation * a.condition;
        if radiation > 0.0 {
            radiation -= immunity;
            if radiation < 0.0 {
                radiation = 0.0;
            }
        }
        change(a.health * a.condition * time, a.power * a.condition * time, a.satiety * a.condition * time, radiation * time);
    }
    if outfit.is_some() || helmet.is_some() {
        let sum = |get: fn(&Effect) -> f32| outfit.map_or(0.0, get) + helmet.map_or(0.0, get);
        change(sum(|x| x.health) * time, sum(|x| x.power) * time, sum(|x| x.satiety) * time, sum(|x| x.radiation) * time);
    }
}

/// `CActor::HitArtefactsOnBelt`: what artefacts with these immunities leave of a hit.
pub fn absorb(power: f32, immunities: impl Iterator<Item = f32>) -> f32 {
    clamp(immunities.fold(power, |power, x| power - x), 0.0, f32::MAX)
}

/// `SArmorHit`: a hit that meets an outfit or a helmet.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Armor {
    power: f32,
    /// How much armour the hit gets through.
    ap: f32,
    kind: u32,
    /// Of the bone that is hit. 0 or less is not covered.
    bone_armor: f32,
    /// The least that a bullet leaves.
    hit_frac: f32,
    ap_scale: f32,
    has_params: u32,
    param1: f32,
    param2: f32,
    protection: f32,
    immunity: f32,
    /// Whether it wears out
    wears: u32,
    condition: f32,
}

impl Armor {
    /// `hit`: its power, how it pierces armor and its kind; `state`: how badly the thing takes it, whether it wears out, and its condition
    pub fn of(worn: &carried::Worn, bones: &Bones, bone: i16, hit: (f32, f32, u32), state: (f32, bool, f32)) -> Armor {
        let ((power, ap, kind), (immunity, wears, condition)) = (hit, state);
        let [one, two] = worn.ways;
        Armor {
            power,
            ap,
            kind,
            bone_armor: if kind == kind::FIRE_WOUND { bones.of(bone).armor } else { 0.0 },
            hit_frac: bones.for_player(),
            ap_scale: bones.ap_scale,
            has_params: (one.there && two.there).into(),
            param1: one.value,
            param2: two.value,
            protection: worn.protection[kind as usize],
            immunity,
            wears: wears.into(),
            condition,
        }
    }

    pub fn condition(&self) -> f32 {
        self.condition
    }

    /// For the log
    pub fn told(&self) -> String {
        format!(
            "bone_armor({:.6}) [HitFracActor={:.6}] protection({:.6}) condition({:.6})",
            self.bone_armor, self.hit_frac, self.protection, self.condition
        )
    }
}

/// `CCustomOutfit::HitThroughArmor` and `CHelmet::HitThroughArmor`: the power that gets through.
pub fn through_armor(a: &mut Armor) -> f32 {
    let left = if a.kind == kind::FIRE_WOUND {
        if a.bone_armor <= 0.0 {
            return a.power;
        }
        let armor = a.bone_armor * a.condition;
        a.power
            * if a.has_params != 0 {
                if a.ap <= armor / a.param2 {
                    if a.ap <= armor * a.param2 {
                        a.hit_frac * a.param1
                    } else {
                        a.hit_frac
                    }
                } else {
                    let mut share = (a.ap - armor * a.param2) / (a.ap * (1.1 - armor * a.param1));
                    if a.ap / 2.0 > armor / a.param2 {
                        share /= a.param1;
                    }
                    clamp(share, a.hit_frac, 1.0)
                }
            } else if a.ap <= armor {
                a.hit_frac
            } else {
                clamp((a.ap - armor) / (a.ap * a.ap_scale), a.hit_frac, 1.0)
            }
    } else {
        // `eHitTypeWound_2` has no name in `kind`.
        let direct = matches!(a.kind, kind::STRIKE | kind::WOUND | kind::EXPLOSION | 9);
        let left = a.power - a.protection * a.condition * if direct { 1.0 } else { 0.1 };
        if left < 0.0 {
            0.0
        } else {
            left
        }
    };
    if a.wears != 0 {
        a.condition = clamp(a.condition - a.power * a.immunity, 0.0, 1.0);
    }
    left
}

/// The rest of `CActorCondition::ApplyBooster`: the new one takes the place of an old one of its kind.
pub(crate) fn boost_for_a_while(c: &mut Condition, flags: u32, new: Booster) {
    let old = c.player.as_ref().and_then(|p| Some(p.boosters[p.find_booster(new.kind).ok()?]));
    if take_booster(&mut who(c, flags), &new, old.as_ref()) {
        put_booster(c, new);
    }
}

// ---- C interface -------------------------------------------------------------------------
// Keep in step with `src/xrGame/xr_rs_condition.h`.

/// Of the flags: the actor sleeps
pub(crate) const ASLEEP: u32 = 2;

/// `flags` has bit 0 on the server and [`ASLEEP`].
///
/// Panics if it is somebody else.
pub(crate) fn who(c: &mut Condition, flags: u32) -> Who<'_> {
    let player = c.player.as_deref_mut().expect("the actor's condition");
    Who {
        body: &mut c.body,
        health: c.health,
        actor: &mut player.actor,
        change: [&mut c.change, &mut player.change_asleep],
        on_server: flags & 1 != 0,
        asleep: flags & ASLEEP != 0,
    }
}

/// Makes it the condition of the actor. `now` is in seconds.
///
/// # Safety
/// `c` must come from `xr_rs_condition_new`. The same goes for all of these.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_actorcond_new(c: *mut Condition, now: f32) {
    (*c).player = Some(Box::new(Player::new(now)));
}

/// [`boost_for_a_while`] for the test programs.
///
/// # Safety
/// See [`xr_rs_actorcond_new`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_actorcond_take_booster(c: *mut Condition, flags: u32, new: *const Booster) {
    boost_for_a_while(&mut *c, flags, *new);
}

/// # Safety
/// See [`xr_rs_actorcond_new`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_actorcond_too_heavy(c: *mut Condition, weight: f32, max_weight: f32) -> u32 {
    too_heavy(&mut who(&mut *c, 0), weight, max_weight).into()
}

/// # Safety
/// See [`xr_rs_actorcond_new`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_actorcond_set_danger(c: *mut Condition, zone: u32, danger: f32) {
    set_danger(who(&mut *c, 0).actor, zone as usize, danger);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn layout() {
        assert_eq!((size_of::<Actor>(), offset_of!(Actor, jump_power), offset_of!(Actor, zone_max_power)), (200, 60, 104));
        assert_eq!((offset_of!(Actor, time_affected), offset_of!(Actor, flags), offset_of!(Actor, cannot_sprint)), (144, 192, 196));
        assert_eq!((size_of::<Booster>(), size_of::<Armor>()), (12, 52));
        assert_eq!((size_of::<Effect>(), size_of::<Thresholds>(), offset_of!(Player, booster_list)), (24, 28, 272));
    }

    #[test]
    fn a_bullet_meets_armor() {
        let vest = Armor {
            power: 1.0,
            ap: 0.2,
            kind: kind::FIRE_WOUND,
            bone_armor: 0.4,
            hit_frac: 0.1,
            ap_scale: 1.0,
            has_params: 0,
            param1: 0.0,
            param2: 0.0,
            protection: 0.0,
            immunity: 0.05,
            wears: 1,
            condition: 1.0,
        };
        let mut stopped = vest;
        assert_eq!(through_armor(&mut stopped), 0.1);
        assert_eq!(stopped.condition, 0.95);
        let mut pierced = Armor { ap: 0.8, ..vest };
        assert_eq!(through_armor(&mut pierced), 0.5);
        let mut bare = Armor { bone_armor: 0.0, ..vest };
        assert_eq!((through_armor(&mut bare), bare.condition), (1.0, 1.0));
    }

    #[test]
    fn a_booster_ends() {
        let c = crate::condition::xr_rs_condition_new();
        let drug = Booster { time: 1.5, value: 0.25, kind: boost_type::HEALTH };
        unsafe {
            xr_rs_actorcond_new(c, 0.0);
            (*c).body.delta_time = 10.0;
            put_booster(&mut *c, Booster { kind: 200, ..drug });
            xr_rs_actorcond_take_booster(c, 1, &drug);
            xr_rs_actorcond_take_booster(c, 1, &Booster { value: 0.1, ..drug });
            assert_eq!((*c).change_v(true).health_restore, 0.25);
            let count = |c: *const Condition| (*(&raw const (*c).player)).as_ref().unwrap().booster_count;
            pass_boosters(&mut *c, 1, 10.0);
            assert_eq!(count(c), 2);
            pass_boosters(&mut *c, 1, 10.0);
            assert_eq!((count(c), (*c).change_v(false).health_restore), (1, 0.0)); // nobody knows the other
            crate::condition::xr_rs_condition_free(c);
        }
    }
}
