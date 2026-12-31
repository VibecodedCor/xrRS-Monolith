//! What a stalker fights with, and what scripts and configs say about him: the data of `CAI_Stalker`.
//!
//! - What his section of the config has: how he spreads his shots, how long he fires, how much a hit hurts him.
//! - What scripts set ([`Setting`]).
//! - With what he kills: the weapon and the ammo that he has or has seen.
//! - Whom he would hit now, once for each frame.
//! - Where he throws a grenade and whether anything is in its way.
//! - The cover that he holds, and whether it is still good.
//! - What he would sell.
//!
//! What to choose are the rules of `rules/npc_items.rs`, `rules/aim.rs`, `rules/choices.rs` and `rules/orders.rs`. They ask
//! for what he has chosen before too, which is answered here, and what they ask about the game is passed on to it.

use super::cover_search::Searches;
use crate::game_sound::item;
use crate::gear::throws;
use crate::game_settings::g_SingleGameDifficulty;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec2, Vec3, EPS_L};
use crate::mutants::settings::{if_there, needed};
use crate::navigation::ffi::{with, CLevel};
use crate::num;
use crate::rules::aim;
use crate::rules::choices::{self, Ask as Cover};
use crate::rules::npc_items::{self, Ask as Item};
use crate::rules::orders::{self, HeadTurn};
use crate::rules::sight::Ask as Aim;
use crate::rules::{Game, Question};
use crate::scripts::flags::Flags;
use crate::shooting::item_count;
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use core::cell::{Cell, RefCell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use std::ffi::CString;

/// Something of the game: a `CInventoryItem`, `CCoverPoint` or `CObject`. Null is none.
type Thing = *const c_void;

/// What goes with a question or an answer of a [`Host`]
#[repr(C)]
#[derive(Default)]
pub struct Told {
    pub place: Cell<Vec3>,
    pub way: Cell<Vec3>,
    pub distance: Cell<f32>,
    things: [Cell<usize>; 2],
}

impl Told {
    fn thing(&self, which: usize) -> Thing {
        self.things[which].get() as Thing
    }

    pub fn first(&self) -> Thing {
        self.thing(0)
    }

    pub fn give(&self, things: [Thing; 2]) {
        for (cell, thing) in self.things.iter().zip(things) {
            cell.set(thing as usize);
        }
    }
}

/// The game and the stalker, for one call. What is asked is the question of a rule or an [`Ask`].
pub struct Host<'a, A> {
    pub ask: &'a dyn Fn(A, u32, u32) -> u32,
    pub told: &'a Told,
}

impl<A> Host<'_, A> {
    fn ask(&self, what: A, a: u32, b: u32) -> u32 {
        (self.ask)(what, a, b)
    }

    fn thing(&self, which: usize) -> Thing {
        self.told.thing(which)
    }
}

/// What is asked for him itself. `XrRsStalkerFighterAsk`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Ask {
    /// Gives `place` and `way` of a shot, and as `distance` how far it matters.
    LineOfFire,
    /// (bits of the distance) Along `way` from `place`. Answers 1 for an enemy that is hit, plus 2 for somebody else, and
    /// gives how far it goes.
    Shoot,
    /// Gives the `place` from which he throws what he holds.
    ThrowFrom,
    /// (bits of the time) Does what he throws get there?
    IsThrowFree,
}

/// What scripts, his character and what happens to him set. `XrRsStalkerSetting`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Setting {
    /// Is he updated in every frame, and does he shoot exactly where he looks?
    SniperUpdateRate,
    SniperFireMode,
    /// Floats. Less than 0: as the console says
    AimMinSpeed,
    AimMinAngle,
    AimMaxAngle,
    AimPredictTime,
    /// Floats. Less than 0: 1
    BurstSizeScale,
    BurstPauseScale,
    TakesItems,
    HasDeathSound,
    /// He stays where he is.
    IsHeld,
    CanThrow,
    ThrowPause,
    LastThrow,
    /// Does he keep the best things for himself?
    CanSelectItems,
    CanSelectWeapon,
    IsInGroup,
    IsWounded,
    /// Since when he feels an anomaly, and until when he does not mind any.
    AnomalySince,
    AnomaliesIgnoredUntil,
    /// Does he keep away from anomalies, and do they harm him?
    MindsAnomalies,
    IsHurtByAnomalies,
    /// Did he fight when he left his squad?
    FoughtInSquad,
    /// The script lets him look at the player.
    MayLookAtPlayer,
    /// The trigger of his weapon does not come back, as `m_hammer_is_clutched`, and whether that may be so.
    HoldsTrigger,
    MayHoldTrigger,
    /// So says his server object.
    HasEndlessAmmo,
}
const SETTINGS: usize = Setting::HasEndlessAmmo as usize + 1;

