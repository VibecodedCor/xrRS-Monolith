//! Doors that NPCs open and close on their way: what a door does when one of them asks, where it swings,
//! which way it is in the way, who keeps it open or closed, and when they are past it. Rust owns the doors, what
//! each NPC does with them and the tree they are found with. Port of `src/xrGame/doors_door.cpp`,
//! `doors_actor.cpp`, `doors_manager.cpp` and the rules of `CPhysicObject::get_door_vectors`.
//!
//! A script is told to move a door, and may take doors away while it is told. So a door and an NPC stay in
//! memory as long as somebody still has them, and a door that is gone is passed over.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::scalar::min;
use crate::math::{Matrix, Vec2, Vec3, EPS, PI};
use crate::navigation::covers::Tree;
use crate::object::Object;
use crate::stalkers::parts::Parts;
use crate::scripts::listeners::Event;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, Ordering::{AcqRel, Acquire, Release}};

/// How long a door is, and how long it takes to open
const LENGTH: f32 = 1.1;
const TIME_TO_OPEN: f32 = 1.4;

/// `doors::door_state`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Open,
    Closed,
}

/// How a door is, how it was before anybody asked, and how it should be
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rules {
    now: State,
    before: State,
    target: State,
}

/// What happens to the one who asked
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Answer {
    /// Is one of those who keep the door as it is from now on, or no longer
    joins: bool,
    leaves: bool,
    /// The game has to move the door.
    moves: bool,
}

impl Rules {
    fn must_move(&self) -> bool {
        self.now != self.target
    }

    /// `change_state`: `keepers` hold the door in its target state, `known` says that the one who asks is
    /// among them.
    fn ask(&mut self, wanted: State, keepers: usize, known: bool) -> Answer {
        if keepers == 0 {
            self.target = wanted;
            return Answer { joins: true, moves: self.must_move(), ..Default::default() };
        }
        if self.target == wanted {
            return Answer { joins: true, ..Default::default() };
        }
        let mut answer = Answer { leaves: known, ..Default::default() };
        if keepers == known as usize && self.before == wanted {
            // The last one is through, so it goes back to how it was.
            self.target = self.before;
            answer.moves = self.must_move();
        }
        answer
    }

    /// `on_change_state`: it has got there. True if it has to move on.
    fn arrived(&mut self, state: State, keepers: usize) -> bool {
        self.now = state;
        if keepers == 0 {
            self.before = state;
            return false;
        }
        self.must_move()
    }

    /// Cannot be brought into this state, because it is locked in the other one
    fn is_locked(&self, state: State, locked: bool) -> bool {
        self.now != state && locked
    }

    /// Others want it the other way.
    fn is_blocked(&self, state: State, keepers: usize) -> bool {
        keepers != 0 && self.target != state
    }
}

/// `CPhysicObject::get_door_vectors`: which way the door of an object points when closed and when open, in
/// the world. `body` is the object, `bone` the door in it, `along` and `middle` are the box of the door,
/// `limits` how far the joint turns. None if it is no door because it turns all the way round.
pub(crate) fn directions(body: &Matrix, bone: &Matrix, along: Vec3, middle: Vec3, limits: Vec2) -> Option<(Vec3, Vec3)> {
    let place = body.mul_43(bone);
    let to_middle = place.transform_tiny(middle).sub(place.c);
    // Away from the hinge
    let along = if place.transform_dir(along).dot(to_middle) < 0.0 { along.neg() } else { along };
    if PI - limits.y < EPS && PI + limits.x < EPS {
        return None;
    }
    let turned = |angle: f32| place.transform_dir(Matrix::rotate_y(-angle).transform_dir(along));
    Some((turned(limits.y), turned(limits.x)))
}

/// `door::door`: such a direction as the door itself keeps it, as long as the door
fn as_kept(body: &Matrix, direction: Vec3) -> Vec3 {
    body.invert().transform_dir(direction).mul(LENGTH)
}

/// `update_doors`: what an NPC needs from a door, by how far on their way it is in the way when open and when
/// closed. Negative is not at all.
fn wanted(open: f32, closed: f32) -> Option<State> {
    match (open >= 0.0, closed < 0.0) {
        (true, true) => Some(State::Closed),
        (true, false) if closed >= 0.0 && open < closed => Some(State::Open),
        (true, false) => Some(State::Closed),
        (false, true) => None,
        (false, false) => Some(State::Open),
    }
}

