//! Somebody whom scripts can give orders to: people, monsters, the trader, cars. He has the orders one after the other, follows the first
//! until it is over, and tells scripts what he has done. Before: `script_entity.cpp` (`CScriptEntity`).
//!
//! Stalkers, monsters and cars follow some parts of an order in their own way: [`Nature::follows`](crate::common_npc::Nature::follows). All
//! that is not special ends in [`Ordered::follow`].
//!
//! Scripts hear of the end of each part, and may give or take orders while they do. So nothing here is borrowed while a script runs,
//! and an order that goes away stays in memory until nobody is at work with it.

use super::bind::offer::New;
use super::engine::engine;
use super::listeners::Event;
use super::names::Name;
use super::orders::Order;
use crate::cars::Car;
use crate::graphics::hands::{self as models, Blend, PlayCallback};
use crate::graphics::skeleton::body::Body;
use crate::common_npc::Npc;
use crate::handles::{Sound, LOOPED, ONCE};
use crate::math::{Matrix, Vec3};
use crate::navigation::{here, journey::Goal, level_graph::v2d, movement, patrol_ffi};
use crate::rules::orders::{attach, goal, may_control};
use crate::object::{Kind, Object};
use crate::watched::Watched;
use core::cell::{Cell, RefCell};
use core::ffi::CStr;
use core::ptr::null_mut;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::{Acquire, Relaxed, Release}};

/// `MAX_PARTS`: parts of the body that move on their own
const BODY_PARTS: u16 = 5;

/// `MotionID` without a motion
const NO_MOTION: u32 = 0xffff;

/// The parts of an order, in the order in which they are followed
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Look,
    Motion,
    Sound,
    Particles,
    Object,
    Move,
    Monster,
    /// The whole order is over.
    Order,
}

/// `CScriptEntity::CSavedSound`: a sound that a script is to hear of
#[derive(Clone, Copy)]
struct Heard {
    who: u16,
    kind: i32,
    at: Vec3,
    power: f32,
}

fn has_letters(name: &Name) -> bool {
    let text = name.text().0;
    // SAFETY: a name is a text.
    !text.is_null() && unsafe { *text } != 0
}

pub struct Ordered {
    /// As the game has him
    me: Cell<Option<Object>>,
    /// He is on the level.
    is_here: Cell<bool>,
    /// Scripts may take him.
    may_be_taken: Cell<bool>,
    orders: RefCell<VecDeque<*mut Order>>,
    /// The first of them, for any thread: a `RefCell` counts its readers, which two threads at once must not do.
    front: AtomicPtr<Order>,
    /// What his bones take along with them, on their own thread: the first order, until it ends
    seen: Watched<Order>,
    /// The order that he has begun with
    begun: Cell<*mut Order>,
    /// The order that is over, while scripts hear of that
    leaving: Cell<*mut Order>,
    /// How often he is at work with orders, one in the other
    at_work: Cell<u32>,
    /// Orders that went away meanwhile
    gone: RefCell<Vec<Box<Order>>>,
    is_controlled: Cell<bool>,
    /// The script that does
    script: RefCell<Name>,
    /// The motion of the order, and the one that he plays for a script
    ordered_motion: Cell<u32>,
    motion: Cell<u32>,
    /// The motion that he plays for a script has ended, and nobody was told yet. The bones find that on their own thread.
    is_motion_over: AtomicBool,
    /// The motion moves him.
    moves: Cell<bool>,
    sound: Cell<*mut Sound>,
    heard: RefCell<Vec<Heard>>,
}

impl Ordered {
    pub(crate) fn new() -> Self {
        Self {
            me: Cell::new(None),
            is_here: Cell::new(false),
            may_be_taken: Cell::new(true),
            orders: RefCell::default(),
            front: AtomicPtr::new(null_mut()),
            seen: Watched::nothing(),
            begun: Cell::new(null_mut()),
            leaving: Cell::new(null_mut()),
            at_work: Cell::new(0),
            gone: RefCell::default(),
            is_controlled: Cell::new(false),
            script: RefCell::new(Name::NONE),
            ordered_motion: Cell::new(NO_MOTION),
            motion: Cell::new(NO_MOTION),
            is_motion_over: AtomicBool::new(false),
            moves: Cell::new(false),
            sound: Cell::new(null_mut()),
            heard: RefCell::default(),
        }
    }

