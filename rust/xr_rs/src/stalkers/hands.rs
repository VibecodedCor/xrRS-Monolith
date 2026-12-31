//! What stalkers do with the weapons and grenades that they have: `CObjectHandler` with its planner, its actions and its
//! evaluators. The rules for each thing to do are in [`rules::handler`](crate::rules::handler), what they need and
//! change in [`rules::plans`](crate::rules::plans). What is here keeps the plan, what is noted for it, and what is
//! known of every thing.
//!
//! The planner searches backwards, from what is wanted to how things are. A property or act belongs to one thing: its
//! number has the id of the thing in the upper half. Only [`HandProperty::ItemID`] says that there is nothing in the
//! hands, whatever the thing, and so belongs to [`NOTHING`].
//!
//! Nothing is borrowed while the game is asked.

use super::plans::{Action, Calls, News, Object, Planner, Stage};
use super::states::{Property, State};
use crate::game_settings::{g_ai_aim_inertia_time, g_ai_aim_queue_inertia_time, g_ai_grenade_throw_delay_base, g_ai_grenade_throw_delay_step};
use crate::items::bag::{Bag, Carried};
use crate::items::gun::Arm;
use crate::items::hand_calls::Hand;
use crate::items::in_hands::InHands;
use crate::items::states::state;
use crate::items::{magazine, states as weapons};
use crate::rules::handler::{self, Ask, Bursts, Fact, Moment, Strapping};
use crate::rules::plans::{operators, HandAct, HandProperty, Plan};
use crate::rules::Game;
use crate::stop::{if_thrown, until_thrown};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// The game and the stalker, for one call.
#[repr(C)]
pub struct CHost {
    pub(super) ctx: *mut c_void,
    /// `item`: the `CInventoryItem` that the question is about, or null for what is in the hands.
    pub(super) ask: unsafe extern "C" fn(ctx: *mut c_void, item: Object, what: Ask, a: u32, b: u32) -> u32,
    /// `Device.dwTimeGlobal`
    pub(super) now: u32,
    /// The log wants to know what he does.
    pub(super) is_logged: bool,
    /// Does he never run out of ammo?
    pub(super) has_endless_ammo: bool,
    /// Something was thrown, and nothing more is to be asked.
    pub(super) thrown: Cell<i32>,
    pub(super) bag: *const Bag,
}

/// `XrRsStalkerHandsThing`: a weapon or missile, and where C++ keeps what is known of it. It stays there as long as he has it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Held {
    pub(super) carried: Carried,
    hands: *const InHands,
    /// Null for a missile, as the next one
    weapon: *mut weapons::Head,
    ammo: *const magazine::Head,
}

impl Held {
    /// Of a weapon or a missile
    pub(super) unsafe fn of(item: *mut c_void) -> Held {
        let carried = Carried::of_class(item);
        let hands: *const InHands = Hand::of(carried.object()).expect("weapons are held in hands").state();
        let (weapon, ammo) = Arm::of(carried.object()).map_or((null_mut(), null()), Arm::heads);
        Held { carried, hands, weapon, ammo }
    }

    // SAFETY of these: see above. Nothing is borrowed.
    fn state(&self) -> u32 {
        unsafe { (*self.hands).state }
    }

    fn is_pending(&self) -> bool {
        unsafe { (*self.hands).is_pending() }
    }

    fn weapon<T>(&self, get: impl FnOnce(&weapons::Head) -> T) -> Option<T> {
        unsafe { self.weapon.as_ref() }.map(get)
    }

    fn ammo<T>(&self, get: impl FnOnce(&magazine::Head) -> T) -> Option<T> {
        unsafe { self.ammo.as_ref() }.map(get)
    }
}

#[derive(Clone, Copy)]
pub struct World<'a>(&'a CHost);

impl World<'_> {
    /// # Safety
    /// The host has to be what `Parts::with_hands` or a rig makes.
    pub unsafe fn new(host: *const CHost) -> Self {
        World(&*host)
    }

    fn ask(self, item: Object, what: Ask, a: u32, b: u32) -> u32 {
        // SAFETY: as promised to new()
        let answer = unsafe { (self.0.ask)(self.0.ctx, item, what, a, b) };
        if_thrown(self.0.thrown.get() != 0);
        answer
    }

    fn number(self, item: Object, what: Ask) -> u32 {
        self.ask(item, what, 0, 0)
    }

    fn is(self, item: Object, what: Ask) -> bool {
        self.number(item, what) != 0
    }

    fn act(self, item: Object, what: Ask) {
        self.number(item, what);
    }
}