/// For how many kinds of weapons there are bursts, and for how many distances: close, medium, far
const KINDS: usize = 5;
const RANGES: usize = 3;

/// What C++ sees. `XrRsStalkerFighterView`
#[repr(C)]
pub struct View {
    pub(super) settings: [Cell<u32>; SETTINGS],
    /// How much of a hit counts, and how far he misses, both by his rank
    pub(super) rank_immunity: Cell<f32>,
    pub(super) rank_spread: Cell<f32>,
    /// Walking, running, standing, and standing with the weapon raised, each upright and crouching
    pub(super) spread: [Cell<f32>; 8],
    /// Fewest and most shots, shortest and longest pause
    pub(super) bursts: [Cell<[u32; 4]>; KINDS * RANGES],
    /// From where on it is medium, and far
    pub(super) burst_distances: [Cell<[f32; 2]>; KINDS],
    /// With what he kills: what he has, and what he has seen
    pub(super) weapon: Cell<Thing>,
    pub(super) ammo: Cell<Thing>,
    pub(super) seen_weapon: Cell<Thing>,
    pub(super) seen_ammo: Cell<Thing>,
    /// `CCoverPoint`
    pub(super) cover: Cell<Thing>,
    /// Whom his grenade may touch
    pub(super) throw_ignores: Cell<Thing>,
    pub(super) throw_target: Cell<Vec3>,
    pub(super) throw_from: Cell<Vec3>,
    pub(super) throw_velocity: Cell<Vec3>,
    pub(super) is_throw_free: Cell<bool>,
    /// Is the throw still what it was computed for? Else `aim_throw` comes first.
    pub(super) is_throw_good: Cell<bool>,
    pub(super) is_cover_good: Cell<bool>,
    pub(super) can_kill_enemy: Cell<bool>,
    pub(super) can_kill_member: Cell<bool>,
    /// How far he can shoot
    pub(super) reach: Cell<f32>,
}

/// The data of `CAI_Stalker`
pub struct Fighter {
    view: View,
    /// The frame in which he looked whom he would hit
    looked: Cell<u32>,
    /// Where he stood and looked when the throw was computed
    thrown_from: Cell<(Vec3, Vec3)>,
    /// How bad it is
    cover_rating: Cell<f32>,
    /// The cover for which he has looked whether there is a better one near
    advanced: Cell<Thing>,
    head: Cell<HeadTurn>,
    /// How likely each part of the body shows a bad wound
    wound_weights: RefCell<Vec<f32>>,
    /// What he touched while he could not take it
    left: RefCell<Vec<Thing>>,
    pub(super) searches: Searches,
    /// `m_actor_relation_flags`: what the player has done to him. Scripts read and write it.
    pub(crate) deeds: UnsafeCell<Flags<u32>>,
}

const NOWHERE: Vec3 = Vec3::new(f32::MAX, f32::MAX, f32::MAX);

/// How long the head stays as it is at first
const HEAD_PAUSE: u32 = 1000;