    pub(crate) unsafe fn belongs_to(&self, me: Object) {
        self.me.set(Some(me));
        self.reset();
    }

    fn me(&self) -> Object {
        self.me.get().expect("he is told who he is before he gets orders")
    }

    /// A script hears that a part is done.
    unsafe fn tell(&self, part: Part) {
        let me = self.me();
        // `ScriptEntity::EActionType`
        let (event, kind) = match part {
            Part::Look => (Event::OrderLook, 1.0),
            Part::Motion => (Event::OrderMotion, 2.0),
            Part::Sound => (Event::OrderSound, 3.0),
            Part::Particles => (Event::OrderParticles, 4.0),
            Part::Object => (Event::OrderObject, 5.0),
            Part::Move => return me.tell(Event::OrderMove, (me.for_scripts(), 0.0, -1.0)),
            Part::Monster | Part::Order => (Event::OrderOver, 7.0),
        };
        me.tell(event, (me.for_scripts(), kind));
    }

    // ---- the orders ----

    /// How fast its first order has him go. None without orders
    pub(crate) unsafe fn wanted_speed(&self) -> Option<f32> {
        self.first().map(|first| (*first).go.speed)
    }

    pub(crate) fn has_control(&self) -> bool {
        self.is_controlled.get()
    }

    fn first(&self) -> Option<*mut Order> {
        let first = self.front.load(Acquire);
        (!first.is_null()).then_some(first)
    }

    /// Changes the list.
    fn change<T>(&self, change: impl FnOnce(&mut VecDeque<*mut Order>) -> T) -> T {
        let mut orders = self.orders.borrow_mut();
        let result = change(&mut orders);
        let first = orders.front().copied().unwrap_or(null_mut());
        self.front.store(first, Release);
        self.seen.show(first);
        result
    }

    /// Something of the first order
    fn of_first<T>(&self, get: impl Fn(&Order) -> T) -> Option<T> {
        // SAFETY: orders in the list live.
        self.first().map(|order| get(unsafe { &*order }))
    }

    /// Its sound and its particles end.
    unsafe fn finish(&self, order: *mut Order) {
        self.seen.hide();
        let sound = self.sound.replace(null_mut());
        if !sound.is_null() {
            drop(Box::from_raw(sound));
        }
        if !(*order).particles.goes_at_end {
            (*order).particles.shown.end();
        }
    }

    /// `order` is no longer in the list.
    unsafe fn forget(&self, order: *mut Order) {
        if self.begun.get() == order {
            self.begun.set(null_mut());
        }
        self.seen.wait();
        let order = Box::from_raw(order);
        if self.at_work.get() > 0 {
            self.gone.borrow_mut().push(order);
        }
    }

    /// Runs something that is at work with an order.
    unsafe fn work<T>(&self, run: impl FnOnce() -> T) -> T {
        self.at_work.set(self.at_work.get() + 1);
        let result = run();
        self.at_work.set(self.at_work.get() - 1);
        if self.at_work.get() == 0 {
            drop(self.gone.take());
        }
        result
    }

    /// `ClearActionQueue`
    unsafe fn clear(&self) {
        if let Some(order) = self.first() {
            self.finish(order);
        }
        for order in self.change(std::mem::take) {
            self.forget(order);
        }
        self.begun.set(null_mut());
        self.motion.set(NO_MOTION);
        self.ordered_motion.set(NO_MOTION);
        self.is_motion_over.store(false, Relaxed);
        self.moves.set(false);
    }

    /// `ResetScriptData`
    unsafe fn reset(&self) {
        self.clear();
        self.script.replace(Name::no_letters());
        self.is_controlled.set(false);
    }

    /// `AddAction`: at the end, or before all others. Returns whether it is the only one.
    unsafe fn add(&self, order: &Order, is_first: bool) -> bool {
        let new = |order: &Order| Box::into_raw(Box::new(order.clone()));
        let added = new(order);
        let Some(first) = self.first() else {
            self.change(|orders| orders.push_back(added));
            return true;
        };
        if !is_first {
            self.change(|orders| orders.push_back(added));
            return false;
        }
        // The one that he follows begins again after this.
        let again = new(&*first);
        if self.leaving.get() == first {
            self.leaving.set(again);
        }
        self.finish(first);
        self.change(|orders| {
            orders[0] = again;
            orders.push_front(added);
        });
        self.forget(first);
        false
    }