/// The third side of the way a door swings: from the end of the closed door to the end of the open one
fn swing(body: &Matrix, open: Vec3, closed: Vec3) -> (Matrix, Vec3) {
    let mut from = *body;
    from.c = body.transform_tiny(closed);
    (from, open.sub(closed))
}

/// `add_new_door`: whether the NPC gets to a side of the swing before the door is through. -1 is never.
fn is_close(open: f32, closed: f32, between: f32, danger: f32) -> bool {
    let way = |side: f32| if side == -1.0 { f32::MAX } else { side };
    !(min(way(between), min(way(open), way(closed))) > danger)
}

/// How far an NPC of this speed gets while a door opens
fn way_while_opening(speed: f32) -> f32 {
    speed * TIME_TO_OPEN
}

/// How far they look for doors
fn reach(speed: f32) -> f32 {
    way_while_opening(speed) + LENGTH
}

/// `XrRsDoorGame`: what is asked of the game. `door` is a `CPhysicObject`, `npc` a `CAI_Stalker`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Game {
    /// Where a door is now
    matrix: unsafe extern "C" fn(door: *mut c_void) -> *const Matrix,
    /// NPCs see it only while it is one of these doors.
    show: unsafe extern "C" fn(door: *mut c_void, seen: bool),
    /// Tells the script that `npc`, or nobody, uses the door.
    use_it: unsafe extern "C-unwind" fn(door: *mut c_void, npc: *mut c_void),
    place: unsafe extern "C" fn(npc: *mut c_void) -> *const Vec3,
    /// How far on the way of an NPC this side of a door is, -1 if it is not in the way
    through: unsafe extern "C" fn(npc: *mut c_void, from: *const Matrix, side: *const Vec3, max: f32) -> f32,
}

/// `doors::door`. C++ has its address.
#[repr(C)]
pub struct Door {
    open: Vec3,
    closed: Vec3,
    rules: Cell<Rules>,
    locked: Cell<bool>,
    gone: Cell<bool>,
    /// Where it was when it was put into the tree
    place: Vec3,
    object: *mut c_void,
    game: &'static Game,
    /// `m_initiators`: those who keep it in its target state
    keepers: RefCell<Vec<Rc<Npc>>>,
}

/// `doors::actor`: an NPC, with the doors they keep open and closed, by `State`
pub struct Npc {
    object: *mut c_void,
    game: &'static Game,
    kept: [RefCell<Vec<Rc<Door>>>; 2],
}

/// `doors::manager`
pub struct Doors {
    tree: Tree,
    game: &'static Game,
}

/// `erase_fast`: the last one takes the place.
fn forget_one<T>(list: &RefCell<Vec<Rc<T>>>, one: &Rc<T>) -> bool {
    let mut list = list.borrow_mut();
    let found = list.iter().position(|x| Rc::ptr_eq(x, one));
    if let Some(i) = found {
        list.swap_remove(i);
    }
    found.is_some()
}

fn other(state: State) -> State {
    match state {
        State::Open => State::Closed,
        State::Closed => State::Open,
    }
}

impl Door {
    fn matrix(&self) -> Matrix {
        unsafe { *(self.game.matrix)(self.object) }
    }

    fn is_locked_for(&self, state: State) -> bool {
        self.rules.get().is_locked(state, self.locked.get())
    }

    fn is_blocked_for(&self, state: State) -> bool {
        self.rules.get().is_blocked(state, self.keepers.borrow().len())
    }

    /// `change_state`: an NPC wants it this way. The script may be told, so no list may be borrowed.
    fn ask(&self, npc: &Rc<Npc>, wanted: State) {
        let answer = {
            let mut keepers = self.keepers.borrow_mut();
            let found = keepers.iter().position(|k| Rc::ptr_eq(k, npc));
            let mut rules = self.rules.get();
            let answer = rules.ask(wanted, keepers.len(), found.is_some());
            self.rules.set(rules);
            if answer.joins {
                keepers.push(npc.clone());
            }
            if let Some(found) = found.filter(|_| answer.leaves) {
                keepers.swap_remove(found);
            }
            answer
        };
        if answer.moves {
            unsafe { (self.game.use_it)(self.object, npc.object) }
        }
    }

