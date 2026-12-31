//! How a stalker fights: `ai_stalker_fire.cpp` and `ai_stalker_cover.cpp`.
//!
//! What to choose and how much something counts are rules ([`aim`], [`npc_items`](crate::rules::npc_items), [`choices`],
//! [`throws`]), and what he remembers of it is his [`Fighter`](super::fighter::Fighter). Here is what brings both
//! together with the game and with scripts.

use super::animations::Led;
use super::fighter::{Ask as Fight, Host, Setting, Told};
use super::hits::{self, Ask as HitAsk, Blow as Felt};
use super::parts::{Item, Parts};
use super::world::*;
use super::cover_search::Told as Sought;
use crate::rules::living::NO_WOUND;
use super::smart_covers::{Cover, CoverPoint, SMART};
use crate::area::{self, target, RayDefs};
use crate::cdb::OPT_CULL;
use crate::configs::SharedStr;
use crate::gear::throws::{Arc, Flight};
use crate::hit::{kind, Blow};
use crate::items::bag::List;
use crate::math::scalar::is_valid;
use crate::math::Vec3;
use super::squads::ffi as squads;
use crate::crews::ratings::judge;
use crate::object::{Kind, Object};
use crate::physics::hands as physics;
use crate::npc_memory::mind::World;
use crate::rules::voices::Occasion;
use crate::rules::aim::{self, FireSense, Line, Shooter};
use crate::rules::choices::{self, Ask as CoverAsk, Limit, Span};
use crate::rules::dangers::is_within;
use crate::rules::npc_items::Ask as ItemAsk;
use crate::rules::plans::{Act, Property};
use crate::rules::sight::Ask as Aim;
use crate::rules::Game;
use crate::scripts::bind::offer::{Constant, New, Pointer, Text};
use crate::scripts::calls::Function;
use crate::scripts::engine::engine;
use crate::scripts::errors::Kind as Sort;
use crate::scripts::records::{GameObject, Hit};
use crate::weapon::{stalker_spread, StalkerSpread};
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};

/// `MIN_SUITABLE_ENEMY_DISTANCE`, and the farthest for which a cover counts
const NEAREST: f32 = 3.0;
const FARTHEST: f32 = 170.0;
/// A better cover is looked for within this distance.
const ADVANCE: f32 = 10.0;

/// `XrRsRating::WeaponEffectiveness`
const WEAPON_EFFECT: u32 = 128;
/// `EStalkerSounds`
const SOUND_BADLY_WOUNDED: usize = 24;
const SOUND_KILLED: usize = 25;
/// `INV_SLOT_3`
const MAIN_SLOT: u32 = 3;

fn shown(name: Option<&CStr>) -> String {
    name.unwrap_or_default().to_string_lossy().into_owned()
}

/// What is asked of him and is only yes or no. `XrRsStalkerIs`
#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Is {
    HasWeapon,
    HasAmmo,
    SeesWeapon,
    SeesAmmo,
    ReadyToKill,
    ReadyToDetour,
    AbleToFire,
    UsingSights,
    FireWorthIt,
    HittingEnemy,
    HittingMember,
    FeelingAnomaly,
    BadlyWounded,
    ShowingWound,
    ThrowFree,
    /// `weapon_strapped`, `weapon_unstrapped`: neither while he is about it
    HoldingStrapped,
    HoldingUnstrapped,
    /// Has he noted that the weapon is on his back?
    NotingStrapped,
    /// Does he do something with what he has?
    Handling,
}

impl Parts {
    /// Tells it to the log of scripts.
    pub(super) unsafe fn complain(&self, text: &str) {
        let text = format!("CAI_Stalker [{}]: {text}", shown(self.object.name().c_str()));
        engine().script_log(Sort::Error, text.as_bytes());
    }

    pub(super) unsafe fn log(&self, text: String) {
        say(&text);
    }

    // ---- what he holds ----

    pub(super) unsafe fn active(&self) -> Item {
        self.bag.in_use().item()
    }

    pub(super) unsafe fn things(&self) -> &List {
        &self.bag.all
    }

    fn has_arrived(&self) -> bool {
        self.journey.is_completed()
    }