    /// He is in the world, or no longer.
    pub(crate) fn comes(&self, here: bool) {
        self.is_here.set(here);
    }
    /// `shedule_Update`: it does what it was told, if a script has it.
    pub(crate) unsafe fn obeys_if_taken(&self) {
        if self.is_controlled.get() {
            self.obeys();
        }
    }
    /// Of somebody whom scripts can give orders to. None for all others
    pub(crate) unsafe fn of<'a>(it: Object) -> Option<&'a Ordered> {
        it.part(Kind::ScriptEntity).map(|it| it.cast().as_ref())
    }

    /// `ProcessScripts`, as his kind does it
    pub(crate) unsafe fn obeys(&self) {
        match self.npc() {
            Some(npc) => npc.nature().obeys_scripts(npc),
            None => self.obey(),
        }
    }

    unsafe fn npc(&self) -> Option<&'static Npc> {
        Npc::of(self.me())
    }

    /// `ProcessScripts`, as everybody does it
    pub(crate) unsafe fn obey(&self) {
        self.hear_of_motion();
        self.work(|| {
            if let Some(order) = self.next() {
                self.follow_all(order);
            }
        });
    }

    /// Leaves the orders behind that are over.
    unsafe fn next(&self) -> Option<*mut Order> {
        loop {
            let order = self.first()?;
            if self.begun.replace(order) != order {
                (*order).start();
            }
            if !(*order).is_over() {
                return Some(order);
            }
            self.finish(order);
            let outer = self.leaving.replace(order);
            self.tell(Part::Order);
            let order = self.leaving.replace(outer);
            let was_there = self.change(|orders| {
                let place = orders.iter().position(|&other| other == order);
                place.and_then(|place| orders.remove(place)).is_some()
            });
            if was_there {
                self.forget(order);
            }
        }
    }

    unsafe fn follow_all(&self, order: *mut Order) {
        for part in [Part::Look, Part::Motion, Part::Sound, Part::Particles, Part::Object, Part::Move] {
            let was_done = (*order).is_done(part);
            self.follows(part, order);
            // The end of a motion is told by the motion itself.
            if part != Part::Motion && !was_done && (*order).is_done(part) {
                self.tell(part);
            }
            // A script may have taken it away.
            if self.first() != Some(order) {
                return;
            }
        }
        if !(*order).motion.is_done {
            self.play_motion();
        }
        self.follows(Part::Monster, order);
    }

    /// He follows a part, in his own way if he has one.
    unsafe fn follows(&self, part: Part, order: *mut Order) {
        if let Some(npc) = self.npc() {
            npc.nature().follows(npc, part, order);
        } else if let Some(car) = self.me().whole::<Car>().filter(|_| matches!(part, Part::Move | Part::Object)) {
            crate::cars::keys::follows(car, part, &mut *order);
        } else {
            self.follow(part, order);
        }
    }

    /// `bfAssign...`: how anybody follows a part. Returns whether there is more to come.
    pub(crate) unsafe fn follow(&self, part: Part, order: *mut Order) -> bool {
        match part {
            Part::Motion => self.take_motion(),
            Part::Sound => self.make_noise(&mut *order),
            Part::Particles => self.show(&mut *order),
            Part::Move => self.go(&mut *order),
            Part::Monster => self.of_first(|order| !order.act.is_done).unwrap_or(true),
            Part::Look | Part::Object | Part::Order => self.of_first(|order| !order.is_done(part)).unwrap_or(false),
        }
    }

    // ---- the scripts ----

    /// `SetScriptControl`: a script takes him or lets him go.
    unsafe fn control(&self, on: bool, name: &Name) {
        let is_same = !on && {
            let script = self.script.borrow();
            has_letters(&script) && script.text().0 == name.text().0
        };
        if !may_control(self.is_controlled.get(), on, is_same, is_same) {
            complain(b"Invalid sequence of taking an entity under script control");
            return;
        }
        if on && !self.may_be_taken.get() {
            return;
        }
        // Sounds and particles go along with each change of his bones.
        if on { self.me().watch(bones_moved, false) } else { self.me().watch_no_more(bones_moved) }
        self.is_controlled.set(on);
        self.script.replace(name.clone());
        if !on {
            self.reset();
        }
    }

    unsafe fn tell_sounds(&self) {
        for sound in self.heard.take() {
            let me = self.me();
            me.tell(Event::Sound, (me.for_scripts(), f64::from(sound.who), f64::from(sound.kind), New(sound.at), sound.power));
        }
    }

    // ---- motions ----

    unsafe fn take_motion(&self) -> bool {
        self.ordered_motion.set(NO_MOTION);
        let Some(order) = self.first() else { return false };
        let motion = &(*order).motion;
        if motion.is_done {
            return false;
        }
        if has_letters(&motion.name) {
            self.ordered_motion.set(models::motion(self.moves_of(), motion.name.text().0));
            self.moves.set((*order).motion.moves);
        }
        true
    }

    unsafe fn moves_of(&self) -> models::Moves {
        models::moves(models::bones(self.me().visual().cast()))
    }

    /// `bfScriptAnimation`: does he move as a script wants?
    unsafe fn play_motion(&self) -> bool {
        let order = self.first().filter(|&order| self.is_controlled.get() && !(*order).motion.is_done && has_letters(&(*order).motion.name));
        let Some(order) = order else {
            self.motion.set(NO_MOTION);
            return false;
        };
        let ordered = self.ordered_motion.get();
        if self.motion.replace(ordered) == ordered {
            return true;
        }
        let motion = models::needed_motion(self.moves_of(), (*order).motion.name.text().0);
        // The end of the first part that moves is the end of the motion.
        let mut plays = false;
        for part in 0..BODY_PARTS {
            let blend = models::play_in(self.moves_of(), part, motion, true, (!plays).then_some(motion_ends as PlayCallback), core::ptr::from_ref(self).cast_mut().cast());
            if !plays && !blend.is_null() {
                plays = true;
                if self.moves.get() {
                    self.me().lead(blend, core::ptr::null(), true);
                }
            }
        }
        // What ended until now was another one.
        self.is_motion_over.store(false, Relaxed);
        true
    }

    /// `ScriptCallBack`. Returns whether he should go on with the orders.
    unsafe fn hear_of_motion(&self) -> bool {
        self.is_motion_over.load(Relaxed) && self.is_motion_over.swap(false, Relaxed) && self.end_motion()
    }

    unsafe fn end_motion(&self) -> bool {
        let Some(order) = self.first() else { return false };
        self.work(|| {
            if !(*order).motion.is_done {
                self.tell(Part::Motion);
            }
            self.motion.set(NO_MOTION);
            if let Some(order) = self.first() {
                (*order).motion.is_done = true;
            }
            self.first().is_some()
        })
    }

    // ---- sounds and particles ----

    /// `GetUpdatedMatrix`: a place at a bone, in the world. Without a bone it is one of the world.
    unsafe fn place_at(&self, bone: &Name, offset: Vec3, angles: Vec3) -> Matrix {
        let bone = has_letters(bone).then(|| {
            let bones = models::bones(self.me().visual().cast());
            (&*models::bone(bones, models::find(bones, bone.text().0)), &(*self.me().form()).place)
        });
        attach(offset, angles, bone)
    }

    unsafe fn make_noise(&self, order: &mut Order) -> bool {
        let noise = &mut order.sound;
        if noise.is_done {
            return false;
        }
        let sound = self.sound.get();
        if sound.is_null() {
            if has_letters(&noise.name) {
                self.sound.set(Box::into_raw(Box::new(Sound::of_kind(CStr::from_ptr(noise.name.text().0), noise.kind as u32))));
            } else {
                noise.is_done = true;
            }
        } else if !(*sound).plays() {
            if noise.has_started {
                noise.is_done = true;
            } else {
                let at = self.place_at(&noise.bone, noise.place, noise.angles).c;
                (*sound).play_from(self.me().address(), &at, if noise.is_looped { LOOPED } else { ONCE });
                noise.has_started = true;
            }
        }
        !noise.is_done
    }

    unsafe fn show(&self, order: &mut Order) -> bool {
        let particles = &mut order.particles;
        if particles.is_done {
            return false;
        }
        if particles.shown.is_some() && !particles.has_started {
            let at = self.place_at(&particles.bone, particles.at.place, particles.at.angles);
            if let Some(seen) = particles.shown.seen() {
                seen.move_to(&at, &Vec3::ZERO);
                seen.move_to(&Matrix::translate(at.c), &Vec3::ZERO);
                seen.play();
            }
            particles.has_started = true;
        } else {
            particles.is_done = true;
        }
        !particles.is_done
    }

    /// `ActionCallback`: his bones have moved. For any thread
    unsafe fn go_along(&self) {
        self.seen.look(|order| self.takes_along(order));
    }

    unsafe fn takes_along(&self, order: *const Order) {
        let noise = &(*order).sound;
        let sound = self.sound.get();
        if has_letters(&noise.bone) && !sound.is_null() && (*sound).plays() {
            (*sound).move_to(&self.place_at(&noise.bone, noise.place, Vec3::ZERO).c);
        }
        let particles = &(*order).particles;
        if let Some(seen) = particles.shown.seen().filter(|_| has_letters(&particles.bone)) {
            let at = self.place_at(&particles.bone, particles.at.place, particles.at.angles);
            seen.move_to(&at, &particles.at.velocity);
        }
    }

    // ---- where to ----

    unsafe fn go(&self, order: &mut Order) -> bool {
        if order.go.is_done {
            return false;
        }
        let me = self.me();
        if me.is(Kind::EntityAlive) && !crate::crews::is_alive(me) {
            order.go.is_done = true;
            return false;
        }
        if !me.is(Kind::CustomMonster) {
            complain(b"Cannot assign a movement action not to a monster!");
            return true;
        }
        let him = Npc::of(me).expect("who can walk is an NPC");
        let movement = &*him.movement;
        let (journey, way) = (movement.journey(), movement.smooth());
        let place = order.go.place;
        let mut is_done = false;
        match order.go.goal {
            goal::OBJECT => {
                let to = Object::new(order.go.object.cast()).expect("an order to go to an object has one");
                journey.aim_at(Goal::LevelPath);
                way.go_to(to.position());
                movement::xr_rs_movement_go_to_cell(movement, (*to.stands_on()).cell);
            }
            goal::PATROL_PATH => {
                journey.aim_at(Goal::PatrolPath);
                movement::xr_rs_movement_take_path(movement, order.go.way.cast(), order.go.way_name.text().0);
                let patrol = journey.patrol();
                patrol_ffi::xr_rs_patrol_set_start(patrol, order.go.way_start as u32);
                patrol_ffi::xr_rs_patrol_set_route(patrol, order.go.way_end as u32);
                patrol.set_random(order.go.is_random);
                if order.go.previous_point != u32::MAX {
                    movement::xr_rs_movement_set_point(movement, order.go.previous_point, false);
                }
            }
            goal::FOLLOW_LEADER | goal::PATH_POSITION | goal::PATH_NODE_POSITION => {
                journey.aim_at(Goal::LevelPath);
                way.go_to(place);
                journey.level().go_to(if order.go.goal == goal::PATH_NODE_POSITION { order.go.cell } else { cell_of(me, place) });
            }
            goal::NO_PATH_POSITION => {
                journey.aim_at(Goal::LevelPath);
                // The second and the last point of his way
                let ends = || match way.points() {
                    [_, second, .., last] => Some((second.position, last.position)),
                    [_, second] => Some((second.position, second.position)),
                    _ => None,
                };
                if ends().is_none_or(|(_, last)| last.distance_to(place) > 0.1) {
                    way.go_straight(me.position(), place);
                }
                is_done = ends().is_some_and(|(second, _)| second.similar(me.position(), 0.2));
            }
            _ => {
                journey.want_speed(0.0);
                order.go.is_done = true;
                return true;
            }
        }
        order.go.is_done = is_done || journey.is_all_actual() && journey.is_completed();
        !order.go.is_done
    }
}