    /// `on_change_state`
    fn arrived(&self, state: State) {
        let mut rules = self.rules.get();
        let moves = rules.arrived(state, self.keepers.borrow().len());
        self.rules.set(rules);
        if moves {
            unsafe { (self.game.use_it)(self.object, null_mut()) }
        }
    }
}

impl Npc {
    fn through(&self, from: &Matrix, side: &Vec3, max: f32) -> f32 {
        unsafe { (self.game.through)(self.object, from, side, max) }
    }

    /// `passed_doors_predicate`, without telling the door. Looks no further than the first side that is in the way.
    fn is_past(&self, door: &Door, back: State, danger: f32) -> bool {
        if door.is_locked_for(back) {
            return false;
        }
        let body = door.matrix();
        if self.through(&body, &door.open, danger) != -1.0 || self.through(&body, &door.closed, danger) != -1.0 {
            return false;
        }
        let (from, way) = swing(&body, door.open, door.closed);
        self.through(&from, &way, danger) == -1.0
    }

    /// `add_new_door`: whether they can go on. A door that they get to too soon goes to `new`.
    fn meets(self: &Rc<Self>, door: &Rc<Door>, state: State, speed: f32, new: &mut Vec<Rc<Door>>) -> bool {
        if door.is_locked_for(state) {
            return false;
        }
        if door.is_blocked_for(state) {
            // Perhaps by themselves, who wanted it the other way before
            if !forget_one(&self.kept[other(state) as usize], door) {
                return false;
            }
            door.ask(self, state);
            if door.gone.get() {
                return true;
            }
            if door.is_blocked_for(state) {
                return false;
            }
        }
        if self.kept[state as usize].borrow().iter().any(|d| Rc::ptr_eq(d, door)) {
            return true;
        }
        let danger = way_while_opening(speed);
        let body = door.matrix();
        let open = self.through(&body, &door.open, danger);
        let closed = self.through(&body, &door.closed, danger);
        let (from, way) = swing(&body, door.open, door.closed);
        if is_close(open, closed, self.through(&from, &way, danger), danger) {
            new.push(door.clone());
        }
        true
    }

    /// `process_doors`: lets go of the doors they are past, and asks for the new ones.
    fn keep(self: &Rc<Self>, state: State, speed: f32, new: Vec<Rc<Door>>) {
        let danger = way_while_opening(speed);
        let kept = &self.kept[state as usize];
        let mut i = 0;
        loop {
            let Some(door) = kept.borrow().get(i).cloned() else { break };
            if door.gone.get() {
                kept.borrow_mut().remove(i);
            } else if self.is_past(&door, other(state), danger) {
                // Before the script is told, which may change the list
                kept.borrow_mut().remove(i);
                door.ask(self, other(state));
            } else {
                i += 1;
            }
        }
        for door in &new {
            if !door.gone.get() {
                door.ask(self, state);
            }
        }
        // In order of the objects. New ones come as they were met.
        let mut kept = kept.borrow_mut();
        let old = core::mem::take(&mut *kept);
        let (mut old, mut new) = (old.into_iter().peekable(), new.into_iter().filter(|d| !d.gone.get()).peekable());
        while let (Some(a), Some(b)) = (old.peek(), new.peek()) {
            let next = if (b.object as usize) < a.object as usize { new.next() } else { old.next() };
            kept.extend(next);
        }
        kept.extend(old);
        kept.extend(new);
    }

    /// `update_doors`: false if they have to wait for a door.
    fn update(self: &Rc<Self>, doors: &[Rc<Door>], speed: f32) -> bool {
        let ahead = reach(speed);
        let mut new = [Vec::new(), Vec::new()];
        for door in doors.iter() {
            if door.gone.get() {
                continue;
            }
            let body = door.matrix();
            let open = self.through(&body, &door.open, ahead);
            let closed = self.through(&body, &door.closed, ahead);
            if let Some(state) = wanted(open, closed) {
                if !self.meets(door, state, speed, &mut new[state as usize]) {
                    return false;
                }
            }
        }
        let [to_open, to_close] = new;
        self.keep(State::Open, speed, to_open);
        self.keep(State::Closed, speed, to_close);
        true
    }

