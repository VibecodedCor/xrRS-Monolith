//! The things that a burer, a poltergeist or an anomaly holds in the air: `CTelekinesis` and `CTelekineticObject`

use super::is_over;
use crate::math::scalar::clamp;
use crate::math::Vec3;
use crate::object::Object;
use crate::physics::hands::{self, Shell};
use crate::rules::{questions, Game};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null;

/// `ETelekineticState`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // C++ sets it, too
pub enum State {
    Free,
    Rises,
    Hovers,
    Flies,
}

/// `SLiftedThing`: the first members of `CTelekineticObject`
#[repr(C)]
pub struct Thing {
    /// `CPhysicsShellHolder`, or null when it is gone
    pub(crate) who: Cell<*const c_void>,
    state: Cell<State>,
    /// It is held as high as that.
    pub(crate) height: Cell<f32>,
    pub(crate) strength: Cell<f32>,
    /// When all of that began
    pub(crate) raised: Cell<u32>,
    held: Cell<u32>,
    thrown: Cell<u32>,
    /// How long it is held
    hold: Cell<u32>,
    /// While it rises
    turns: Cell<bool>,
    /// An anomaly knows by itself when it has risen.
    waits_for_anomaly: Cell<bool>,
}

/// `SLifting`: C++ reads what comes before `list`.
#[repr(C)]
pub struct Lifting {
    things: Cell<*const *const Thing>,
    count: Cell<u32>,
    /// Even if there is nothing that it could lift. While it is not, the list is empty.
    is_on: Cell<bool>,
    list: RefCell<Vec<*const Thing>>,
}

questions! {
    /// `ELiftedAsk`: about the thing with that number in the list
    pub enum LiftedAsk {
        /// Where it is (float)
        Height,
        Turn,
        Release,
        Raise,
        Hold,
        Throw,
        Wake,
        /// It is not in the world any more, or has no body.
        IsGone,
        Delete,
        /// There is nothing to hold any more.
        Rest,
    }
}

pub(super) type Host<'a> = Game<'a, LiftedAsk>;

impl Thing {
    /// What waits until an anomaly says that it has risen
    pub(super) fn new(who: Object, height: f32, strength: f32, hold: u32, turns: bool, waits_for_anomaly: bool) -> Thing {
        Thing {
            who: Cell::new(who.address()),
            state: State::Free.into(),
            height: height.into(),
            strength: strength.into(),
            raised: 0.into(),
            held: 0.into(),
            thrown: 0.into(),
            hold: hold.into(),
            turns: turns.into(),
            waits_for_anomaly: waits_for_anomaly.into(),
        }
    }

    pub(crate) fn object(&self) -> Option<Object> {
        Object::new(self.who.get().cast_mut())
    }

    /// `is_solid`: its body, if that is in the world
    pub(crate) fn solid(&self) -> Option<Shell> {
        self.object()?.body().filter(|&body| unsafe { hands::is_active(body) })
    }

    fn is_up(&self) -> bool {
        matches!(self.state.get(), State::Rises | State::Hovers)
    }

    /// `switch_state`
    pub(crate) fn enter(&self, state: State, now: u32) {
        match state {
            State::Rises => self.raised.set(now),
            State::Hovers => self.held.set(now),
            State::Flies => self.thrown.set(now),
            State::Free => {}
        }
        self.state.set(state);
    }

    /// `update_state` of the thing `i`
    fn update(&self, i: u32, now: u32, game: Host) {
        const RISES_FOR: u32 = 5000;
        const FLIES_FOR: u32 = 3000;
        let is_over = |since: &Cell<u32>, time| is_over(since.get(), time, now);
        match self.state.get() {
            State::Rises if self.waits_for_anomaly.get() => {}
            State::Rises if self.who.get().is_null() || game.float_of(LiftedAsk::Height, i, 0) > self.height.get() || is_over(&self.raised, RISES_FOR) => {
                self.enter(State::Hovers, now)
            }
            State::Rises if self.turns.get() => game.act(LiftedAsk::Turn, i),
            State::Hovers if is_over(&self.held, self.hold.get()) => game.act(LiftedAsk::Release, i),
            State::Flies if is_over(&self.thrown, FLIES_FOR) => game.act(LiftedAsk::Release, i),
            _ => {}
        }
    }
}

impl Lifting {
    pub(super) fn new() -> Lifting {
        Lifting { things: null::<*const Thing>().into(), count: 0.into(), is_on: false.into(), list: RefCell::default() }
    }

    /// Even if there is nothing that it could lift
    pub(super) fn begin(&self) {
        self.is_on.set(true);
    }

    /// `thing` lives until the host is told to delete it.
    pub(super) fn add(&self, thing: *const Thing) {
        self.change(|list| list.push(thing));
    }

    /// The first one in the air
    pub(super) fn first(&self) -> Option<u32> {
        self.find(Thing::is_up)
    }

    pub(super) fn find_who(&self, who: *const c_void) -> Option<u32> {
        self.find(|thing| thing.who.get() == who)
    }

    pub(in crate::mutants) fn is_on(&self) -> bool {
        self.is_on.get()
    }