/// What a thing is.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Weapon,
    /// One that can shoot in bursts.
    Magazined,
    Missile,
}

/// `CMissile::EMissileStates`
const MISSILE_THROW: u32 = 7;
const MISSILE_THROW_END: u32 = 8;

/// The number of having no thing.
const NOTHING: u16 = u16::MAX;

/// `CObjectHandlerPlanner::uid`
fn uid(id: u16, number: u32) -> u32 {
    (id as u32) << 16 | number
}

/// How a property is found out, `CObjectPropertyEvaluator*`
#[derive(Clone, Copy)]
enum Truth {
    Always(bool),
    /// What he has noted himself.
    Noted,
    Rule(Fact),
    HasAmmo,
    IsEmpty,
    /// Is a missile about to fly?
    IsThrowing,
    IsThrown,
}

const WEAPON: &[(HandProperty, Truth)] = {
    use HandProperty::*;
    use Truth::*;
    &[
        (Hidden, Rule(Fact::WeaponHidden)),
        (Aimed1, Noted),
        (Aimed2, Noted),
        (Strapped, Noted),
        (Strapped2Idle, Noted),
        (Ammo1, HasAmmo),
        (Ammo2, Always(false)),
        (Empty1, IsEmpty),
        (Empty2, Always(false)),
        (Full1, Rule(Fact::WeaponFull)),
        (Full2, Always(false)),
        (Ready1, Rule(Fact::WeaponReady)),
        (Ready2, Always(false)),
        (QueueWait1, Rule(Fact::BurstBegun)),
        (QueueWait2, Rule(Fact::BurstBegun)),
        (Switch1, Always(true)),
        (Switch2, Always(false)),
        // Never true, so that he goes on with what leads to it
        (Firing1, Always(false)),
        (FiringNoReload1, Always(false)),
        (Firing2, Always(false)),
        (Idle, Always(false)),
        (IdleStrap, Always(false)),
        (Dropped, Always(false)),
        (Aiming1, Always(false)),
        (Aiming2, Always(false)),
        (AimingReady1, Always(false)),
        (AimingReady2, Always(false)),
        (AimForceFull1, Always(false)),
        (AimForceFull2, Always(false)),
    ]
};

const MISSILE: &[(HandProperty, Truth)] = {
    use HandProperty::*;
    use Truth::*;
    &[
        (Hidden, Rule(Fact::MissileHidden)),
        (ThrowStarted, IsThrowing),
        (Throw, IsThrown),
        (Dropped, Always(false)),
        (Firing1, Always(false)),
        (Idle, Always(false)),
    ]
};

const NOBODY: &[(HandProperty, Truth)] =
    &[(HandProperty::ItemID, Truth::Rule(Fact::NothingInHands)), (HandProperty::Idle, Truth::Always(false))];

/// All that can be done with one of the things.
const ACTS: &[HandAct] = {
    use HandAct::*;
    &[
        Show, Hide, Drop, Strapping, Strapping2Idle, Unstrapping, Unstrapping2Idle, Strapped, Idle, Aim1, Aim2, AimForceFull1,
        AimForceFull2, Reload1, Reload2, ForceReload1, ForceReload2, Fire1, FireNoReload, Fire2, Switch1, Switch2, QueueWait1,
        QueueWait2, AimingReady1, AimingReady2, GetAmmo1, GetAmmo2, ThrowStart, Throw, Threaten,
    ]
};

/// A weapon or missile that he has, or having nothing.
#[derive(Clone, Copy)]
struct Thing {
    id: u16,
    item: Object,
    held: Option<Held>,
    is_magazined: bool,
    facts: &'static [(HandProperty, Truth)],
}

/// Something that can be done with a thing, `CObjectActionBase`
struct Deed {
    /// Number of the thing and of the act
    id: u32,
    act: HandAct,
    thing: Thing,
    /// For the planner
    action: Action,
    started: Cell<u32>,
    /// How long it takes, for those that take some time.
    lasts: Cell<u32>,
    has_fired: Cell<bool>,
}

