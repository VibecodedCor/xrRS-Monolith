//! What a mutant knows about itself, for its states: whom it fights and what it eats, its home, its squad,
//! how it was hit, how it strikes and turns. Rust has all of that, so the states are answered here. What only the game can say goes
//! on to [`Ask`]'s first questions in `mutant_mind.cpp`, together with whom it is about.

use super::state::NONE;
use super::special::Special;
use super::orders::Voice;
use super::{Ask, Mutant, Orders, Setting, NOWHERE};
use crate::math::scalar::clamp;
use crate::math::Vec3;
use crate::mutants::common::Mutant as Common;
use crate::mutants::control::{faces, place_on_the_right};
use crate::mutants::controls::Controls;
use crate::mutants::fight::{rebuild_time, Melee};
use crate::mutants::home::Home;
use crate::mutants::knows::{Shown as Knows, Who};
use crate::mutants::memory::hit_from;
use crate::mutants::powers::dog;
use crate::mutants::powers::lifted::Lifting;
use crate::mutants::settings::{Changeable, Rush};
use crate::mutants::squads::Squad;
use crate::mutants::states::kinds::Whole;
use crate::mutants::tables::Action;
use crate::navigation::steering::Spot;
use crate::rules::{Game, Question};
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null;

/// `SMutantSelf`: where the rest of the mutant is. It stays there as long as the mutant.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parts {
    pub(in crate::mutants) knows: *const Knows,
    pub(in crate::mutants) home: *const Home,
    pub(in crate::mutants) common: *const Common,
    pub(in crate::mutants) settings: *const Changeable,
    pub(in crate::mutants) on_move: *const Rush,
    /// What only this kind has, or null: `SBurer`, `SBloodsucker`, `SChimera`, `SDogSettings`, `SPoltergeist`, `SSnork`
    pub(in crate::mutants) special: *const c_void,
    /// Of a burer
    pub(in crate::mutants) lifting: *const Lifting,
    pub(in crate::mutants) melee: *const Melee,
    pub(in crate::mutants) controls: *const Controls,
}

/// What a dog remembers between its rests and meals
#[derive(Clone, Copy)]
struct Dog {
    /// The state that it goes back to, or [`NONE`]
    saved: u32,
    /// Whether to look at that now
    checks: bool,
    has_just_eaten: bool,
    smells_since: u32,
    smells_for: u32,
}

/// `EMeal`: which corpse a state keeps in mind. There are two of them.
fn note_of(meal: u32) -> usize {
    (meal & 1) as usize
}

/// What the states remember together
pub struct Itself {
    kind: Whole,
    parts: Parts,
    /// The place asked for last
    answered: Cell<Vec3>,
    told: Cell<Vec3>,
    found: Cell<Vec3>,
    /// Number of an enemy that it remembers
    remembered: Cell<u32>,
    /// Of an attack on the run
    victim: Cell<Who>,
    /// Whom a dog fights
    fought: Cell<Who>,
    /// The corpses that it eats, and that it is about to bite
    noted: [Cell<Who>; 2],
    dog: Cell<Dog>,
    pub(super) special: Special,
}

impl Itself {
    /// # Safety
    /// What `parts` names is there, that of `mutant` too, and stays as long as this.
    pub unsafe fn new(mutant: Whole, parts: Parts) -> Itself {
        (*parts.common).becomes(mutant);
        Itself {
            kind: mutant,
            parts,
            answered: Cell::new(Vec3::ZERO),
            told: Cell::new(Vec3::ZERO),
            found: Cell::new(Vec3::ZERO),
            remembered: Cell::new(0),
            victim: Cell::new(null()),
            fought: Cell::new(null()),
            noted: [Cell::new(null()), Cell::new(null())],
            dog: Cell::new(Dog { saved: NONE, checks: false, has_just_eaten: false, smells_since: NONE, smells_for: 0 }),
            special: Special::new(mutant, parts.special, parts.lifting),
        }
    }