    /// `~actor`: lets go of all doors.
    fn leave(self: &Rc<Self>) {
        for state in [State::Open, State::Closed] {
            loop {
                let mut kept = self.kept[state as usize].borrow_mut();
                if kept.is_empty() {
                    break;
                }
                let door = kept.remove(0);
                drop(kept);
                if !door.gone.get() {
                    door.ask(self, other(state));
                }
            }
        }
    }
}

impl Doors {
    /// The doors up to `radius` from a place on the map
    fn around(&self, place: Vec3, radius: f32) -> Vec<Rc<Door>> {
        let mut found = Vec::new();
        self.tree.around(place, radius, &mut found);
        // The tree has the addresses that [`Doors::open`] gave, until they are taken out.
        let shared = |address: usize| unsafe {
            let door = address as *const Door;
            Rc::increment_strong_count(door);
            Rc::from_raw(door)
        };
        found.into_iter().map(shared).collect()
    }
}

impl Doors {
    fn new(game: &'static Game, min: &Vec3, max: &Vec3) -> *mut Doors {
        Box::into_raw(Box::new(Doors { tree: Tree::new(*min, *max, 2.0), game }))
    }

    /// `register_door`. `object` stays until the door is taken away.
    unsafe fn open(&mut self, object: *mut c_void, closed: &Vec3, open: &Vec3) -> *const Door {
        let game = self.game;
        let body = *(game.matrix)(object);
        let door = Rc::into_raw(Rc::new(Door {
            open: as_kept(&body, *open),
            closed: as_kept(&body, *closed),
            rules: Cell::new(Rules { now: State::Open, before: State::Open, target: State::Open }),
            locked: Cell::new(false),
            gone: Cell::new(false),
            place: body.c,
            object,
            game,
            keepers: RefCell::default(),
        }));
        (game.show)(object, true);
        self.tree.insert(door as usize, body.c);
        door
    }

    /// `unregister_door`. `door` came from [`Doors::open`] and is not used any more. Its level may be gone.
    unsafe fn close(this: *mut Doors, door: *const Door) {
        let door = Rc::from_raw(door);
        if let Some(doors) = this.as_mut() {
            doors.tree.remove(Rc::as_ptr(&door) as usize, door.place);
        }
        door.gone.set(true);
        (door.game.show)(door.object, false);
        for npc in door.keepers.take() {
            for kept in &npc.kept {
                forget_one(kept, &door);
            }
        }
    }
}

/// `actualize_doors_state`: opens and closes doors on the way of an NPC. False if they have to wait for one. `doors`: null without any
unsafe fn goes_on(doors: *const Doors, npc: *const Npc, speed: f32) -> bool {
    let npc = {
        Rc::increment_strong_count(npc);
        Rc::from_raw(npc)
    };
    let near = doors.as_ref().map_or_else(Vec::new, |doors| doors.around(*(npc.game.place)(npc.object), reach(speed)));
    if near.is_empty() && npc.kept.iter().all(|k| k.borrow().is_empty()) {
        return true;
    }
    npc.update(&near, speed)
}

// ---- those of the level that is played ----

/// Null before a script has made the first one
static DOORS: AtomicPtr<Doors> = AtomicPtr::new(null_mut());

/// Both are objects of the game.
static GAME: Game = {
    unsafe fn object(at: *mut c_void) -> Object {
        Object::new(at).expect("a door and an NPC are there")
    }
    unsafe extern "C" fn matrix(door: *mut c_void) -> *const Matrix {
        &raw const (*object(door).form()).place
    }
    unsafe extern "C" fn show(door: *mut c_void, seen: bool) {
        object(door).show_to_ai(seen);
    }
    unsafe extern "C-unwind" fn use_it(door: *mut c_void, npc: *mut c_void) {
        object(door).call_back_with_me(Event::Use, Object::new(npc));
    }
    unsafe extern "C" fn place(npc: *mut c_void) -> *const Vec3 {
        &raw const (*object(npc).form()).place.c
    }
    unsafe extern "C" fn through(npc: *mut c_void, from: *const Matrix, side: *const Vec3, max: f32) -> f32 {
        Parts::of(object(npc)).map_or(-1.0, |him| him.way_through(&*from, *side, max))
    }
    Game { matrix, show, use_it, place, through }
};