impl Deed {
    /// `CActionBase::completed`
    fn is_time_up(&self, now: u32) -> bool {
        self.started.get().wrapping_add(self.lasts.get()) <= now
    }

    /// What is noted once he has aimed for long enough.
    fn aims(&self) -> Option<HandProperty> {
        use HandAct::*;
        match self.act {
            Aim1 | AimingReady1 | AimForceFull1 => Some(HandProperty::Aimed1),
            Aim2 | AimingReady2 | AimForceFull2 => Some(HandProperty::Aimed2),
            _ => None,
        }
    }

    fn straps(&self) -> Option<Strapping> {
        Some(match self.act {
            HandAct::Strapping => Strapping::Strap,
            HandAct::Strapping2Idle => Strapping::StrapToIdle,
            HandAct::Unstrapping => Strapping::Unstrap,
            HandAct::Unstrapping2Idle => Strapping::UnstrapToIdle,
            _ => return None,
        })
    }
}

/// `CObjectHandler`, as far as plans need it, and `CObjectHandlerPlanner`
pub struct Hands {
    planner: Planner,
    /// Who the planner asks, while it does something.
    host: Cell<*const CHost>,
    /// In the order of their numbers
    things: RefCell<Vec<Thing>>,
    /// In the order of their numbers
    deeds: RefCell<Vec<Rc<Deed>>>,
    /// `m_storage`: a bit for every [`HandProperty`] that he has noted. A weapon asks while the picture is drawn, beside the thread
    /// of the NPCs, which alone changes it.
    notes: AtomicU64,
    bursts: Cell<Bursts>,
    /// The deed that waits for the end of an animation.
    listening: Cell<Option<u32>>,
    /// The bones that hold a weapon: his right hand, a finger of it and one of the left. Any thread asks for these two.
    bones: [AtomicI32; 3],
    /// Where a weapon hangs on his back: the numbers of two bones, and the one of that weapon in front
    strap: AtomicU64,
}

impl Hands {
    pub(super) fn new() -> Box<Self> {
        let calls = Calls { evaluate, weight, carry_out, may_switch, tell };
        let mut place = Box::<Self>::new_uninit();
        let me = place.as_mut_ptr().cast();
        place.write(Hands {
            planner: Planner::new(me, calls, true),
            host: Cell::new(core::ptr::null()),
            things: RefCell::default(),
            deeds: RefCell::default(),
            notes: AtomicU64::new(0),
            bursts: Cell::new(Bursts { limits: [0; 4], size: 0, pause: 0, next_change: 0 }),
            listening: Cell::new(None),
                bones: [const { AtomicI32::new(0) }; 3],
                strap: AtomicU64::new(u64::MAX),
        });
        // SAFETY: it has just been written
        unsafe { place.assume_init() }
    }

    pub(super) fn has_noted(&self, property: HandProperty) -> bool {
        self.notes.load(Relaxed) >> property as u32 & 1 != 0
    }

    fn note(&self, property: HandProperty, value: bool) {
        self.note_number(property as u32, value);
    }

    fn note_number(&self, property: u32, value: bool) {
        self.notes.store(self.notes.load(Relaxed) & !(1 << property) | (value as u64) << property, Relaxed);
    }

    fn deed(&self, id: u32) -> Option<Rc<Deed>> {
        let deeds = self.deeds.borrow();
        deeds.binary_search_by_key(&id, |deed| deed.id).ok().map(|at| deeds[at].clone())
    }

    /// The deed with this number or, if there is none, the next one, which the engine is used to.
    fn deed_from(&self, id: u32) -> Option<Rc<Deed>> {
        let deeds = self.deeds.borrow();
        deeds.get(deeds.partition_point(|deed| deed.id < id)).cloned()
    }

    fn deed_of(&self, id: u16, act: HandAct) -> Option<Rc<Deed>> {
        self.deed_from(uid(id, act as u32))
    }

    // ---- what he has ----