/// A kind of weapon in the config, and for each distance the fewest and most shots and the shortest and longest pause
/// if it does not say.
const BURSTS: [(&str, [[u32; 4]; RANGES]); KINDS] = [
    ("pstl", [[3, 5, 500, 750], [2, 4, 750, 1000], [1, 1, 1000, 1250]]),
    ("shtg", [[1, 1, 500, 1000], [1, 1, 750, 1250], [1, 1, 1250, 1500]]),
    ("snp", [[1, 1, 3000, 4000], [1, 1, 3000, 4000], [1, 1, 3000, 4000]]),
    ("mchg", [[4, 10, 300, 500], [4, 6, 500, 750], [1, 6, 500, 1000]]),
    ("auto", [[4, 10, 300, 500], [4, 6, 500, 750], [1, 6, 500, 1000]]),
];
const RANGE_NAMES: [&str; RANGES] = ["close", "medium", "far"];
const LIMIT_NAMES: [&str; 4] = ["min_queue_size", "max_queue_size", "min_queue_interval", "max_queue_interval"];
const DISTANCES: [(&str, f32); 2] = [("med", 15.0), ("far", 30.0)];

fn key(text: String) -> CString {
    CString::new(text).unwrap_or_default()
}

/// Something that he may sell
struct Offer {
    /// Its place in what he has
    thing: u32,
    id: u32,
    is_kept: bool,
}

impl Fighter {
    /// The object is gone from the game.
    pub(super) fn forget(&self, object: Thing) {
        if self.view.throw_ignores.get() == object {
            self.view.throw_ignores.set(null());
        }
    }

    /// `forget_best_item`: the thing is gone from the game. What he chose goes with it, since it was chosen together.
    pub(super) fn forget_best(&self, thing: Thing) {
        let view = &self.view;
        let chosen = [&view.weapon, &view.ammo, &view.seen_weapon, &view.seen_ammo];
        if chosen.iter().any(|it| it.get() == thing) {
            chosen.iter().for_each(|it| it.set(null()));
        }
    }

    /// Turns the bone of his head to `eyes`, or back.
    pub(super) fn turn_head(&self, bone: &mut Matrix, body: &Matrix, eyes: Option<Vec3>, now: u32, dt: f32) {
        let mut head = self.head.get();
        match eyes {
            Some(eyes) => orders::turn_head_to(&mut head, bone, body, eyes, now, dt),
            None => orders::turn_head_back(&mut head, bone, dt),
        }
        self.head.set(head);
    }

    /// `best_cover_invalidate`: he looks for a cover again.
    pub(crate) fn doubt_cover(&self) {
        self.view.is_cover_good.set(false);
    }

    /// For a kind of weapon: from where on it is medium (0) and far (1)
    pub(super) fn burst_distance(&self, kind: u32, range: u32) -> f32 {
        self.view.burst_distances[kind as usize].get()[range as usize]
    }

    /// For a kind of weapon * 3 + range: fewest and most shots, shortest and longest pause
    pub(super) fn burst_limit(&self, kind_and_range: u32, limit: u32) -> u32 {
        self.view.bursts[kind_and_range as usize].get()[limit as usize]
    }

    /// `fire_queue_interval_k` or `fire_queue_size_k`
    pub(super) fn burst_scale(&self, of_pause: bool) -> f32 {
        let which = if of_pause { Setting::BurstPauseScale } else { Setting::BurstSizeScale };
        let scale = f32::from_bits(self.view.settings[which as usize].get());
        if scale < 0.0 { 1.0 } else { scale }
    }

    pub(super) fn wound_weight_count(&self) -> u32 {
        self.wound_weights.borrow().len() as u32
    }

    pub(super) fn wound_weight(&self, part: u32) -> f32 {
        self.wound_weights.borrow()[part as usize]
    }

    pub(super) fn anomaly_since(&self) -> u32 {
        self.view.settings[Setting::AnomalySince as usize].get()
    }

    pub(super) fn anomalies_ignored_until(&self) -> u32 {
        self.view.settings[Setting::AnomaliesIgnoredUntil as usize].get()
    }

    pub(super) fn last_throw(&self) -> u32 {
        self.view.settings[Setting::LastThrow as usize].get()
    }

    /// He throws nothing for so long after the last time.
    pub(super) fn throw_pause(&self) -> u32 {
        self.view.settings[Setting::ThrowPause as usize].get()
    }

    pub(super) fn detect_anomalies_since(&self, time: u32) {
        self.set(Setting::AnomalySince, time);
    }