    // SAFETY of these: C++ promises it, see `xr_rs_mutant_new`.
    fn knows(&self) -> &Knows {
        unsafe { &*self.parts.knows }
    }

    fn home(&self) -> &Home {
        unsafe { &*self.parts.home }
    }

    fn common(&self) -> &Common {
        unsafe { &*self.parts.common }
    }

    /// C++ changes them, but not while somebody looks at what this returns.
    fn settings(&self) -> Changeable {
        unsafe { *self.parts.settings }
    }

    fn on_move(&self) -> Rush {
        unsafe { *self.parts.on_move }
    }

    fn melee(&self) -> &Melee {
        unsafe { &*self.parts.melee }
    }

    fn controls(&self) -> &Controls {
        unsafe { &*self.parts.controls }
    }

    fn corpse_of(&self, meal: u32) -> Who {
        if meal < 2 { self.knows().corpse.get() } else { self.knows().eaten.get() }
    }

    /// Somebody or something is gone. Was a burer going to throw it?
    pub fn forget(&self, who: Who) -> bool {
        for one in [&self.victim, &self.fought, &self.noted[0], &self.noted[1]] {
            if one.get() == who {
                one.set(null());
            }
        }
        self.special.forget(who)
    }

    /// A dog begins anew.
    pub fn reset_dog(&self) {
        self.change_dog(|dog| {
            dog.saved = NONE;
            dog.checks = false;
            dog.has_just_eaten = false;
        });
    }

    pub fn set_smells(&self, since: u32, times: u32) {
        self.change_dog(|dog| {
            dog.smells_since = since;
            dog.smells_for = times;
        });
    }

    fn change_dog(&self, change: impl FnOnce(&mut Dog)) {
        let mut dog = self.dog.get();
        change(&mut dog);
        self.dog.set(dog);
    }
}

/// `Host`: the game, and the mutant as it is now
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GameHost {
    pub(in crate::mutants) ctx: *mut c_void,
    /// Question, its two numbers, whom it is about, and a place: told or answered
    pub(in crate::mutants) ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: u32, a: u32, b: u32, who: Who, place: &mut Vec3) -> u32,
    pub(in crate::mutants) me: Who,
    pub(in crate::mutants) actor: Who,
    /// Or null
    pub(in crate::mutants) squad: *const Squad,
    /// Milliseconds
    pub(in crate::mutants) now: u32,
}

/// Whom a tree asks, and who does what comes out
pub struct Host<'a> {
    pub game: &'a GameHost,
    pub own: &'a Itself,
    pub now: u32,
}

impl<'a> Host<'a> {
    pub fn new(game: &'a GameHost, own: &'a Itself) -> Self {
        Host { game, own, now: game.now }
    }