    /// `setup`: he has nothing.
    pub(super) fn reset(&self, w: World) {
        self.planner.setup();
        self.bursts.set(Bursts { limits: [0; 4], size: 0, pause: 0, next_change: 0 });
        let ids: Vec<_> = self.things.borrow().iter().map(|thing| thing.id).collect();
        ids.into_iter().for_each(|id| self.lose(id, w));
        self.planner.forget_missing();
        self.notes.store(0, Relaxed);
        self.get(Thing { id: NOTHING, item: null_mut(), held: None, is_magazined: false, facts: NOBODY }, Plan::Nothing);
        self.want(NOTHING, HandProperty::Idle);
    }

    /// `add_item`
    pub(super) fn add(&self, id: u16, held: Held, sort: Sort, w: World) {
        self.lose(id, w);
        let (facts, plan) = if sort == Sort::Missile { (MISSILE, Plan::Missile) } else { (WEAPON, Plan::Weapon) };
        self.get(Thing { id, item: held.carried.item(), held: Some(held), is_magazined: sort == Sort::Magazined, facts }, plan);
        if sort == Sort::Missile {
            // Until he knows how far to throw
            self.deed_of(id, HandAct::ThrowStart).inspect(|deed| deed.lasts.set(1500));
            return;
        }
        self.set_aim_time(id, g_ai_aim_inertia_time.get());
        self.set_pause(id, g_ai_aim_queue_inertia_time.get());
    }

    fn get(&self, thing: Thing, plan: Plan) {
        for (property, _) in thing.facts {
            let id = uid(thing.id, *property as u32);
            self.planner.add_evaluator(id, id as usize as Object);
        }
        {
            let mut things = self.things.borrow_mut();
            let at = things.partition_point(|t| t.id < thing.id);
            things.insert(at, thing);
        }
        for operator in operators(plan) {
            let Some(&act) = ACTS.iter().find(|act| **act as u32 == operator.id) else { continue };
            let deed = Rc::new(Deed {
                id: uid(thing.id, operator.id),
                act,
                thing,
                action: Action::with_weight(1),
                started: Cell::new(0),
                lasts: Cell::new(0),
                has_fired: Cell::new(false),
            });
            for (list, changes) in [(operator.needs, false), (operator.gives, true)] {
                let mut side = deed.action.side(changes).borrow_mut();
                let side = Arc::make_mut(&mut side);
                for &(number, value) in list {
                    let of = if number == HandProperty::ItemID as u32 { NOTHING } else { thing.id };
                    side.add(Property { id: uid(of, number), value });
                }
            }
            // SAFETY: it is taken out of the planner before it is dropped, and does not move until then
            unsafe { self.planner.add_action(deed.id, deed.id as usize as Object, &deed.action, false) };
            let mut deeds = self.deeds.borrow_mut();
            let at = deeds.partition_point(|d| d.id < deed.id);
            deeds.insert(at, deed);
        }
    }

    /// `remove_item`
    pub(super) fn remove(&self, id: u16, w: World) {
        let wanted = self.planner.target.borrow().list().last().map(|p| (p.id >> 16) as u16);
        if wanted == Some(id) {
            self.notes.store(0, Relaxed);
            self.want(NOTHING, HandProperty::Idle);
        }
        self.lose(id, w);
    }

    fn lose(&self, id: u16, w: World) {
        while let Some(next) = self.planner.evaluator_from(uid(id, 0)).filter(|next| (next >> 16) as u16 == id) {
            self.planner.take_evaluator(next);
        }
        while let Some(next) = self.planner.action_from(uid(id, 0)).filter(|next| (next >> 16) as u16 == id) {
            self.planner.take_action(next);
        }
        self.things.borrow_mut().retain(|thing| thing.id != id);
        self.deeds.borrow_mut().retain(|deed| (deed.id >> 16) as u16 != id);
        if self.listening.get().is_some_and(|deed| (deed >> 16) as u16 == id) {
            self.listening.set(None);
            w.act(null_mut(), Ask::StopListening);
        }
    }

    // ---- what he wants ----

    fn want(&self, id: u16, property: HandProperty) {
        let mut target = State::default();
        target.add(Property { id: uid(id, property as u32), value: true });
        self.planner.set_target(Arc::new(target));
    }