/// The cell of a place that is near or straight ahead of him. `u32::MAX`: none
unsafe fn cell_of(me: Object, place: Vec3) -> u32 {
    let from = (*me.stands_on()).cell;
    here::level(|level, _| {
        let cell = level.find_vertex(from, place);
        if level.valid(cell) { cell } else { level.straight_to_position(from, v2d(me.position()), v2d(place)).unwrap_or(u32::MAX) }
    })
    .unwrap_or(u32::MAX)
}

/// The bones of somebody with orders have moved. For any thread
unsafe extern "C-unwind" fn bones_moved(bones: *const Body) {
    let it = Object::new(models::watcher(bones.cast_mut()));
    if let Some(orders) = it.and_then(|it| Ordered::of(it)) {
        orders.go_along();
    }
}

unsafe fn complain(text: &[u8]) {
    engine().script_log(super::errors::Kind::Error, text);
}

/// The motion that tells is over, or a part of it. On the thread of the bones, which must not enter Lua: what follows comes with
/// [`xr_rs_ordered_motion_ended`] or the next step.
unsafe extern "C-unwind" fn motion_ends(blend: *mut Blend) {
    if (*blend).bone_or_part == 0 {
        (*(*blend).callback_param.cast::<Ordered>()).is_motion_over.store(true, Relaxed);
    }
}