/// A script makes a door of an object. None if it is nothing that can be one
///
/// # Safety
/// It is given back with [`forget`] before the object goes. This is for the thread of the scripts, as for all below.
pub(crate) unsafe fn make(object: Object) -> Option<*const Door> {
    let (closed, open) = crate::solids::loose::door_of(object)?;
    if DOORS.load(Acquire).is_null() {
        let (min, max) = crate::navigation::here::level(|level, _| (level.header.min, level.header.max))?;
        DOORS.store(Doors::new(&GAME, &min, &max), Release);
    }
    Some((*DOORS.load(Acquire)).open(object.address(), &closed, &open))
}

/// It is no door any more. Null is none.
pub(crate) unsafe fn forget(door: *const Door) {
    if !door.is_null() {
        Doors::close(DOORS.load(Acquire), door);
    }
}

/// The level goes.
pub(crate) fn leave() {
    let doors = DOORS.swap(null_mut(), AcqRel);
    if !doors.is_null() {
        // SAFETY: it was made here, and nobody has it any more.
        drop(unsafe { Box::from_raw(doors) });
    }
}

impl Door {
    /// The script says that the door has got there.
    ///
    /// # Safety
    /// It is one from [`make`].
    pub(crate) unsafe fn is_there(door: *const Door, state: State) {
        // The script may take it away.
        Rc::increment_strong_count(door);
        Rc::from_raw(door).arrived(state);
    }

    /// While it is locked, NPCs leave it as it is.
    pub(crate) fn lock(&self, on: bool) {
        self.locked.set(on);
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.is_locked_for(State::Open) || self.is_locked_for(State::Closed)
    }

    /// An NPC keeps it as it is.
    pub(crate) fn is_blocked(&self) -> bool {
        self.is_blocked_for(State::Open) || self.is_blocked_for(State::Closed)
    }
}

// ---- a stalker who comes along ----

/// The doors that one stalker opens and keeps so. Scripts hear of it when he goes.
#[derive(Clone, Copy)]
pub(crate) struct Keeper(*const Npc);

impl Keeper {
    pub(crate) fn new(him: Object) -> Self {
        Keeper(Rc::into_raw(Rc::new(Npc { object: him.address(), game: &GAME, kept: Default::default() })))
    }

    /// False if he has to wait for a door
    ///
    /// # Safety
    /// He is there, and this is the thread of the scripts.
    pub(crate) unsafe fn goes_on(&self, speed: f32) -> bool {
        goes_on(DOORS.load(Acquire), self.0, speed)
    }