    pub(super) fn ignore_anomalies_until(&self, time: u32) {
        self.set(Setting::AnomaliesIgnoredUntil, time);
    }

    pub(super) fn new(now: u32) -> Fighter {
        let nothing = || Cell::new(null());
        let fighter = Fighter {
            view: View {
                settings: [const { Cell::new(0) }; SETTINGS],
                rank_immunity: Cell::new(1.0),
                rank_spread: Cell::new(1.0),
                spread: [const { Cell::new(0.0) }; 8],
                bursts: [const { Cell::new([0; 4]) }; KINDS * RANGES],
                burst_distances: [const { Cell::new([0.0; 2]) }; KINDS],
                weapon: nothing(),
                ammo: nothing(),
                seen_weapon: nothing(),
                seen_ammo: nothing(),
                cover: nothing(),
                throw_ignores: nothing(),
                throw_target: Cell::new(NOWHERE),
                throw_from: Cell::new(NOWHERE),
                throw_velocity: Cell::new(NOWHERE),
                is_throw_free: Cell::new(false),
                is_throw_good: Cell::new(false),
                is_cover_good: Cell::new(false),
                can_kill_enemy: Cell::new(false),
                can_kill_member: Cell::new(false),
                reach: Cell::new(0.0),
            },
            looked: Cell::new(0),
            thrown_from: Cell::new((NOWHERE, NOWHERE)),
            cover_rating: Cell::new(f32::MAX),
            advanced: nothing(),
            head: Cell::new(HeadTurn { angles: Vec3::ZERO, seen: now.wrapping_add(HEAD_PAUSE), lost: now.wrapping_add(HEAD_PAUSE) }),
            wound_weights: RefCell::default(),
            left: RefCell::default(),
            searches: Searches::new(),
            deeds: UnsafeCell::new(Flags(0)),
        };
        for unset in [
            Setting::AimMinSpeed, Setting::AimMinAngle, Setting::AimMaxAngle, Setting::AimPredictTime,
            Setting::BurstSizeScale, Setting::BurstPauseScale,
        ] {
            fighter.set(unset, (-1.0f32).to_bits());
        }
        for yes in [Setting::TakesItems, Setting::HasDeathSound, Setting::IsInGroup, Setting::MayLookAtPlayer] {
            fighter.set(yes, 1);
        }
        fighter
    }

    pub(crate) fn get(&self, which: Setting) -> u32 {
        self.view.settings[which as usize].get()
    }

    pub(crate) fn set(&self, which: Setting, value: u32) {
        self.view.settings[which as usize].set(value);
    }

    /// `CAI_Stalker::reinit`. `weights`: of his character, for bad wounds
    pub(super) fn begin(&self, weights: &[u8]) {
        self.searches.begin_again();
        let view = &self.view;
        for thing in [&view.weapon, &view.ammo, &view.seen_weapon, &view.seen_ammo, &view.cover, &view.throw_ignores] {
            thing.set(null());
        }
        view.can_kill_enemy.set(false);
        view.can_kill_member.set(false);
        view.reach.set(0.0);
        self.looked.set(0);

        self.view.is_cover_good.set(false);
        self.cover_rating.set(f32::MAX);

        self.view.is_throw_good.set(false);
        self.thrown_from.set((NOWHERE, NOWHERE));
        view.throw_target.set(NOWHERE);
        view.throw_from.set(NOWHERE);
        view.throw_velocity.set(NOWHERE);
        view.is_throw_free.set(false);
        self.set(Setting::LastThrow, 0);
        self.set(Setting::CanThrow, 1);
        self.set(Setting::ThrowPause, 20000);

        *self.wound_weights.borrow_mut() = (0..item_count(weights)).map(|i| num::atof(item(weights, i, 16)) as f32).collect();
    }