    /// `set_goal`. `item`: the thing, if it is a weapon. `limits`: smallest and largest burst, shortest and longest pause.
    pub(super) fn set_goal(&self, action: u32, id: Option<u16>, item: Object, is_magazined: bool, limits: &[u32; 4], w: World) {
        let game = |what: Ask, _, _| -> u32 {
            match what {
                Ask::HasItem => id.is_some().into(),
                Ask::CannotStrap => (!item.is_null() && !w.is(item, Ask::CanStrap)).into(),
                _ => 0,
            }
        };
        let goal = id.zip(handler::goal(action, Game(&game)));
        let (of, property) = goal.unwrap_or((NOTHING, HandProperty::Idle));
        self.want(of, property);
        if let Some(id) = id.filter(|_| is_magazined) {
            self.change_bursts(id, item, limits, w);
        }
    }

    fn change_bursts(&self, id: u16, weapon: Object, limits: &[u32; 4], w: World) {
        let game = |what: Ask, a: u32, b: u32| -> u32 {
            match what {
                Ask::SetPause => self.set_pause(id, a),
                _ => return self.ask(weapon, what, a, b, w),
            }
            0
        };
        let mut bursts = self.bursts.get();
        handler::change_bursts(&mut bursts, limits, w.0.now, Game(&game));
        self.bursts.set(bursts);
    }

    fn set_pause(&self, id: u16, pause: u32) {
        for act in [HandAct::QueueWait1, HandAct::QueueWait2] {
            self.deed_of(id, act).inspect(|deed| deed.lasts.set(pause));
        }
    }

    pub(crate) fn set_aim_time(&self, id: u16, time: u32) {
        use HandAct::*;
        for act in [Aim1, Aim2, AimingReady1, AimingReady2, AimForceFull1, AimForceFull2] {
            self.deed_of(id, act).inspect(|deed| deed.lasts.set(time));
        }
    }

    pub(crate) fn aim_time(&self, id: u16) -> u32 {
        self.deed_of(id, HandAct::Aim1).map_or(0, |deed| deed.lasts.get())
    }

    // ---- what is so ----

    /// Answers what he knows himself of a thing, or of what is in the hands if there is none given. Not beside the thread of the
    /// NPCs.
    fn ask(&self, item: Object, what: Ask, a: u32, b: u32, w: World) -> u32 {
        // SAFETY: C++ promises that it is there
        let bag = unsafe { &*w.0.bag };
        let active = bag.in_use();
        let sought = if item.is_null() { active.item() } else { item };
        let held = self.held(sought);
        let is_in = |state: u32| held.is_some_and(|held| held.state() == state);
        let is_weapon_in = |state: u32| is_in(state) && held.is_some_and(|held| !held.weapon.is_null());
        match what {
            Ask::HasActive => active.is_there().into(),
            Ask::IsActive => (active.is_there() && active.item() == item).into(),
            Ask::SlotHas => {
                let there = held.map_or(Carried::NONE, |held| bag.thing_in(held.carried.own_slot()));
                if !there.is_there() { 0 } else { 1 + (there.item() != item) as u32 }
            }
            // He may have something else in his hands, such as a detector
            Ask::IsHudItem | Ask::IsHidden | Ask::IsShowing | Ask::IsPending => {
                let Some(held) = self.held(active.item()) else { return w.ask(null_mut(), what, a, b) };
                match what {
                    Ask::IsHidden => held.state() == state::HIDDEN,
                    Ask::IsShowing => held.state() == state::SHOWING,
                    Ask::IsPending => held.is_pending(),
                    _ => true,
                }
                .into()
            }
            Ask::IsFiring => is_weapon_in(state::FIRE).into(),
            Ask::IsReloading => is_weapon_in(state::RELOAD).into(),
            Ask::IsJammed => held.and_then(|held| held.weapon(|weapon| weapon.jammed)).unwrap_or(false).into(),
            Ask::IsBurstOver => held.and_then(|held| held.weapon(|weapon| weapon.stopped_after_queue)).unwrap_or(false).into(),
            Ask::BeginBurst => {
                if let Some(weapon) = held.map(|held| held.weapon).filter(|weapon| !weapon.is_null()) {
                    // SAFETY: see `Held`
                    unsafe { (*weapon).stopped_after_queue = false };
                }
                0
            }
            Ask::Ammo => held.and_then(|held| held.ammo(|ammo| ammo.loaded)).unwrap_or(0) as u32,
            Ask::MagazineSize => held.and_then(|held| held.ammo(|ammo| ammo.size)).unwrap_or(0) as u32,
            Ask::IsThrowing => is_in(MISSILE_THROW).into(),
            Ask::IsThrown => is_in(MISSILE_THROW_END).into(),
            _ => w.ask(item, what, a, b),
        }
    }