impl Drop for Ordered {
    fn drop(&mut self) {
        // SAFETY: C++ is still there while it takes this apart.
        unsafe { self.reset() };
    }
}

impl Order {
    fn is_done(&self, part: Part) -> bool {
        match part {
            Part::Look => self.look.is_done,
            Part::Motion => self.motion.is_done,
            Part::Sound => self.sound.is_done,
            Part::Particles => self.particles.is_done,
            Part::Object => self.object.is_done,
            Part::Move => self.go.is_done,
            Part::Monster | Part::Order => self.act.is_done,
        }
    }
}

// ---- for C++, xr_rs_ordered.h ----

macro_rules! ordered {
    ($($(#[$about:meta])* fn $name:ident($it:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
        $(#[$about])*
        #[no_mangle]
        pub unsafe extern "C-unwind" fn $name($it: &Ordered $(, $arg: $type)*) $(-> $result)? $body
    )*};
}

#[no_mangle]
pub extern "C" fn xr_rs_ordered_new() -> *mut Ordered {
    Box::into_raw(Box::new(Ordered::new()))
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_ordered_free(it: *mut Ordered) {
    drop(Box::from_raw(it));
}

ordered! {
    fn xr_rs_ordered_clear(it) { it.clear() }
    /// `reinit`: he forgets all of it.
    fn xr_rs_ordered_begin_again(it) {
        it.reset();
        it.may_be_taken.set(true);
    }
    /// Who he is
    fn xr_rs_ordered_belong(it, me: Object) {
        it.belongs_to(me);
    }
    fn xr_rs_ordered_come(it, here: bool) { it.is_here.set(here) }
    fn xr_rs_ordered_let_take(it, may: bool) { it.may_be_taken.set(may) }
    fn xr_rs_ordered_may_be_taken(it) -> bool { it.may_be_taken.get() }
    fn xr_rs_ordered_control(it, on: bool, name: &Name) {
        if let Some(npc) = it.npc() {
            npc.nature().is_taken(on);
        }
        it.control(on, name)
    }
    /// `get_enemy_strength`: how strong a mutant finds its enemy
    fn xr_rs_ordered_enemy_strength(it) -> i32 { it.npc().map_or(0, |npc| npc.nature().strength_of_enemy()) }
    fn xr_rs_ordered_is_controlled(it) -> bool { it.is_controlled.get() }
    fn xr_rs_ordered_script(it) -> *const core::ffi::c_char { it.script.borrow().text().0 }
    /// He begins with it at once if he has nothing else to do.
    fn xr_rs_ordered_add(it, order: &Order, is_first: bool) {
        if it.add(order, is_first) && it.is_here.get() {
            it.obeys();
        }
    }
    fn xr_rs_ordered_count(it) -> u32 { it.orders.borrow().len() as u32 }
    /// Null after the last one
    fn xr_rs_ordered_at(it, at: u32) -> *mut Order {
        // The first one is also asked for on other threads.
        if at == 0 { it.front.load(Acquire) } else { it.orders.borrow().get(at as usize).copied().unwrap_or(null_mut()) }
    }
    fn xr_rs_ordered_play_motion(it) -> bool { it.play_motion() }
    /// Whether scripts have heard just now that his motion has ended, and he has orders
    fn xr_rs_ordered_motion_ended(it) -> bool { it.hear_of_motion() }
    /// He hears `who`. Scripts hear of it with [`xr_rs_ordered_tell_sounds`].
    fn xr_rs_ordered_hear(it, who: Option<Object>, kind: i32, at: &Vec3, power: f32) {
        if let Some(who) = who.filter(|_| it.me().is_heard(Event::Sound)) {
            it.heard.borrow_mut().push(Heard { who: who.id(), kind, at: *at, power });
        }
    }
    /// The way of his last order
    fn xr_rs_ordered_way(it) -> *const core::ffi::c_char {
        it.orders.borrow().back().map_or(c"".as_ptr(), |&order| (*order).go.way_name.text().0)
    }
    fn xr_rs_ordered_tell_sounds(it) { it.tell_sounds() }
}