    /// `CAI_Stalker::reload`. `bursts`: the section that says how long he fires
    pub(super) fn read(&self, from: &Section, bursts: &Section) {
        let view = &self.view;
        let names = [
            c"disp_walk_stand", c"disp_walk_crouch", c"disp_run_stand", c"disp_run_crouch", c"disp_stand_stand",
            c"disp_stand_crouch", c"disp_stand_stand_zoom", c"disp_stand_crouch_zoom",
        ];
        for (spread, name) in view.spread.iter().zip(names) {
            spread.set(needed(from, name));
        }
        self.set(Setting::CanSelectWeapon, 1);
        for (kind, (weapon, usual)) in BURSTS.iter().enumerate() {
            for (range, usual) in usual.iter().enumerate() {
                let limit = |i: usize| {
                    if_there(bursts, &key(format!("{weapon}_{}_{}", LIMIT_NAMES[i], RANGE_NAMES[range]))).unwrap_or(usual[i])
                };
                view.bursts[kind * RANGES + range].set([0, 1, 2, 3].map(limit));
            }
            let distance = |(name, usual)| if_there(bursts, &key(format!("{weapon}_queue_fire_dist_{name}"))).unwrap_or(usual);
            view.burst_distances[kind].set(DISTANCES.map(distance));
        }
    }

    /// What his rank does, from 0 to 100
    pub(super) fn read_rank(&self, from: &Section, rank: i32) {
        let part = rank.clamp(0, 100) as f32 / 100.0;
        let [novice, experienced]: [f32; 2] = [c"immunities_novice_k", c"immunities_experienced_k"].map(|key| needed(from, key));
        self.view.rank_immunity.set(novice + (experienced - novice) * part);
        let [novice, experienced]: [f32; 2] = [c"dispersion_novice_k", c"dispersion_experienced_k"].map(|key| needed(from, key));
        self.view.rank_spread.set(experienced + (novice - experienced) * (1.0 - part));
    }

    // ---- with what he kills ----

    /// `update_best_item_info_impl`
    pub(super) fn choose_weapon(&self, host: &Host<Item>) {
        let view = &self.view;
        for thing in [&view.weapon, &view.ammo, &view.seen_weapon, &view.seen_ammo] {
            thing.set(null());
        }
        let game = |what: Item, a, b| {
            if what == Item::ChooseItsAmmo {
                view.ammo.set(view.weapon.get());
                return 0;
            }
            // For a choice, the game gives the thing, and what he has for it or has seen for it.
            let answer = host.ask(what, a, b);
            let [thing, other] = [host.thing(0), host.thing(1)];
            match what {
                Item::Choose => view.weapon.set(thing),
                Item::ChooseThatFor => {
                    view.weapon.set(other);
                    view.seen_weapon.set(null());
                    view.seen_ammo.set(thing);
                }
                Item::ChooseSeen => {
                    view.seen_weapon.set(thing);
                    view.seen_ammo.set(null());
                    view.ammo.set(other);
                }
                Item::ChooseSeenBoth => {
                    view.seen_weapon.set(thing);
                    view.seen_ammo.set(other);
                }
                _ => {}
            }
            answer
        };
        npc_items::arm(Game(&game));
    }

    // ---- whom he would hit ----

    /// `can_kill_entity`
    fn shoot(&self, from: Vec3, way: Vec3, distance: f32, host: &Host<Ask>) -> u32 {
        host.told.place.set(from);
        host.told.way.set(way);
        let hit = host.ask(Ask::Shoot, distance.to_bits(), 0);
        let view = &self.view;
        view.can_kill_enemy.set(view.can_kill_enemy.get() || hit & 1 != 0);
        view.can_kill_member.set(view.can_kill_member.get() || hit & 2 != 0);
        let far = host.told.distance.get();
        if view.reach.get() < far {
            view.reach.set(far);
        }
        view.can_kill_enemy.get() as u32 | (view.can_kill_member.get() as u32) << 1
    }

    /// `update_can_kill_info`, with something in his hands
    pub(super) fn look_whom_he_hits(&self, frame: u32, host: &Host<Ask>) {
        if self.looked.get() == frame {
            return;
        }
        self.looked.set(frame);
        let view = &self.view;
        view.can_kill_member.set(false);
        view.can_kill_enemy.set(false);
        host.ask(Ask::LineOfFire, 0, 0);
        let (from, way, distance) = (host.told.place.get(), host.told.way.get(), host.told.distance.get());
        view.reach.set(0.0);
        let game = |what: Aim, a, b| match what {
            Aim::SetCanKillEnemy => {
                view.can_kill_enemy.set(a != 0);
                0
            }
            Aim::Shoot => self.shoot(from, Vec3::from_hp(f32::from_bits(a), f32::from_bits(b)), distance, host),
            _ => self.shoot(from, way, distance, host),
        };
        aim::look_who_is_there(way, Game(&game));
    }