    pub(super) fn held(&self, item: Object) -> Option<Held> {
        self.things.borrow().iter().find(|thing| !item.is_null() && thing.item == item).and_then(|thing| thing.held)
    }

    fn is(&self, id: u32, w: World) -> bool {
        let Some(thing) = self.things.borrow().iter().find(|thing| thing.id == (id >> 16) as u16).copied() else { return false };
        let Some(&(property, truth)) = thing.facts.iter().find(|(property, _)| *property as u32 == id & 0xffff) else {
            return false;
        };
        match truth {
            Truth::Always(value) => value,
            Truth::Noted => self.has_noted(property),
            Truth::Rule(fact) => handler::is(
                fact,
                Game(&|what, a, b| if what == Ask::IsMagazined { thing.is_magazined.into() } else { self.ask(thing.item, what, a, b, w) }),
            ),
            Truth::HasAmmo => w.is(thing.item, Ask::AmmoWithBoxes),
            Truth::IsEmpty => self.ask(thing.item, Ask::Ammo, 0, 0, w) == 0,
            Truth::IsThrowing => self.ask(thing.item, Ask::IsThrowing, 0, 0, w) != 0,
            Truth::IsThrown => self.ask(thing.item, Ask::IsThrown, 0, 0, w) != 0,
        }
    }

    /// `weapon_strapped` and `weapon_unstrapped`: is this weapon where it is wanted, on the back or in the hands?
    pub(super) fn is_strapped(&self, wanted: bool, weapon: Object, w: World) -> bool {
        self.of_back(weapon, w, |game| handler::is_strapped(wanted, self.doing(), game))
    }

    /// `weapon_bones`: is what he has active on his back?
    pub(super) fn is_held_by_back(&self, weapon: Object, w: World) -> bool {
        self.of_back(weapon, w, handler::is_held_by_back)
    }

    fn of_back(&self, weapon: Object, w: World, rule: impl FnOnce(Game<Ask>) -> bool) -> bool {
        rule(Game(&|what, a, b| match what {
            Ask::IsWeapon => (!weapon.is_null()).into(),
            Ask::Property => (self.notes.load(Relaxed) >> a & 1) as u32,
            _ => w.ask(weapon, what, a, b),
        }))
    }

    /// `current_action_state_id`: a [`HandAct`]
    pub(super) fn doing(&self) -> u32 {
        self.planner.action.get() & 0xffff
    }

    pub(super) fn is_running(&self) -> bool {
        self.planner.is_running.get()
    }

    pub(super) fn steps_left(&self) -> usize {
        self.planner.plan_length()
    }

    // ---- the bones that hold a weapon ----

    pub(super) fn set_bones(&self, bones: [u16; 3]) {
        self.bones.iter().zip(bones).for_each(|(kept, bone)| kept.store(bone.into(), Relaxed));
        self.strap.store(u64::MAX, Relaxed);
    }

    pub(super) fn bones(&self) -> [i32; 3] {
        [0, 1, 2].map(|i| self.bones[i].load(Relaxed))
    }

    /// `find` tells them for the weapon with this number, if it is not the one of the last time.
    pub(super) fn strap_bones(&self, weapon: u16, find: impl FnOnce() -> [u16; 2]) -> [i32; 2] {
        let mut kept = self.strap.load(Relaxed);
        if kept >> 32 != weapon.into() {
            let [first, second] = find().map(u64::from);
            kept = u64::from(weapon) << 32 | first << 16 | second;
            self.strap.store(kept, Relaxed);
        }
        [kept >> 16, kept].map(|bone| i32::from(bone as u16))
    }

    /// `is_weapon_going_to_be_strapped`
    pub(crate) fn will_strap(&self, id: u16) -> bool {
        let property = Property { id: uid(id, HandProperty::IdleStrap as u32), value: true };
        self.planner.target.borrow().has(property)
    }

    // ---- what he does ----

    pub(super) fn update(&self, w: World) {
        let before = self.host.replace(w.0);
        // If the game threw something, C++ goes on with that
        let _ = self.planner.update();
        self.host.set(before);
    }