    /// He opens none any more.
    ///
    /// # Safety
    /// As above, and this is not used any more.
    pub(crate) unsafe fn leaves(self) {
        Rc::from_raw(self.0).leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr::null;
    use State::*;

    const CLOSED: Rules = Rules { now: Closed, before: Closed, target: Closed };

    #[test]
    fn opens_for_the_first_and_closes_after_the_last() {
        let mut door = CLOSED;
        assert_eq!(door.ask(Open, 0, false), Answer { joins: true, moves: true, leaves: false });
        assert!(!door.arrived(Open, 1));
        assert_eq!(door.ask(Open, 1, false), Answer { joins: true, ..Default::default() });
        assert!(door.is_blocked(Closed, 2) && !door.is_blocked(Open, 2) && !door.is_blocked(Closed, 0));
        assert_eq!(door.ask(Closed, 2, true), Answer { leaves: true, ..Default::default() });
        assert_eq!(door.ask(Closed, 1, true), Answer { leaves: true, moves: true, joins: false });
        assert!(!door.arrived(Closed, 0));
        assert_eq!(door, CLOSED);
    }

    #[test]
    fn stays_as_it_was_found() {
        let mut door = Rules { now: Open, before: Open, target: Open };
        assert!(!door.ask(Open, 0, false).moves);
        assert_eq!(door.ask(Closed, 1, true), Answer { leaves: true, ..Default::default() });
        assert_eq!(door.target, Open);
    }

    #[test]
    fn locked_only_against_the_other_state() {
        assert!(CLOSED.is_locked(Open, true) && !CLOSED.is_locked(Closed, true) && !CLOSED.is_locked(Open, false));
    }

    #[test]
    fn goes_by_what_is_in_the_way_first() {
        assert_eq!(wanted(1.0, 2.0), Some(Open));
        assert_eq!(wanted(2.0, 1.0), Some(Closed));
        assert_eq!(wanted(2.0, -1.0), Some(Closed));
        assert_eq!(wanted(-1.0, 1.0), Some(Open));
        assert_eq!(wanted(-1.0, -1.0), None);
    }

    #[test]
    fn swings_by_the_limits_of_the_joint() {
        let along = Vec3::new(1.0, 0.0, 0.0);
        let find = |along, limits| directions(&Matrix::IDENTITY, &Matrix::IDENTITY, along, Vec3::new(0.5, 0.0, 0.0), limits);
        let (closed, open) = find(along, Vec2::new(-crate::math::PI_DIV_2, 0.0)).unwrap();
        assert_eq!(closed, along);
        assert!(open.x.abs() < EPS && open.z.abs() > 0.999);
        assert_eq!(find(along.neg(), Vec2::new(-1.0, 0.0)), find(along, Vec2::new(-1.0, 0.0)));
        assert!(find(along, Vec2::new(-PI, PI)).is_none());
    }

    #[test]
    fn close_if_any_side_is() {
        assert!(is_close(-1.0, 5.0, 1.0, 2.0));
        assert!(!is_close(-1.0, 5.0, 3.0, 2.0));
        assert!(!is_close(-1.0, -1.0, -1.0, 2.0));
    }

    /// A game with two doors, and a script that takes the other one away as soon as one is used
    struct World {
        matrix: Matrix,
        place: Vec3,
        doors: *mut Doors,
        one: *const Door,
        other: *const Door,
        in_the_way: f32,
        used: u32,
    }
    static WORLD: Game = {
        unsafe extern "C" fn matrix(w: *mut c_void) -> *const Matrix {
            unsafe { &raw const (*w.cast::<World>()).matrix }
        }
        unsafe extern "C" fn show(_: *mut c_void, _: bool) {}
        unsafe extern "C-unwind" fn use_it(w: *mut c_void, _: *mut c_void) {
            let w = w.cast::<World>();
            unsafe {
                (*w).used += 1;
                for door in [&raw mut (*w).one, &raw mut (*w).other] {
                    let gone = core::mem::replace(&mut *door, null());
                    if !gone.is_null() {
                        Doors::close((*w).doors, gone);
                    }
                }
            }
        }
        unsafe extern "C" fn place(w: *mut c_void) -> *const Vec3 {
            unsafe { &raw const (*w.cast::<World>()).place }
        }
        unsafe extern "C" fn through(w: *mut c_void, _: *const Matrix, side: *const Vec3, _: f32) -> f32 {
            // Only the closed side
            unsafe {
                if (*side).x > 0.5 {
                    (*w.cast::<World>()).in_the_way
                } else {
                    -1.0
                }
            }
        }
        Game { matrix, show, use_it, place, through }
    };

    #[test]
    fn a_script_may_take_doors_away_while_it_is_told() {
        let (min, max) = (Vec3::new(-9.0, -9.0, -9.0), Vec3::new(9.0, 9.0, 9.0));
        let zero = Vec3::new(0.0, 0.0, 0.0);
        let mut w = World {
            matrix: Matrix::IDENTITY,
            place: zero,
            doors: Doors::new(&WORLD, &min, &max),
            one: null(),
            other: null(),
            in_the_way: 0.1,
            used: 0,
        };
        let w = &raw mut w;
        unsafe {
            let (closed, open) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
            (*w).one = (*(*w).doors).open(w.cast(), &closed, &open);
            (*w).other = (*(*w).doors).open(w.cast(), &closed, &open);
            (*(*w).one).arrived(Closed);
            (*(*w).other).arrived(Closed);
            let npc = Rc::into_raw(Rc::new(Npc { object: w.cast(), game: &WORLD, kept: Default::default() }));
            assert!(goes_on((*w).doors, npc, 1.0));
            assert_eq!((*w).used, 1);
            assert!((*npc).kept.iter().all(|k| k.borrow().is_empty()));
            assert!(goes_on((*w).doors, npc, 1.0));
            Keeper(npc).leaves();
            drop(Box::from_raw((*w).doors));
        }
    }

    #[test]
    fn strangers_do_not_let_go() {
        let mut door = Rules { now: Open, before: Closed, target: Open };
        assert_eq!(door.ask(Closed, 1, false), Answer::default());
    }
}