    /// `GetWeaponAccuracy`
    pub(crate) unsafe fn accuracy(&self) -> f32 {
        let arm = self.look_at(self.active());
        let now = self.moves.now();
        let view = self.fighter.view();
        let [walk, walk_low, run, run_low, stand, low, stand_zoom, low_zoom] = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| view.spread[i].get());
        let usual = stalker_spread(&StalkerSpread {
            rank: view.rank_spread.get(),
            walk_stand: walk,
            walk_crouch: walk_low,
            run_stand: run,
            run_crouch: run_low,
            stand,
            stand_zoom,
            crouch: low,
            crouch_zoom: low_zoom,
            factor: crate::engine_settings::g_dispersion_factor.get(),
            base: crate::engine_settings::g_dispersion_base.get(),
            arrived: self.has_arrived().into(),
            movement: now.movement.get(),
            body: now.body.get(),
            scope: (self.uses_sights() && arm.is_weapon && arm.has_scope).into(),
        });
        match Function::find_for::<f32>(b"_g.CAI_Stalker__GetWeaponAccuracy") {
            Some(script) => {
                let weapon = self.face_of(arm.object.filter(|_| arm.is_weapon));
                script.ask((self.face(), weapon, usual, f64::from(now.body.get()), f64::from(now.movement.get())))
            }
            None => usual,
        }
    }

    /// `zoom_state`
    pub(super) unsafe fn uses_sights(&self) -> bool {
        !self.active().is_null() && aim::uses_sights(self.moves.stance(), self.has_arrived(), self.hands.doing())
    }

    /// `g_fireParams`: from where a shot goes, and where to
    pub(crate) unsafe fn aims(&self) -> (Vec3, Vec3) {
        let (mut from, mut way) = (Vec3::ZERO, Vec3::ZERO);
        self.line_of_fire(&mut from, &mut way);
        (from, way)
    }
    pub(crate) unsafe fn line_of_fire(&self, from: &mut Vec3, way: &mut Vec3) {
        let item = self.active();
        let arm = self.look_at(item);
        let shooter = Shooter {
            has_thing: !item.is_null(),
            has_weapon: arm.is_weapon,
            has_missile: arm.is_missile,
            is_alive: self.does_live(),
            is_animated: self.animations.script_count() != 0 || self.animations.led.get() != Led::Not,
            is_sniper: self.fighter.get(Setting::SniperFireMode) != 0,
        };
        let (line, is_exact) = aim::line_of_fire(self.moves.stance(), &shooter);
        let head = self.head.read_unaligned();
        match line {
            Line::Nothing => (*from, *way) = (self.object.position(), Vec3::new(0.0, 0.0, 1.0)),
            Line::Throw => {
                self.aim_throw();
                let view = self.fighter.view();
                (*from, *way) = (view.throw_from.get(), view.throw_velocity.get().normalize());
            }
            Line::Eyes => {
                let eyes = self.eyes();
                (*from, *way) = (eyes.c, eyes.k);
            }
            Line::Weapon => {
                let (muzzle, ahead) = gun(item).expect("it is a weapon").line();
                *from = muzzle;
                if !is_exact {
                    *way = ahead;
                }
            }
            Line::Walking => {
                *way = Vec3::from_hp(-head.current.yaw, -head.current.pitch);
                *from = self.object.bounds_now().p.mad(*way, 0.5);
                from.y += 0.5;
            }
        }
        if is_exact {
            *way = Vec3::from_hp(-head.target.yaw, -head.target.pitch);
        }
    }

    /// `g_WeaponBones`: left, and two of the right hand
    pub(crate) unsafe fn weapon_bones(&self) -> [i32; 3] {
        let [right, right_finger, left_finger] = self.hand_bones();
        let left = if self.animations.does_script_use_hands() { right_finger } else { left_finger };
        [left, right, right_finger]
    }

    // ---- with what he kills ----

    /// `best_weapon`
    pub(super) unsafe fn best_weapon(&self) -> Item {
        if !self.does_live() {
            return null_mut();
        }
        self.choose_weapon();
        self.fighter.view().weapon.get().cast_mut()
    }

    /// `update_best_item_info`
    unsafe fn choose_weapon(&self) {
        if self.owner().trades || self.fighter.get(Setting::CanSelectWeapon) == 0 {
            return;
        }
        if let Some(script) = Function::find_for::<Pointer<GameObject>>(b"_g.update_best_weapon") {
            let now = self.look_at(self.fighter.view().weapon.get().cast_mut()).object;
            let chosen: Pointer<GameObject> = script.ask((self.face(), self.face_of(now)));
            if let Some(item) = self.object_of(chosen).and_then(|object| object.part(Kind::InventoryItem)) {
                self.fighter.give_weapon(item.as_ptr());
                return;
            }
        }

        judge().begin(false);
        let enemy = self.with_himself(|him| him.enemy());
        (judge().here().him, judge().here().enemy) = (Some(self.object), Object::new(enemy as *mut c_void).or(Some(self.object)));
        let things = self.things();
        let carried = |i: u32| things.get(i as usize).map_or(null_mut(), |thing| thing.item());
        let mind = self.mind();
        let seen_things: Vec<Option<Object>> = mind.items().iter().map(|&it| Object::new(it as *mut c_void)).collect();
        let seen = |i: u32| {
            seen_things.get(i as usize).copied().flatten().and_then(|object| object.part(Kind::InventoryItem)).map_or(null_mut(), |item| item.as_ptr())
        };
        let effect = |item: Item| {
            judge().here().item = self.look_at(item).object;
            judge().rate(WEAPON_EFFECT).to_bits()
        };
        // The other half of the pair that was asked for last: the weapon for some ammo or the other way round
        let half: Cell<Item> = Cell::new(null_mut());
        let find_half = |found: Item| {
            half.set(found);
            (!half.get().is_null()).into()
        };
        let _object = |item: Item| self.look_at(item).object;
        let told = Told::default();
        let ask = |what, a: u32, _| {
            match what {
                ItemAsk::Count => return things.len() as u32,
                ItemAsk::CanKill => return gun(carried(a)).is_some_and(|gun| gun.can_kill()).into(),
                ItemAsk::HasEnemy => return self.with_himself(|him| him.enemy() != 0).into(),
                ItemAsk::Effect => return effect(carried(a)),
                ItemAsk::Cost => return price(carried(a)),
                ItemAsk::Choose => told.give([carried(a), null()]),

                ItemAsk::SeenCount => return seen_things.len() as u32,
                ItemAsk::IsSeenUseful => {
                    return (!seen(a).is_null() && seen_things[a as usize].is_some_and(|it| mind.may_want(it))).into()
                }
                ItemAsk::CanSeenKill => return find_half(self.half_he_has(seen(a))),
                ItemAsk::MakesKill => return find_half(self.half_that_needs(seen(a))),
                ItemAsk::CanKillWithSeen => return find_half(self.half_he_sees(seen(a))),
                ItemAsk::EffectOfThat => return effect(half.get()),
                ItemAsk::SeenEffect => return effect(seen(a)),
                ItemAsk::ChooseThatFor | ItemAsk::ChooseSeen | ItemAsk::ChooseSeenBoth => told.give([seen(a), half.get()]),
                _ => {}
            }
            0
        };
        self.fighter.choose_weapon(&Host { ask: &ask, told: &told });
    }

    /// `ready_to_kill`: he holds it, and it can shoot.
    pub(super) unsafe fn is_ready_to_kill(&self) -> bool {
        let (weapon, active) = (self.fighter.view().weapon.get(), self.active());
        !weapon.is_null() && weapon == active && gun(active).is_some_and(|gun| gun.is_ready(true))
    }

    pub(super) unsafe fn is_ready_to_detour(&self) -> bool {
        let arm = || self.look_at(self.fighter.view().weapon.get().cast_mut());
        let is_loaded = |arm: Arm| arm.is_weapon && arm.ammo as f32 > arm.magazine as f32 * crate::game_settings::g_ai_reload_threshold.get();
        self.is_ready_to_kill() && is_loaded(arm())
    }

    pub(super) unsafe fn can_fire_right_now(&self) -> bool {
        self.is_ready_to_kill() && self.look_at(self.best_weapon()).ammo > 0
    }

    // ---- whom he would hit ----

    /// `can_kill_entity`: 1 for an enemy, plus 2 for somebody else, and how far the shot goes
    unsafe fn shoot(&self, from: Vec3, way: Vec3, distance: f32) -> (u32, f32) {
        let threshold = self.mind().vision_now(World::of(self.mind())).get().transparency_threshold;
        let mut shot = aim::Shot { power: 1.0, distance, hits_enemy: 0, hits_member: 0, goes_on: 0 };
        let ray = RayDefs { start: from, dir: way, range: distance, flags: OPT_CULL, target: target::OBJECT | target::STATIC };
        area::query(&ray, self.object.address(), &mut |_, _| true, &mut |hit| {
            let through = sees_through(hit.object, hit.element);
            let somebody = Object::new(hit.object).filter(|object| object.is(Kind::EntityAlive));
            let is_enemy = |_: Aim, _, _| self.is_enemy(somebody).into();
            aim::meet(&mut shot, threshold, through, hit.range, somebody.is_some(), Game(&is_enemy));
            shot.goes_on != 0
        });
        (shot.hits_enemy | shot.hits_member << 1, shot.distance)
    }

    /// `update_can_kill_info`
    unsafe fn look_whom_he_hits(&self) {
        if self.active().is_null() {
            return;
        }
        let told = Told::default();
        let ask = |what, a, _| match what {
            Fight::LineOfFire => {
                let (mut from, mut way) = (Vec3::ZERO, Vec3::ZERO);
                self.line_of_fire(&mut from, &mut way);
                told.place.set(from);
                told.way.set(way);
                told.distance.set(self.with_himself(|him| him.range()));
                0
            }
            Fight::Shoot => {
                let (hit, far) = self.shoot(told.place.get(), told.way.get(), f32::from_bits(a));
                told.distance.set(far);
                hit
            }
            _ => 0,
        };
        self.fighter.look_whom_he_hits(frame(), &Host { ask: &ask, told: &told });
    }

    /// `pick_distance`
    unsafe fn reach(&self) -> f32 {
        if self.active().is_null() {
            return self.with_himself(|him| him.range());
        }
        self.look_whom_he_hits();
        self.fighter.view().reach.get()
    }

    /// `fire_make_sense`
    pub(super) unsafe fn does_fire_make_sense(&self) -> bool {
        if self.with_himself(|him| him.enemy() == 0) {
            return false;
        }
        let reach = self.reach();
        match self.with_himself(|him| him.does_fire_make_sense(reach)) {
            FireSense::No => false,
            FireSense::Yes => true,
            FireSense::IfAutomatic => {
                let weapon = self.best_weapon();
                !weapon.is_null() && aim::is_automatic(self.look_at(weapon).kind)
            }
        }
    }

    pub(super) unsafe fn would_hit_member(&self) -> bool {
        if self.animations.script_count() != 0 {
            return false;
        }
        self.look_whom_he_hits();
        self.fighter.view().can_kill_member.get()
    }

    pub(super) unsafe fn would_hit_enemy(&self) -> bool {
        self.look_whom_he_hits();
        self.fighter.view().can_kill_enemy.get()
    }

    pub(super) unsafe fn tell_shot(&self, weapon: Option<Object>) {
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnWeaponShotStart") {
            told.call((self.face(), self.face_of(weapon)));
        }
    }

    pub(crate) unsafe fn tell_shots_end(&self) {
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnWeaponShotStop") {
            told.call((self.face(),));
        }
    }

    // ---- he is hit ----

    /// `Hit`
    pub(super) unsafe fn be_hit(&self, given: &Blow) {
        let hit = Cell::new(Blow { add_wound: true, ..*given });
        let mut felt = Felt {
            power: given.power,
            rank: self.fighter.view().rank_immunity.get(),
            hitter: given.who.map_or(0, |who| who.address() as usize),
            time_delta: frame_time(),
            is_stopped: 0,
            armor: aim::Armor { piercing: 0.0, armor: 0.0, piercing_scale: 0.0, least: 0.0 },
        };
        if let Some(bones) = self.armor.read_unaligned().as_ref().filter(|_| given.kind == kind::FIRE_WOUND) {
            felt.is_stopped = 1;
            felt.armor = bones.for_npc(given.bone as i16, given.armor_piercing);
        }
        let game = |what, a: u32, _| {
            let number = f32::from_bits(a);
            match what {
                HitAsk::IsTold => return tells_hits().into(),
                HitAsk::TellPower => self.log(format!(
                    "CAI_Stalker::Hit hit_type={} | hit_power({:.6})*m_fight.rank_immunity({:.6}) = {number:.6}",
                    given.kind, felt.power, felt.rank
                )),
                HitAsk::TellThrough if !crate::math::scalar::is_zero(felt.armor.armor, crate::math::EPS) => self.log(format!(
                    "CAI_Stalker::Hit AP({:.6}) > BoneArmor({:.6}) [HitFracNpc={:.6}] modified hit_power={number:.6}",
                    felt.armor.piercing, felt.armor.armor, felt.armor.least
                )),
                HitAsk::SetPower => hit.set(Blow { power: number, ..hit.get() }),

                HitAsk::IsAlive => return self.does_live().into(),
                HitAsk::IsWounded => return self.fighter.get(Setting::IsWounded),
                HitAsk::IsCriticallyWounded => return self.is_badly_wounded().into(),
                HitAsk::IsInvulnerable => return self.is_invulnerable().into(),
                HitAsk::IsByEnemy => return given.who.is_some_and(|who| self.is_living_enemy(who)).into(),

                HitAsk::IsCoverAffected => return self.brain.affects_cover.get().into(),
                HitAsk::AvoidCover => {
                    use crate::game_settings::{g_ai_cover_danger_radius, g_ai_cover_danger_time};
                    self.avoid_cover(g_ai_cover_danger_time.get(), g_ai_cover_danger_radius.get(), false);
                }

                HitAsk::Shout => {
                    self.talk(Occasion::Hit, Object::new(felt.hitter as *mut c_void), null(), [0; 4]);
                }
                HitAsk::ChooseWeapon => {
                    self.best_weapon();
                }
                HitAsk::WoundCritically => {
                    let hit = hit.get();
                    return self.takes_wound(hit.bone, hit.power).into();
                }
                HitAsk::TellOfWound => self.tell_of_wound(&hit.get()),
                HitAsk::DoesItCount => return self.does_hit_count(&hit.get()).into(),
                HitAsk::DoScriptsAllow => {
                    let (allowed, changed) = self.ask_scripts(hit.get());
                    hit.set(changed);
                    return allowed.into();
                }
                HitAsk::Remember => {
                    let hit = hit.get();
                    let who = hit.who.map_or(0, |who| who.address() as usize);
                    self.mind().be_hit(number * hit.power, hit.dir, who, hit.bone as i16, World::of(self.mind()));
                }
                HitAsk::BeHit => self.feel_hit(hit.as_ptr()),
                _ => {}
            }
            0
        };
        // He is asked for himself anew each time, so that nothing of him is held while scripts run.
        hits::feel(&felt, Game(&|what: HitAsk, a, b| {
            let own = if hits::knows(what) { self.with_himself(|him| him.answer_hit(&felt, what)) } else { None };
            own.unwrap_or_else(|| game(what, a, b))
        }));
    }

    unsafe fn tell_of_wound(&self, hit: &Blow) {
        if let Some(who) = self.stalker(hit.who).filter(|who| who.does_live()) {
            who.shout_if_fighting(SOUND_BADLY_WOUNDED);
        }
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnCriticallyWounded") {
            let mut shown = Hit::of(hit, self.face_of(hit.who).0);
            told.call((self.face(), Pointer(&raw mut shown), f64::from(hit.bone)));
        }
    }

    /// Scripts may change a hit, and say that it does not count.
    unsafe fn ask_scripts(&self, hit: Blow) -> (bool, Blow) {
        let Some(script) = Function::find_for::<bool>(b"_G.CAI_Stalker__BeforeHitCallback") else {
            return (true, hit);
        };
        let mut shown = Hit::of(&hit, self.face_of(hit.who).0);
        if !script.ask::<bool>((self.face(), Pointer(&raw mut shown), f64::from(hit.bone))) {
            return (false, hit);
        }
        (true, shown.put_into(hit, |face| self.object_of(face)))
    }

    // ---- bad wounds ----

    /// `critically_wounded`
    pub(super) unsafe fn is_badly_wounded(&self) -> bool {
        if self.wound() == NO_WOUND {
            return false;
        }
        let shows = self.has_noted(Property::CriticallyWounded);
        if !shows {
            self.end_wound();
        }
        shows
    }

    unsafe fn has_noted(&self, what: Property) -> bool {
        (*self.brain.storage.list()).get(what as u32)
    }

    /// `critical_wound_external_conditions_suitable`
    pub(super) unsafe fn can_show_wound(&self) -> bool {
        let arm = self.look_at(self.active());
        let fits = arm.is_weapon
            && !self.animations.is_awaited_by_him()
            && aim::can_show_wound(self.moves.stance(), arm.animation)
            && self.squad().is_some_and(|squad| squad.is_fighting(self.object.address()));
        if fits {
            self.animations.repeat_whole();
        }
        fits
    }

    /// `critical_wounded_state_start`, `remove_critical_hit`
    pub(super) unsafe fn show_wound(&self, on: bool) {
        self.brain.storage.set(Property::CriticallyWounded as u32, on);
        self.animations.shows_wound.set(on);
    }

    /// `can_cry_enemy_is_wounded`, for those who are alive
    unsafe fn shout_if_fighting(&self, sound: usize) -> bool {
        let game = |what, _, _| match what {
            Aim::IsReady => self.brain.rules.is_running.get().into(),
            Aim::IsFighting => (self.brain.rules.action.get() == Act::CombatPlanner as u32).into(),
            Aim::IsInGroup => self.squad().is_some_and(|squad| squad.member_count() > 1).into(),
            Aim::FightAction => self.brain.action_below(),
            _ => 0,
        };
        let shouts = self.does_live() && aim::can_cry(Game(&game));
        if shouts {
            self.play_sound(sound as u32, [0; 4]);
        }
        shouts
    }

    /// `notify_on_wounded_or_killed`
    pub(super) unsafe fn tell_hitter(&self, who: Option<Object>) {
        let Some(who) = self.stalker(who).filter(|who| who.does_live()) else { return };
        if who.shout_if_fighting(SOUND_KILLED) {
            if let Some(told) = Function::find(b"_G.CAI_Stalker__OnEnemyWoundedOrKilled") {
                told.call((who.face(), self.face()));
            }
        }
        if let Some(squad) = self.squad() {
            squads::xr_rs_stalker_squad_add_corpse(squad, self.it, null());
        }
    }

    /// `wounded`: he lies down, or gets up.
    pub(crate) unsafe fn set_wounded(&self, on: bool) {
        if (self.fighter.get(Setting::IsWounded) != 0) == on || !self.does_live() {
            return;
        }
        if on {
            self.tell_hitter(self.mind().last_hitter());
        }
        self.fighter.set(Setting::IsWounded, on.into());
        self.walk_as_body(!on);
        if let Some(squad) = self.squad().filter(|squad| on && squad.is_fighting(self.it)) {
            squad.set_fighting(self.it, false);
        }
    }

    /// `set_enable_movement_collision`
    pub(crate) unsafe fn set_solid(&self, on: bool) {
        self.walk_as_body(false);
        if on {
            self.walk_as_body(true);
        }
    }

    /// `OnItemDrop`
    pub(crate) unsafe fn drop_item(&self, item: Item) {
        self.loses(item);
        if !self.does_live() || !self.is_badly_wounded() {
            return;
        }
        let active = self.active();
        if active.is_null() || active == item {
            self.brain.storage.set(Property::CriticallyWounded as u32, false);
        }
    }

    // ---- anomalies ----

    pub(super) unsafe fn feels_anomaly(&self) -> bool {
        self.is_in_anomaly() || self.has_noted(Property::Anomaly)
    }

    // ---- grenades ----

    /// `throw_force`
    pub(crate) unsafe fn throw_force(&self) -> f32 {
        self.aim_throw();
        let force = self.fighter.view().throw_velocity.get().magnitude();
        let Some(script) = Function::find_for::<f32>(b"_G.CAI_Stalker__GetMissileThrowForce") else { return force };
        let said: f32 = script.ask((self.face(), force));
        if is_valid(said) && said > 0.0 {
            return said;
        }
        self.complain(&format!("_g.CAI_Stalker__GetMissileThrowForce returned invalid value {said:.6} (must be > 0), ignoring"));
        force
    }

    /// `throw_target`. `cell`: where that is in the level. Then he misses.
    pub(super) unsafe fn throw_at(&self, target: Vec3, cell: Option<u32>, ignores: Option<Object>) {
        self.fighter.throw_at(target, ignores.map_or(null(), |ignores| ignores.address()));
        if let Some(cell) = cell {
            self.fighter.miss(self.level().cast(), cell, dice());
        }
    }

    /// `throw_position`: from where he throws what he holds
    unsafe fn throw_from(&self) -> Vec3 {
        let here = self.object.position();
        let item = self.active();
        let arm = self.look_at(item);
        let Some(missile) = arm.object.filter(|_| arm.is_missile) else { return here };
        let config = crate::whole::config();
        let section = missile.section();
        let section = crate::weather_config::Section::new(&config, section.c_str().unwrap_or_default());
        const OFFSET: &CStr = c"third_person_throw_point_offset";
        if section.ask_text(OFFSET, false).is_some() {
            return here.add(section.vec3(OFFSET));
        }
        let offset = self.object.place().transform_dir(thrown(item).expect("a missile").point);
        Vec3 { y: here.y + 2.0, ..here }.add(offset)
    }

    /// `is_throw_free`: does what he throws get to the target?
    unsafe fn is_throw_free(&self, time: f32) -> bool {
        let view = self.fighter.view();
        let gravity = Vec3::new(0.0, -physics::gravity(), 0.0);
        let flight = Flight {
            arc: Arc { start: view.throw_from.get(), velocity: view.throw_velocity.get(), gravity },
            end: view.throw_target.get(),
            time,
            size: Vec3::ZERO,
        };
        !flight.is_blocked_for(self.object, Object::new(view.throw_ignores.get().cast_mut()))
    }

    /// `update_throw_params`
    unsafe fn aim_throw(&self) {
        let told = Told::default();
        let ask = |what, a, _| match what {
            Fight::ThrowFrom => {
                told.place.set(self.throw_from());
                0
            }
            Fight::IsThrowFree => self.is_throw_free(f32::from_bits(a)).into(),
            _ => 0,
        };
        self.fighter.aim_throw(&self.object.place(), physics::gravity(), dice(), &Host { ask: &ask, told: &told });
    }

    /// Yes or no
    pub(super) unsafe fn has(&self, what: Is) -> bool {
        let has = |thing: &Cell<*const c_void>| {
            self.choose_weapon();
            !thing.get().is_null()
        };
        let view = self.fighter.view();
        match what {
            Is::HasWeapon => has(&view.weapon),
            Is::HasAmmo => has(&view.ammo),
            Is::SeesWeapon => has(&view.seen_weapon),
            Is::SeesAmmo => has(&view.seen_ammo),
            Is::ReadyToKill => self.is_ready_to_kill(),
            Is::ReadyToDetour => self.is_ready_to_detour(),
            Is::AbleToFire => self.can_fire_right_now(),
            Is::UsingSights => self.uses_sights(),
            Is::FireWorthIt => self.does_fire_make_sense(),
            Is::HittingEnemy => self.would_hit_enemy(),
            Is::HittingMember => self.would_hit_member(),
            Is::FeelingAnomaly => self.feels_anomaly(),
            Is::BadlyWounded => self.is_badly_wounded(),
            Is::ShowingWound => self.can_show_wound(),
            Is::ThrowFree => self.can_throw(),
            Is::HoldingStrapped => self.is_active_strapped(true),
            Is::HoldingUnstrapped => self.is_active_strapped(false),
            Is::NotingStrapped => self.hands.has_noted(crate::rules::plans::HandProperty::Strapped),
            Is::Handling => self.is_handling(),
        }
    }

    /// `throw_enabled`
    pub(super) unsafe fn can_throw(&self) -> bool {
        if !self.fighter.view().is_throw_good.get() {
            self.aim_throw();
        }
        self.fighter.view().is_throw_free.get()
    }

    /// His cover is not safe, for all of his squad or only for him.
    pub(super) unsafe fn avoid_cover(&self, time: u32, radius: f32, only_he: bool) {
        let Some(squad) = self.squad() else { return };
        let Some(cover) = squads::xr_rs_stalker_squad_cover(squad, self.it).cast::<CoverPoint>().as_ref() else { return };
        let by = if only_he { squad.mask(self.it) } else { u64::MAX };
        squads::xr_rs_stalker_squad_avoid(squad, null_mut(), &cover.position, time, radius, by, null());
    }

    pub(super) unsafe fn end_throw(&self) {
        if let Some(squad) = self.squad() {
            squads::xr_rs_stalker_squad_has_thrown(squad, now());
        }
        self.fighter.set(Setting::LastThrow, now());
    }

    // ---- covers ----

    fn held_cover(&self) -> Option<&'static CoverPoint> {
        // SAFETY: covers stay as long as the level.
        unsafe { self.fighter.view().cover.get().cast::<CoverPoint>().as_ref() }
    }

    unsafe fn seek(&self, from: Vec3, least: f32, most: f32) {
        self.best_cover_search().tell(Sought::about(from, [least, most, least]));
    }

    unsafe fn best_within(&self, radius: f32) -> *const c_void {
        self.search(self.best_cover_search(), self.object.position(), radius, true, true).cast()
    }

    /// `compute_enemy_distances`
    unsafe fn cover_distances(&self) -> Span {
        const NAMES: [&str; 2] = ["CAI_Stalker__GetMinCombatDist", "CAI_Stalker__GetMaxCombatDist"];
        const _: () = assert!(Limit::Least as u32 == 0 && Limit::Most as u32 == 1);
        let find = |which: u32| Function::find_for::<f32>(format!("_G.{}", NAMES[which as usize]).as_bytes());
        let game = |what, which: u32, value: u32| match what {
            CoverAsk::HasScript => find(which).is_some().into(),
            CoverAsk::AskScript => find(which).map_or(0, |script| script.ask::<f32>((self.face(), f32::from_bits(value))).to_bits()),
            CoverAsk::Complain => {
                self.complain(&format!("_g.{} returned invalid value {:.6}, ignoring", NAMES[which as usize], f32::from_bits(value)));
                0
            }
            _ => 0,
        };
        let weapon = self.best_weapon();
        choices::cover_distances(if weapon.is_null() { u32::MAX } else { self.look_at(weapon).kind }, Game(&game))
    }

    /// `find_best_cover`
    pub(crate) unsafe fn find_cover(&self, from: Vec3) -> *const c_void {
        use crate::game_settings::{g_ai_cover_search_far_radius, g_ai_cover_search_near_radius};
        let span = self.cover_distances();
        let arm = self.look_at(self.best_weapon());
        self.best_cover_search().takes_smart.set(arm.is_weapon && arm.slot == MAIN_SLOT);

        self.seek(from, span.least, span.most);
        let near = self.best_within(g_ai_cover_search_near_radius.get());
        if !near.is_null() {
            return near;
        }
        self.seek(from, span.least, span.most);
        self.best_within(g_ai_cover_search_far_radius.get())
    }

    /// `best_cover`
    pub(super) unsafe fn best_cover(&self, from: Vec3) -> *const c_void {
        let told = Told::default();
        let held = || self.held_cover().expect("asked about a cover");
        let ask = |what, _, _| {
            match what {
                CoverAsk::IsSmart => return (held().cell & SMART != 0).into(),
                CoverAsk::HasLoophole => {
                    let cover = &*core::ptr::from_ref(held()).cast::<Cover>();
                    let is_inside = self.moves.now().cover().is_some_and(|visited| core::ptr::eq(visited, cover));
                    return cover.best_against(from, is_inside).0.is_some().into();
                }
                CoverAsk::ForgetSearch => self.best_cover_search().doubt(),
                CoverAsk::EnemyDistance => return held().position.distance_to_sqr(from).to_bits(),
                CoverAsk::Rate => {
                    self.seek(from, NEAREST, FARTHEST);
                    return self.rate_cover(held()).to_bits();
                }
                CoverAsk::Advance => {
                    self.seek(from, NEAREST, FARTHEST);
                    told.give([self.best_within(ADVANCE), null()]);
                }
                CoverAsk::TellSquad => {
                    let cover = self.fighter.view().cover.get();
                    if let Some(squad) = self.squad() {
                        let place = cover.cast::<CoverPoint>().as_ref().map_or(null(), |cover| &raw const cover.position);
                        squads::xr_rs_stalker_squad_set_cover(squad, self.it, cover as *mut c_void, place);
                    }
                }
                CoverAsk::Search => told.give([self.find_cover(from), null()]),
                // A script may keep the cover that he holds.
                CoverAsk::MayChange => {
                    let script = Function::find_for::<bool>(b"_G.CAI_Stalker__AllowCoverRepick");
                    return script.is_none_or(|may| may.ask((self.face(),))).into();
                }
                CoverAsk::Change => self.change_cover(told.first().cast()),
                _ => {}
            }
            0
        };
        self.fighter.hold_cover(NEAREST, &Host { ask: &ask, told: &told });
        self.fighter.view().cover.get()
    }

    /// `on_best_cover_changed`
    unsafe fn change_cover(&self, cover: *const CoverPoint) {
        self.brain.change_cover();
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnBestCoverChanged") {
            let point = cover.as_ref();
            let is_smart = point.is_some_and(|point| point.cell & SMART != 0);
            let name = if is_smart { SharedStr::of_entry((*cover.cast::<Cover>()).name.entry()) } else { SharedStr::NULL };
            told.call((self.face(), point.map(|point| Constant(&raw const point.position)), is_smart, Text(name.c_str().unwrap_or_default().as_ptr())));
        }
    }

    /// Is anything of what he says to be heard?
    pub(crate) unsafe fn is_talking(&self) -> bool {
        (*self.talker).active_count(false) != 0
    }

    /// `on_danger_location_add`
    pub(crate) unsafe fn fear_place(&self, place: Vec3, radius: f32) {
        let cover = self.held_cover();
        let is_near = cover.is_some_and(|cover| is_within(cover.position, place, radius));
        if is_near {
            self.fighter.doubt_cover();
        }
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnDangerLocationAdd") {
            told.call((self.face(), New(place), radius, cover.is_none(), is_near));
        }
    }

    /// `on_danger_location_remove`
    pub(crate) unsafe fn trust_place(&self, place: Vec3, radius: f32) {
        let here = self.held_cover().map_or(self.object.position(), |cover| cover.position);
        if is_within(here, place, radius) {
            self.fighter.doubt_cover();
        }
    }
}