    // ---- grenades ----

    /// `throw_target_impl`
    pub(super) fn throw_at(&self, target: Vec3, ignores: Thing) {
        let view = &self.view;
        self.view.is_throw_good.set(throws::still_holds(self.view.is_throw_good.get(), target, view.throw_target.get()));
        view.throw_target.set(target);
        view.throw_ignores.set(ignores);
    }

    /// `update_throw_params`
    pub(super) fn aim_throw(&self, form: &Matrix, gravity: f32, random: &Shared, host: &Host<Ask>) {
        let (place, way) = (form.c, form.k);
        let before = self.thrown_from.get();
        if self.view.is_throw_good.get() && before.0.similar(place, EPS_L) && before.1.similar(way, EPS_L) {
            return;
        }
        self.view.is_throw_good.set(true);
        self.thrown_from.set((place, way));

        let view = &self.view;
        host.ask(Ask::ThrowFrom, 0, 0);
        view.throw_from.set(host.told.place.get());
        let mut plan = throws::Plan {
            from: host.told.place.get(),
            to: view.throw_target.get(),
            gravity,
            difficulty: g_SingleGameDifficulty.get(),
            too_far: 0,
            velocity: Vec3::ZERO,
            time: 0.0,
        };
        plan.decide();
        view.throw_velocity.set(plan.velocity);
        view.is_throw_free.set(false);
        if plan.too_far != 0 {
            return;
        }
        view.is_throw_free.set(host.ask(Ask::IsThrowFree, plan.time.to_bits(), 0) != 0);
        view.throw_velocity.set(view.throw_velocity.get().mul(random.rand_f_range(0.75, 1.25)));
    }

    // ---- the cover that he holds ----

    /// `best_cover`
    pub(super) fn hold_cover(&self, least_distance: f32, host: &Host<Cover>) {
        let cover = &self.view.cover;
        let found = Cell::new(null());
        let game = |what: Cover, a, b| {
            match what {
                Cover::IsGood => return self.view.is_cover_good.get().into(),
                Cover::SetGood => self.view.is_cover_good.set(a != 0),
                Cover::HasCover => return (!cover.get().is_null()).into(),
                Cover::HeldRating => return self.cover_rating.get().to_bits(),
                Cover::HoldRating => self.cover_rating.set(f32::from_bits(a)),
                Cover::HasAdvanced => return (self.advanced.get() == cover.get()).into(),
                Cover::SetAdvanced => self.advanced.set(cover.get()),
                Cover::Advance => {
                    host.ask(what, a, b);
                    cover.set(host.thing(0));
                }
                Cover::Search => {
                    host.ask(what, a, b);
                    found.set(host.thing(0));
                    return (found.get() != cover.get()).into();
                }
                Cover::Change => {
                    host.told.give([found.get(), null()]);
                    host.ask(what, a, b);
                    cover.set(found.get());
                    self.advanced.set(null());
                }
                _ => return host.ask(what, a, b),
            }
            0
        };
        choices::hold_cover(least_distance, Game(&game));
    }

    // ---- what he would sell ----