    fn carry_out(&self, deed: &Deed, stage: Stage, w: World) {
        if w.0.is_logged && stage != Stage::End {
            w.ask(deed.thing.item, Ask::LogAct, deed.act as u32, (stage == Stage::Go).into());
        }
        match stage {
            Stage::Begin => self.begin(deed, w),
            Stage::Go => self.go_on(deed, w),
            Stage::End => self.end(deed, w),
        }
    }

    fn begin(&self, deed: &Deed, w: World) {
        use HandAct::*;
        let item = deed.thing.item;
        deed.started.set(w.0.now);
        if !matches!(deed.act, Fire1 | Fire2 | FireNoReload | QueueWait1 | QueueWait2) {
            self.note(HandProperty::Aimed1, false);
            self.note(HandProperty::Aimed2, false);
        }
        match deed.act {
            Show => handler::begin_to_show(Game(&|what, a, b| self.ask(item, what, a, b, w))),
            Drop => w.act(item, Ask::Drop),
            Strapping | Strapping2Idle | Unstrapping | Unstrapping2Idle => self.strap(deed, Moment::Begin, w),
            Fire1 | Fire2 => handler::begin_to_fire(Game(&|what, a, b| self.ask(null_mut(), what, a, b, w))),
            FireNoReload => {
                handler::begin_to_fire(Game(&|what, a, b| self.ask(null_mut(), what, a, b, w)));
                deed.has_fired.set(self.ask(null_mut(), Ask::IsFiring, 0, 0, w) != 0);
            }
            Reload1 | Reload2 | ForceReload1 | ForceReload2 => {
                if w.0.has_endless_ammo {
                    handler::fill_box(Game(&|what, a, b| self.ask(item, what, a, b, w)));
                }
                w.act(null_mut(), Ask::Reload);
            }
            ThrowStart => {
                w.act(null_mut(), Ask::BeginThrow);
                let distance = f32::from_bits(w.number(null_mut(), Ask::ThrowDistance));
                let (delay, step) = (g_ai_grenade_throw_delay_base.get() as u32, g_ai_grenade_throw_delay_step.get() as u32);
                deed.lasts.set(handler::throw_delay(distance, delay, step));
            }
            _ => (),
        }
    }

    fn go_on(&self, deed: &Deed, w: World) {
        use HandAct::*;
        let active = |what, a, b| self.ask(null_mut(), what, a, b, w);
        match deed.act {
            Show => handler::show(Game(&|what, a, b| self.ask(deed.thing.item, what, a, b, w))),
            Hide => w.act(null_mut(), Ask::HideAll),
            Fire1 | Fire2 => handler::fire(Game(&active)),
            FireNoReload => {
                let mut has_fired = deed.has_fired.get();
                handler::fire_once(&mut has_fired, Game(&active));
                deed.has_fired.set(has_fired);
            }
            Reload1 | Reload2 | ForceReload1 | ForceReload2 => handler::reload(Game(&active)),
            QueueWait1 | QueueWait2 => self.wait_for_burst(deed, false, w),
            ThrowStart if deed.is_time_up(w.0.now) => w.act(null_mut(), Ask::EndThrow),
            _ => {
                if let Some(aimed) = deed.aims() {
                    if deed.is_time_up(w.0.now) {
                        self.note(aimed, true);
                    }
                    self.wait_for_burst(deed, false, w);
                }
            }
        }
    }

    fn end(&self, deed: &Deed, w: World) {
        use HandAct::*;
        match deed.act {
            Hide => handler::end_hiding(Game(&|what, a, b| self.ask(null_mut(), what, a, b, w))),
            Strapping | Strapping2Idle | Unstrapping | Unstrapping2Idle => self.strap(deed, Moment::End, w),
            Fire1 | Fire2 | FireNoReload => w.act(null_mut(), Ask::StopFire),
            QueueWait1 | QueueWait2 => self.wait_for_burst(deed, true, w),
            _ => (),
        }
    }

    fn wait_for_burst(&self, deed: &Deed, is_end: bool, w: World) {
        let game = |what: Ask, a: u32, b: u32| -> u32 {
            match what {
                Ask::IsMagazined => deed.thing.is_magazined.into(),
                Ask::IsTimeUp => deed.is_time_up(w.0.now).into(),
                _ => self.ask(deed.thing.item, what, a, b, w),
            }
        };
        handler::wait_for_burst(is_end, Game(&game));
    }