    pub fn game(&self) -> Mutant<'_> {
        /// SAFETY: `host` is the one below, and `what` the number of a question.
        unsafe extern "C-unwind" fn ask(host: *mut c_void, what: u32, a: u32, b: u32) -> u32 {
            (*host.cast_const().cast::<Host>()).answer(Ask::of_number(what), a, b)
        }
        // SAFETY: it borrows this.
        unsafe { Game::of_host((self as *const Self).cast_mut().cast(), ask) }
    }

    pub fn carry_out(&self, orders: &Orders) {
        let controls = self.own.controls();
        let here = || self.place_of(Ask::PlaceOf, self.game.me);
        orders.steer(controls.way(), self.now, |node| self.node_place(node));
        orders.show(controls, self.now, here);
        orders.speak(|sound, how| {
            let at_once = match how {
                Voice::After(delay) => return self.say(sound, delay),
                Voice::Once => true,
                Voice::Usual => false,
            };
            let near = || self.ask_of(Ask::SquadNear, 0, null()) as u8;
            let to_actor = || self.place_of(Ask::PlaceOf, self.game.actor).distance_to(here());
            self.own.common().speaks(&self.own.settings(), sound, at_once, near, to_actor, |sound, delay| self.say(sound, delay));
        });
    }

    fn say(&self, sound: u32, delay: u32) {
        self.ask(Ask::DoSay, sound, delay, null(), &mut self.own.told.get());
    }

    pub fn act(&self, what: Ask, a: u32) {
        self.answer(what, a, 0);
    }

    pub fn is(&self, what: Ask) -> bool {
        self.answer(what, 0, 0) != 0
    }

    // ---- the way

    fn node_place(&self, node: u32) -> Vec3 {
        let mut place = Vec3::ZERO;
        self.ask(Ask::NodePlace, node, 0, null(), &mut place);
        place
    }

    /// Where it is, or the nearest place where it may be
    fn allowed_place(&self) -> Spot {
        let mut place = self.place_of(Ask::PlaceOf, self.game.me);
        let may_stay = self.ask_of(Ask::MayStay, 0, null()) != 0;
        let cell = if may_stay { NOWHERE } else { self.ask(Ask::MayGoNearest, 0, 0, null(), &mut place) };
        Spot { cell, place }
    }

    // ---- the game

    fn ask(&self, what: Ask, a: u32, b: u32, who: Who, place: &mut Vec3) -> u32 {
        // SAFETY: C++ promises it, see `xr_rs_mutant_do`.
        unsafe { (self.game.ask)(self.game.ctx, what.number(), a, b, who, place) }
    }

    /// Something about somebody
    pub(super) fn ask_of(&self, what: Ask, a: u32, who: Who) -> u32 {
        self.ask(what, a, 0, who, &mut self.own.told.get())
    }

    /// Something about the place told
    pub(super) fn ask_told(&self, what: Ask, a: u32) -> u32 {
        self.ask_of(what, a, null())
    }

    /// To the place told
    pub(super) fn throw(&self, is_selected: bool, time: u32, thing: Who) {
        self.ask(Ask::DoThrow, is_selected.into(), time, thing, &mut self.own.told.get());
    }

    pub(super) fn place_of(&self, what: Ask, who: Who) -> Vec3 {
        let mut place = Vec3::ZERO;
        if !who.is_null() {
            self.ask(what, 0, 0, who, &mut place);
        }
        place
    }

    fn node_of(&self, who: Who) -> u32 {
        if who.is_null() { NOWHERE } else { self.ask_of(Ask::NodeOf, 0, who) }
    }

    // ---- its squad

    fn squad(&self) -> Option<&Squad> {
        // SAFETY: as above
        unsafe { self.game.squad.as_ref() }
    }

    fn with_squad(&self, what: impl FnOnce(&Squad)) -> u32 {
        if let Some(squad) = self.squad() {
            what(squad);
        }
        0
    }

    fn leader(&self) -> Who {
        self.squad().map_or(null(), Squad::leader)
    }

    fn join_fight(&self) {
        /// `u8(-1)`: it is not in the squad yet.
        const NO_NUMBER: u32 = 0xff;
        let knows = self.own.knows();
        let enemy = knows.enemy.get();
        self.own.fought.set(enemy);
        let Some(squad) = self.squad() else { return };
        if self.ask_of(Ask::NumberInSquad, 0, enemy) == NO_NUMBER {
            squad.set_leader(self.game.me);
            self.ask_of(Ask::DoNumberSquad, 0, enemy);
        }
        squad.attacks(self.game.me, knows.enemy.get());
        self.ask_of(Ask::DoGiveOrders, 0, enemy);
    }

    // ---- what is answered here

    pub(super) fn place(&self, what: Ask, a: u32) -> Vec3 {
        let (own, me) = (self.own, self.game.me);
        let knows = own.knows();
        let (enemy, corpse, eaten) = (knows.enemy.get(), knows.corpse.get(), knows.eaten.get());
        let order = || self.squad().map(|squad| squad.order_of(me));
        match what {
            Ask::Place => self.place_of(Ask::PlaceOf, me),
            Ask::Looks => self.place_of(Ask::DirectionOf, me),
            Ask::EnemyPlace => self.place_of(Ask::PlaceOf, enemy),
            Ask::EnemyKnownPlace => knows.enemy_place.get(),
            Ask::EnemyLooks => self.place_of(Ask::DirectionOf, enemy),
            Ask::FollowedPlace => self.place_of(Ask::PlaceOf, own.common().follows.get()),
            Ask::EnemyHead => self.place_of(Ask::HeadOf, enemy),
            Ask::VictimPlace => {
                let victim = own.victim.get();
                self.place_of(Ask::PlaceOf, if victim.is_null() { enemy } else { victim })
            }
            Ask::RememberedPlace => {
                let one = knows.enemy_at(own.remembered.get());
                self.place_of(Ask::PlaceOf, one.unwrap_or(null()))
            }
            Ask::HitPlace => knows.last_hit().map_or(Vec3::ZERO, |hit| hit.place),
            Ask::HitDirection => {
                let looks = self.place_of(Ask::DirectionOf, me);
                knows.last_hit().map_or(looks, |hit| hit_from(looks, hit.side))
            }
            Ask::NoisePlace => knows.worst_noise().map_or(Vec3::ZERO, |noise| noise.place),
            Ask::CorpsePlace => self.place_of(Ask::PlaceOf, corpse),
            Ask::CorpseKnownPlace => knows.corpse_place.get(),
            Ask::CorpseBone => self.place_of(Ask::BoneOf, corpse),
            Ask::EatenPlace => self.place_of(Ask::PlaceOf, eaten),
            Ask::EatenBone => self.place_of(Ask::BoneOf, eaten),
            Ask::HomePlace => own.home().place(self.place_of(Ask::PlaceOf, me)),
            Ask::OrderPlace => order().map_or(Vec3::ZERO, |order| order.place),
            Ask::OrderDirection => order().map_or(Vec3::ZERO, |order| order.dir),
            Ask::LeaderPlace => self.place_of(Ask::PlaceOf, self.leader()),
            Ask::FoundPlace => own.found.get(),
            Ask::ThingPlace => self.thing_place(a),
            _ => {
                let mut place = Vec3::ZERO;
                self.ask(what, a, 0, enemy, &mut place);
                place
            }
        }
    }

    /// A node, and the place that goes with it. A mutant goes to the nearest place that it may go to even if
    /// that is on no node.
    fn find(&self, what: Ask, a: u32, b: u32, mut place: Vec3) -> u32 {
        let node = self.ask(what, a, b, self.own.knows().enemy.get(), &mut place);
        self.own.found.set(place);
        node
    }

    fn setting(&self, which: u32) -> Option<u32> {
        let (now, on_move) = (self.own.settings(), self.own.on_move());
        let is = |setting: Setting| setting as u32 == which;
        for (setting, time) in [
            (Setting::IdleDelay, now.idle_sound_delay),
            (Setting::EatDelay, now.eat_sound_delay),
            (Setting::AttackDelay, now.attack_sound_delay),
        ] {
            if is(setting) {
                return Some(time);
            }
        }
        [
            (Setting::RunAttackDistance, 0.0), // No kind of mutant may (`ability_run_attack`).
            (Setting::CorpseDistance, now.corpse_distance),
            (Setting::EatPerSecond, now.eat_often),
            (Setting::FarRadius, clamp(on_move.far_radius, 0.0, 100.0)),
            (Setting::AttackRadius, on_move.attack_radius),
            (Setting::PrepareTime, on_move.prepare_time),
            (Setting::MaxCloseTime, on_move.longest),
            (Setting::SidePeriod, on_move.side_period),
            (Setting::Prediction, on_move.prediction),
        ]
        .into_iter()
        .find_map(|(setting, value)| is(setting).then_some(value.to_bits()))
    }

    fn distance_to_enemy(&self) -> f32 {
        f32::from_bits(self.ask_of(Ask::EnemyDistance, 0, self.own.knows().enemy.get()))
    }

    fn is_in_home(&self, radius: f32) -> u32 {
        self.own.home().is_home(self.own.told.get(), radius).into()
    }

    pub fn answer(&self, what: Ask, a: u32, b: u32) -> u32 {
        let (own, now, me) = (self.own, self.now, self.game.me);
        let (knows, common) = (own.knows(), own.common());
        let (enemy, corpse) = (knows.enemy.get(), knows.corpse.get());
        if is_place(what) {
            if b == 0 {
                own.answered.set(self.place(what, a));
            }
            let Vec3 { x, y, z } = own.answered.get();
            return [x, y, z][b as usize % 3].to_bits();
        }
        match what {
            Ask::TellPlace => {
                let mut told = own.told.get();
                *[&mut told.x, &mut told.y, &mut told.z][a as usize % 3] = f32::from_bits(b);
                own.told.set(told);
                0
            }
            Ask::AtHome => self.is_in_home(own.home().most()),
            Ask::AtMidHome => self.is_in_home(own.home().middle()),
            Ask::AtMinHome => self.is_in_home(own.home().least()),
            Ask::MayGoNearest | Ask::Cover => self.find(what, a, b, own.told.get()),
            Ask::CoverNearHit => self.find(what, a, b, self.place(Ask::HitPlace, 0)),

            // enemies
            Ask::HasEnemy => (!enemy.is_null()).into(),
            Ask::EnemyIsActor => (enemy == self.game.actor).into(),
            Ask::EnemyNode => self.node_of(enemy),
            Ask::EnemyKnownNode => knows.enemy_node.get(),
            Ask::EnemySeenAt => knows.enemy_time.get(),
            Ask::Enemies => knows.enemies_count(),
            Ask::EnemyFlags => knows.enemy_flags.get(),
            Ask::NodeEnemySeenFrom => knows.own_node.get(),
            Ask::NextRemembered => {
                let i = if a != 0 { 0 } else { own.remembered.get().wrapping_add(1) };
                own.remembered.set(i);
                match knows.enemy_at(i) {
                    None => 0,
                    Some(one) if one == enemy => 2,
                    Some(_) => 1,
                }
            }
            Ask::DoAttackRemembered => {
                own.victim.set(knows.enemy_at(own.remembered.get()).unwrap_or(null()));
                0
            }
            Ask::Danger => knows.danger.get(),
            Ask::EnemyInReach => {
                let is_beside_it = !enemy.is_null() && self.node_of(me) == self.node_of(enemy);
                common.reaches_enemy(now, is_beside_it).into()
            }
            Ask::DoJoinFight => {
                self.join_fight();
                0
            }
            Ask::DoLeaveFight => self.ask_of(what, a, own.fought.get()),

            // what happened
            Ask::HitAt => knows.last_hit().map_or(0, |hit| hit.time),
            Ask::IsHit => knows.is_hit().into(),
            Ask::HearsDanger => common.hears_danger.get().into(),
            Ask::Hears => common.hears_something.get().into(),
            Ask::HearsHelp => knows.hears_help(now).into(),
            Ask::HelpNode => knows.help_node.get(),
            Ask::HasCorpse => (!corpse.is_null()).into(),
            Ask::HasEaten => (!knows.eaten.get().is_null()).into(),
            Ask::IsDespondent => (knows.morale.get() < knows.despondent_below.get()).into(),
            Ask::StruckAt => common.struck_at.get(),
            Ask::DoForgetStrike => {
                common.struck_at.set(0);
                0
            }
            Ask::DoSleep => {
                common.is_asleep.set(a != 0);
                0
            }

            // how it strikes, turns and plays animations
            Ask::CanStrike => {
                let sees = self.ask_of(Ask::SeesEnemy, 0, enemy) != 0;
                (sees && self.distance_to_enemy() < own.melee().nearest()).into()
            }
            Ask::StopsStriking => (self.distance_to_enemy() > own.melee().farthest()).into(),
            Ask::ReachMin => own.melee().nearest().to_bits(),
            Ask::ReachMax => own.melee().farthest().to_bits(),
            Ask::DoReadyMelee => {
                own.melee().begins();
                0
            }
            Ask::Turns => own.controls().is_turning().into(),
            Ask::Heading => own.controls().heading().to_bits(),
            Ask::FacesEnemy => {
                let (from, to) = (self.place_of(Ask::PlaceOf, me), self.place_of(Ask::PlaceOf, enemy));
                faces(from, self.place_of(Ask::DirectionOf, me), to, f32::from_bits(a)).into()
            }
            Ask::IsFromRight => {
                let from = self.place_of(Ask::PlaceOf, me);
                place_on_the_right(from, own.told.get(), own.controls().heading()).into()
            }
            Ask::Speed => own.controls().speed().to_bits(),
            Ask::RunSpeed => own.controls().run_speed().to_bits(),
            Ask::MovesOnPath => own.controls().is_under_way().into(),
            Ask::IsPathEnd => own.controls().is_way_over(self.place_of(Ask::PlaceOf, me), f32::from_bits(a)).into(),
            Ask::PathBuiltAt => own.controls().way_built_at(),
            Ask::DoPreparePath => {
                own.controls().way().prepare(self.allowed_place());
                0
            }
            Ask::DoGoToRestriction => {
                let cell = self.ask_of(Ask::NodeNearest, 0, null());
                if cell != NOWHERE {
                    own.controls().way().go_to(Spot { cell, place: self.node_place(cell) });
                }
                0
            }
            Ask::DoWalkToTask => {
                own.controls().way().wander(Some(self.ask_of(Ask::TaskVertex, 0, null())));
                0
            }
            Ask::IsBusy => own.controls().plays_three().into(),
            Ask::IsJumping => own.controls().is_jumping().into(),
            Ask::Override => own.controls().ordered_motion(),
            Ask::DoClearOverride => {
                own.controls().forget_ordered_motion();
                0
            }
            Ask::DoOverride => {
                own.controls().order_motion(a, b);
                0
            }

            // what its kind can do
            Ask::MayRunAttack => 0, // `ability_run_attack`: none of them
            Ask::MayDrag => own.kind.may_drag().into(),
            Ask::FeelsFar => own.kind.feels_far().into(),
            Ask::RunsHome => own.kind.runs_home().into(),
            Ask::IsControlled => (!own.common().controller.get().is_null()).into(),
            Ask::IsIndoor => own.common().is_indoor.get().into(),
            Ask::RebuildTime => {
                let rule = if own.kind == Whole::Dog { dog::new_path } else { rebuild_time };
                rule(self.place_of(Ask::PlaceOf, enemy), self.place_of(Ask::PlaceOf, me))
            }

            // its home
            Ask::HasHome => own.home().is_there().into(),
            Ask::IsAtHome => own.home().is_home(self.place_of(Ask::PlaceOf, me), own.home().most()).into(),
            Ask::IsAtHomeLately => common.is_home(now).into(),
            Ask::IsHomeAggressive => own.home().is_aggressive().into(),
            Ask::HomeRadius => if a != 0 { own.home().middle() } else { own.home().least() }.to_bits(),

            Ask::Node => self.node_of(me),
            Ask::AttacksOnMove => own.on_move().enabled.into(),
            Ask::Setting => self.setting(a).unwrap_or_else(|| own.special.setting(a)),

            Ask::DoTurnToEnemy => {
                own.controls().face(self.place_of(Ask::PlaceOf, me), self.place_of(Ask::PlaceOf, enemy), now, 0, 0.0);
                0
            }
            Ask::DoStandIdle => {
                own.controls().act(Action::StandIdle as u32, 0);
                0
            }

            // its squad
            Ask::HasSquad => self.squad().is_some().into(),
            Ask::IsSquadActive => (self.squad().is_some() && self.ask_of(Ask::SquadSize, 0, enemy) != 0).into(),
            Ask::Order => self.squad().map_or(Squad::NOTHING_TO_DO, |squad| squad.order_of(me).kind),
            Ask::LeaderNode => self.node_of(self.leader()),
            Ask::IsLeader => (self.leader() == me).into(),
            Ask::IsHomeInDanger => self.squad().is_some_and(|squad| squad.is_home_in_danger(now)).into(),
            Ask::DoHomeInDanger => self.with_squad(|squad| squad.warn_home(now)),
            Ask::DoLead => self.with_squad(|squad| {
                squad.set_leader(me);
                squad.rests(me, enemy);
            }),
            Ask::DoGoalAttack => self.with_squad(|squad| squad.attacks(me, enemy)),
            Ask::DoLockCover => self.with_squad(|squad| squad.lock_cover(a, true)),
            Ask::DoUnlockCover => self.with_squad(|squad| squad.lock_cover(a, false)),
            Ask::CorpseIsLocked => self.squad().is_some_and(|squad| squad.is_locked_corpse(corpse)).into(),
            Ask::DoLockCorpse => self.with_squad(|squad| squad.lock_corpse(corpse, true)),
            Ask::DoUnlockCorpse => self.with_squad(|squad| squad.lock_corpse(corpse, false)),

            // corpses
            Ask::CorpseIsTaken | Ask::DoKick => self.ask_of(what, a, corpse),
            Ask::DoTakeCorpse => {
                knows.eaten.set(corpse);
                self.ask_of(what, a, corpse)
            }
            Ask::DoGrip => self.ask_of(what, a, if a != 0 { knows.eaten.get() } else { corpse }),
            Ask::MayDragEaten | Ask::DoFreeCorpse => self.ask_of(what, a, knows.eaten.get()),
            Ask::DoForgetCorpse => {
                knows.eaten.set(null());
                0
            }
            Ask::DoNoteCorpse => {
                own.noted[note_of(a)].set(own.corpse_of(a));
                0
            }
            Ask::IsNotedCorpse => (own.noted[note_of(a)].get() == own.corpse_of(a)).into(),
            Ask::DoEat => self.ask_of(what, a, own.noted[note_of(a)].get()),

            // dogs
            Ask::DoAnimation => {
                own.change_dog(|dog| dog.checks = true);
                self.ask_of(what, a, enemy)
            }
            Ask::SavedState => own.dog.get().saved,
            Ask::ChecksState => own.dog.get().checks.into(),
            Ask::HasJustEaten => own.dog.get().has_just_eaten.into(),
            Ask::SmellsSince => own.dog.get().smells_since,
            Ask::SmellsFor => own.dog.get().smells_for,
            Ask::DoSaveState | Ask::DoCheckState | Ask::DoHasJustEaten | Ask::DoSmellSince | Ask::DoSmellFor => {
                own.change_dog(|dog| match what {
                    Ask::DoSaveState => dog.saved = a,
                    Ask::DoCheckState => dog.checks = a != 0,
                    Ask::DoHasJustEaten => dog.has_just_eaten = a != 0,
                    Ask::DoSmellSince => dog.smells_since = a,
                    _ => dog.smells_for = a,
                });
                0
            }

            _ => match self.answer_specially(what, a, b) {
                Some(answer) => answer,
                None => self.ask(what, a, b, enemy, &mut own.told.get()),
            },
        }
    }
}

/// Is the answer a place or a direction?
fn is_place(what: Ask) -> bool {
    use Ask::*;
    matches!(
        what,
        NodePlace | OpenDirection | FollowedPlace | ThingPlace | Place | Looks | EnemyPlace | EnemyKnownPlace | HitPlace
            | NoisePlace | CorpsePlace | CorpseKnownPlace | CorpseBone | EatenPlace | EatenBone | HomePlace | OrderPlace
            | OrderDirection | LeaderPlace | FoundPlace | RememberedPlace | VictimPlace | EnemyLooks | EnemyHead
            | HitDirection
    )
}