    /// `can_sell`, `update_sell_info`: would he sell the thing with this id, or is it one that he keeps for himself?
    pub(super) fn sells(&self, id: u32, host: &Host<Item>) -> bool {
        let offers = RefCell::new(Vec::new());
        let money = Cell::new(host.ask(Item::Money, 0, 0));
        let cost = |thing| host.ask(Item::Cost, thing, 0);
        let thing = |offer: u32| offers.borrow().get(offer as usize).map_or(u32::MAX, |offer: &Offer| offer.thing);
        let game = |what: Item, a, b| {
            match what {
                Item::Offer | Item::Keep => {
                    let id = host.ask(Item::Id, a, 0);
                    offers.borrow_mut().push(Offer { thing: a, id, is_kept: what == Item::Keep });
                    if what == Item::Offer {
                        money.set(money.get().wrapping_add(cost(a)));
                    }
                }
                Item::CanSelect => return self.view.settings[Setting::CanSelectItems as usize].get(),
                Item::SortOffers => offers.borrow_mut().sort_by_key(|offer| offer.id),
                Item::OfferCount => return offers.borrow().len() as u32,
                Item::Money => return money.get(),
                Item::OfferCost => return cost(thing(a)),
                Item::Buy => {
                    money.set(money.get().wrapping_sub(cost(thing(a))));
                    offers.borrow_mut()[a as usize].is_kept = true;
                }
                Item::IsAmmoFor => return host.ask(what, thing(a), thing(b)),
                Item::OfferType | Item::OfferWorth | Item::IsOfferInSlot | Item::IsDetector | Item::UsesAmmo => {
                    return host.ask(what, thing(a), b)
                }
                _ => return host.ask(what, a, b),
            }
            0
        };
        npc_items::sort_out(Game(&game));
        let offers = offers.into_inner();
        offers.iter().find(|offer| offer.id == id).is_some_and(|offer| !offer.is_kept)
    }
}

impl Fighter {
    pub(super) fn view(&self) -> &View {
        &self.view
    }

    /// What a script has him kill with
    pub(super) fn give_weapon(&self, weapon: Thing) {
        self.view.weapon.set(weapon);
        self.view.ammo.set(weapon);
    }

    /// He misses. `cell`: where the target is in the level
    ///
    /// # Safety
    /// `level` is the one that is played.
    pub(super) unsafe fn miss(&self, level: *const CLevel, cell: u32, random: &Shared) {
        let target = self.view.throw_target.get();
        let flat = |place: Vec3| Vec2 { x: place.x, y: place.z };
        let can_reach = |place| with(level, |level| level.straight_to_position(cell, flat(target), flat(place)).is_some());
        self.view.throw_target.set(aim::miss(target, random, can_reach));
    }

    /// He cannot take it now.
    pub(super) fn leave(&self, thing: Thing) {
        self.left.borrow_mut().push(thing);
    }

    /// He takes what he had left. False: that is none
    pub(super) fn take_left(&self, thing: Thing) -> bool {
        let mut left = self.left.borrow_mut();
        let at = left.iter().position(|&other| other == thing);
        at.map(|at| left.remove(at)).is_some()
    }
}

/// The interface of the rigs, which ask as the C++ did
#[cfg(not(windows))]
#[path = "rig_fighter.rs"]
mod rig;

/// Declared for C++ in `src/xrGame/xr_rs_stalker_fighter.h`.
///
/// # Safety
/// The fighter must come from `xr_rs_stalker_fighter_new` and not be freed yet, and the host must be that of the stalker
/// whose it is.
#[allow(clippy::missing_safety_doc)]
pub mod ffi {
    use super::*;

    #[no_mangle]
    pub extern "C" fn xr_rs_stalker_fighter_new(now: u32) -> *mut Fighter {
        Box::into_raw(Box::new(Fighter::new(now)))
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_free(fighter: *mut Fighter) {
        drop(Box::from_raw(fighter));
    }
    /// Valid as long as the fighter.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_view(fighter: &Fighter) -> *const View {
        &fighter.view
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_set(fighter: &Fighter, which: Setting, value: u32) {
        fighter.set(which, value);
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_begin(fighter: &Fighter, wound_weights: *const c_char) {
        fighter.begin(if wound_weights.is_null() { b"" } else { CStr::from_ptr(wound_weights).to_bytes() });
    }
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_read_rank(fighter: &Fighter, config: &Config, rank: i32) {
        until_thrown(|| fighter.read_rank(&Section::new(config, c"ranks_properties"), rank));
    }

    /// Only the rigs ask.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_stalker_fighter_wound_weights(fighter: &Fighter, count: &mut u32) -> *const f32 {
        let weights = fighter.wound_weights.borrow();
        *count = weights.len() as u32;
        weights.as_ptr()
    }






}