    fn strap(&self, deed: &Deed, moment: Moment, w: World) {
        let Some(what) = deed.straps() else { return };
        let mut is_listening = self.listening.get() == Some(deed.id);
        let game = |ask: Ask, a: u32, b: u32| -> u32 {
            match ask {
                Ask::SetProperty => {
                    self.note_number(a, b != 0);
                    0
                }
                // Before it listens, so that an animation that is over at once finds it listening
                Ask::ListenToAnimation => {
                    self.listening.set(Some(deed.id));
                    w.ask(null_mut(), ask, 0, 0)
                }
                Ask::StopListening => {
                    self.listening.set(None);
                    w.ask(null_mut(), ask, 0, 0)
                }
                _ => self.ask(null_mut(), ask, a, b, w),
            }
        };
        handler::strap(what, moment, &mut is_listening, Game(&game));
    }

    /// The animation is over that a deed has waited for.
    pub(super) fn on_animation_end(&self, w: World) {
        if let Some(deed) = self.listening.get().and_then(|id| self.deed(id)) {
            self.strap(&deed, Moment::AnimationEnd, w);
        }
    }
}

// ---- what the planner asks ----

/// Answers the planner, or -1 if the game threw something.
fn answer(me: Object, work: impl FnOnce(&Hands, World) -> i32) -> i32 {
    // SAFETY: `me` is the hands that own the planner, which only asks within `update`
    let (hands, w) = unsafe {
        let hands = &*me.cast::<Hands>();
        (hands, World::new(hands.host.get()))
    };
    let mut answer = -1;
    until_thrown(|| answer = work(hands, w));
    answer
}

extern "C" fn evaluate(me: Object, evaluator: Object) -> i32 {
    answer(me, |hands, w| hands.is(evaluator as usize as u32, w).into())
}

extern "C" fn carry_out(me: Object, action: Object, stage: Stage) -> i32 {
    answer(me, |hands, w| {
        if let Some(deed) = hands.deed(action as usize as u32) {
            hands.carry_out(&deed, stage, w);
        }
        0
    })
}

/// None of the deeds weighs itself.
extern "C" fn weight(_: Object, _: Object, _: *const *const State, _: *const *const State) -> i32 {
    1
}

extern "C" fn may_switch(_: Object, _: u32, _: u32) -> i32 {
    1
}

extern "C" fn tell(me: Object, news: News, id: u32) {
    answer(me, |hands, w| {
        // Without a plan the log hears of what he does.
        let doing = || hands.deed_from(hands.planner.action.get()).map_or(u32::MAX, |deed| deed.id);
        let id = if news == News::NoPlan { doing() } else { id };
        w.ask(null_mut(), Ask::Tell, id, news as u32) as i32
    });
}

/// Only for the rigs, but for `new` and `free`.
#[allow(clippy::missing_safety_doc)]
mod ffi {
    use super::*;

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($hands:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {
            $(
                $(#[$doc])*
                /// # Safety
                /// The hands must come from `xr_rs_stalker_hands_new` and not be freed yet, and what is pointed to must be
                /// valid for the call.
                #[no_mangle]
                pub unsafe extern "C" fn $name(hands: *const Hands $(, $arg: $type)*) $(-> $result)? {
                    let $hands = &*hands;
                    $body
                }
            )*
        };
    }

    #[no_mangle]
    pub extern "C" fn xr_rs_stalker_hands_new() -> *mut Hands {
        Box::into_raw(Hands::new())
    }

    entries! {
        fn xr_rs_stalker_hands_will_strap(h, id: u16) -> i32 { h.will_strap(id).into() }
        fn xr_rs_stalker_hands_set_aim_time(h, id: u16, time: u32) { h.set_aim_time(id, time) }
        fn xr_rs_stalker_hands_aim_time(h, id: u16) -> u32 { h.aim_time(id) }
        /// Only the rigs do that: he does this, whatever he had planned.
        fn xr_rs_stalker_hands_pretend(h, doing: u32) { h.planner.action.set(doing) }
        fn xr_rs_stalker_hands_plan_length(h) -> u32 { h.planner.plan_length() as u32 }
    }
}