    /// `get_objects_count`: without those that fly
    pub(in crate::mutants) fn in_the_air(&self) -> u32 {
        (0..self.count.get()).filter(|&i| self.thing(i).is_some_and(Thing::is_up)).count() as u32
    }

    /// The thing with that number, or null if there is none
    pub(in crate::mutants) fn who(&self, i: u32) -> *const c_void {
        self.thing(i).map_or(null(), |thing| thing.who.get())
    }

    /// If it is as high as it shall be
    pub(in crate::mutants) fn hovers_since(&self, i: u32) -> Option<u32> {
        self.thing(i).filter(|thing| thing.state.get() == State::Hovers).map(|thing| thing.held.get())
    }

    pub(super) fn thing(&self, i: u32) -> Option<&Thing> {
        // SAFETY: whoever made it deletes a thing only when it is told to, and then it leaves the list.
        self.list.borrow().get(i as usize).map(|&thing| unsafe { &*thing })
    }

    fn change<T>(&self, how: impl FnOnce(&mut Vec<*const Thing>) -> T) -> T {
        let mut list = self.list.borrow_mut();
        let result = how(&mut list);
        self.things.set(list.as_ptr());
        self.count.set(list.len() as u32);
        result
    }

    /// The list can change whenever something is done to one of them.
    pub(super) fn each(&self, mut f: impl FnMut(u32, &Thing)) {
        let mut i = 0;
        while let Some(thing) = self.thing(i) {
            f(i, thing);
            i += 1;
        }
    }

    fn find(&self, is_it: impl Fn(&Thing) -> bool) -> Option<u32> {
        (0..self.count.get()).find(|&i| self.thing(i).is_some_and(&is_it))
    }

    /// `remove_object`: the last one of the list takes its place.
    pub(super) fn remove(&self, i: u32, game: Host) {
        game.act(LiftedAsk::Delete, i);
        self.change(|list| list.swap_remove(i as usize));
        if self.count.get() == 0 {
            game.act(LiftedAsk::Rest, 0);
            self.is_on.set(false);
        }
    }

    /// `deactivate`, and `clear_deactivate`, which leaves them to themselves
    pub(super) fn end(&self, releases: bool, game: Host) {
        self.is_on.set(false);
        self.each(|i, _| {
            if releases {
                game.act(LiftedAsk::Release, i);
            }
            game.act(LiftedAsk::Delete, i);
        });
        self.change(Vec::clear);
        game.act(LiftedAsk::Rest, 0);
    }

    /// `schedule_update`: what takes the place of a removed one waits until the next time.
    pub(super) fn update(&self, now: u32, game: Host) {
        self.each(|i, thing| {
            thing.update(i, now, game);
            if thing.state.get() == State::Free {
                self.remove(i, game);
            }
        });
    }

    /// `PhDataUpdate`: in every step of the physics
    pub(super) fn advance(&self, game: Host) {
        self.each(|i, thing| match thing.state.get() {
            State::Rises => game.act(LiftedAsk::Raise, i),
            State::Hovers => game.act(LiftedAsk::Hold, i),
            _ => {}
        });
    }

    /// `PhTune`: before every step of the physics. What is gone is not deleted, as it never was.
    pub(super) fn prepare(&self, game: Host) {
        let mut stays: Vec<bool> = Vec::new();
        self.each(|i, thing| stays.push(!thing.who.get().is_null() && !game.of(LiftedAsk::IsGone, i)));
        if stays.contains(&false) {
            let mut stays = stays.into_iter();
            self.change(|list| list.retain(|_| stays.next().unwrap_or(true)));
        }
        self.each(|i, thing| {
            if thing.is_up() {
                game.act(LiftedAsk::Wake, i);
            }
        });
    }
}

// ---- how a thing moves -------------------------------------------------------------------

/// `CTelekineticObject::raise`. A body has many elements and would fly too high.
pub(super) fn lift(elements: u32, strength: f32, with_corpses: bool) -> Vec3 {
    let size = elements as f32;
    let size = if with_corpses { clamp(size, 1.0, 3.0) } else { size };
    Vec3::new(0.0, 1.0, 0.0).mul(size * size * strength)
}

/// `CTelekineticObject::keep`: a bit over its height, where it goes anywhere
pub(super) fn hold(at: f32, height: f32, anywhere: impl FnOnce() -> Vec3) -> Vec3 {
    const HIGHER: f32 = 0.6;
    let dir = if at > height + HIGHER {
        Vec3::new(0.0, -1.0, 0.0)
    } else if at < height + HIGHER {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        anywhere().normalize_safe()
    };
    dir.mul(5.0)
}

/// `SThrow`
#[repr(C)]
pub struct Throw {
    dir: Vec3,
    /// For each of its elements
    impulse: f32,
}

// ---- C interface: a rig with the C++ of before ---------------------------------

/// `ELiftedDeed`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Deed {
    /// The thing with that number, which is released already
    Remove,
    ReleaseAll,
    LeaveAll,
    ThrowAll,
    Update,
    Advance,
    Prepare,
}

