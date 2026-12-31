//! `CPHObject` and `CPHUpdateObject`: when objects of the physics are awake, asleep, frozen or just fallen asleep, and with
//! whom they collide. What each kind of them does then is in [`super::kinds`].
//!
//! The lists run through the objects themselves, for objects come and go while a list is gone through.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of C++ that point to each other.

use super::contacts::{near, near_level};
use super::geometry::xr_rs_ph_geom_way;
use super::islands::{self, Island};
use super::kinds::{self, fast_shape, forget_near, is_player, meet_all, moves, shape, Is, Kind};
use super::shapes::aim;
use super::world::{world, World};
use crate::math::{Vec3, EPS};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

// ---- lists ----

/// What everything in a [`List`] begins with
#[repr(C)]
struct Link<T> {
    next: *mut T,
    /// The place of the pointer that leads here
    tome: *mut *mut T,
}

/// `CPHItemList`. It must not move: its last pointer may be its own first one.
#[repr(C)]
pub(super) struct List<T> {
    pub(super) first: *mut T,
    last: *mut *mut T,
}

/// The one after this
pub(super) unsafe fn after<T>(item: *mut T) -> *mut T {
    (*item.cast::<Link<T>>()).next
}

impl<T> List<T> {
    /// [`List::empty`] must come before it is used.
    pub(super) const NEW: List<T> = List { first: null_mut(), last: null_mut() };

    pub(super) unsafe fn empty(list: *mut List<T>) {
        (*list).first = null_mut();
        (*list).last = addr_of_mut!((*list).first);
    }

    pub(super) unsafe fn push(list: *mut List<T>, item: *mut T) {
        let link: *mut Link<T> = item.cast();
        *(*list).last = item;
        (*link).tome = (*list).last;
        (*link).next = null_mut();
        (*list).last = addr_of_mut!((*link).next);
    }

    /// It still knows what came after it.
    pub(super) unsafe fn erase(list: *mut List<T>, item: *mut T) {
        let link: *mut Link<T> = item.cast();
        let next = (*link).next;
        *(*link).tome = next;
        if next.is_null() {
            (*list).last = (*link).tome;
        } else {
            (*next.cast::<Link<T>>()).tome = (*link).tome;
        }
    }

    /// Puts all of another list behind its own.
    pub(super) unsafe fn take_all(list: *mut List<T>, from: *mut List<T>) {
        let first = (*from).first;
        if first.is_null() {
            return;
        }
        *(*list).last = first;
        (*first.cast::<Link<T>>()).tome = (*list).last;
        (*list).last = (*from).last;
        List::empty(from);
    }

    /// `leaves_early`: the one after it is looked up before `act`, else after it. Whoever comes to the end of the list in
    /// the meantime still gets their turn.
    pub(super) unsafe fn each(list: *mut List<T>, leaves_early: bool, mut act: impl FnMut(*mut T)) {
        let mut item = (*list).first;
        while !item.is_null() {
            let next = after(item);
            act(item);
            item = if leaves_early { next } else { after(item) };
        }
    }
}

// ---- objects ----

/// `CPHObject`, as C++ and scripts know it
pub enum GameObject {}
/// `CPHUpdateObject`
pub enum GameUpdated {}

/// `XrRsPhObject`, which a `CPHObject` holds
#[repr(C)]
pub struct Object {
    link: Link<Object>,
    pub(super) game: *mut GameObject,
    /// Objects of the same group do not collide if they have `NOT_IN_GROUP`.
    pub(super) group: u32,
    pub(super) class: u32,
    pub(super) flags: u8,
    checks: u8,
    /// See [`Object::become_kind`].
    kind: Kind,
    /// `CPHSplitedShell`, what is left of a dead body: it only collides with the level.
    pub(super) only_level: bool,
    pub(super) island: Island,
    /// What has it: see [`Is`]
    me: *mut c_void,
}

const _: () = assert!(size_of::<Object>() == 128 && std::mem::offset_of!(Object, me) == 120);

/// `XrRsPhUpdated`: something that is only told about steps
#[repr(C)]
pub struct Updated {
    link: Link<Updated>,
    pub(crate) game: *mut GameUpdated,
    is_active: bool,
    /// What to call if it belongs to Rust. Null: `game` is a `CPHUpdateObject`.
    pub(super) own: *const Own,
}

/// Something of Rust that is told about steps. All of them get what `game` of [`Updated`] is.
pub(crate) struct Own {
    /// `PhTune`, `PhDataUpdate`: before and after a step
    pub(crate) tune: unsafe fn(*mut GameUpdated),
    pub(crate) update: unsafe fn(*mut GameUpdated),
    /// `NetRelcase`: a shell, which C++ knows, goes away.
    pub(crate) forget: unsafe fn(*mut GameUpdated, *mut c_void),
}

impl Updated {
    pub(crate) fn is_active(&self) -> bool {
        self.is_active
    }

    /// `game` still has to be set.
    pub(crate) fn of(own: &'static Own) -> Updated {
        Updated { link: Link { next: null_mut(), tome: null_mut() }, game: null_mut(), is_active: false, own }
    }
}

/// `XrRsPhObject::Flags`
pub(super) mod flag {
    pub const ACTIVE: u8 = 1;
    pub const FROZEN: u8 = 1 << 1;
    /// It has moved since it was collided.
    pub const DIRTY: u8 = 1 << 2;
    /// It is so fast that the ways of its shapes are looked at too.
    pub const FAST: u8 = 1 << 4;
    pub const RECENT: u8 = 1 << 5;
    pub const DEAD: u8 = 1 << 6;
    pub const COLLIDES_NOT: u8 = 1 << 7;
}

/// `CPHCollideValidator::ETypeFlags`. The one after the flag of a kind means: not with that kind.
pub(super) mod class {
    pub const NOT_IN_GROUP: u32 = 1;
    pub const NOT_LEVEL: u32 = 1 << 1;
    pub const DYNAMIC: u32 = 1 << 2;
    pub const CHARACTER: u32 = 1 << 4;
    pub const NOT_CHARACTER: u32 = 1 << 5;
    pub const SMALL: u32 = 1 << 6;
    pub const NOT_SMALL: u32 = 1 << 7;
    pub const RAGDOLL: u32 = 1 << 8;
    pub const NOT_RAGDOLL: u32 = 1 << 9;
    pub const ANIMATED: u32 = 1 << 10;
    pub const NOT_ANIMATED: u32 = 1 << 11;
    /// Dynamic, character, small, ragdoll, animated, frozen
    pub const KINDS: u32 = DYNAMIC | 1 << 4 | 1 << 6 | 1 << 8 | 1 << 10 | 1 << 12;
    pub const NOT_KINDS: u32 = KINDS << 1;
}

impl Object {
    pub(super) fn is_awake(&self) -> bool {
        self.is(flag::ACTIVE)
    }
    pub(super) fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
    pub(super) fn set(&mut self, flag: u8, on: bool) {
        if on {
            self.flags |= flag;
        } else {
            self.flags &= !flag;
        }
    }
}

impl Object {
    /// `me` is what [`Is`] has for this kind.
    pub(super) unsafe fn become_kind(o: *mut Object, kind: Kind, me: *mut c_void) {
        ((*o).kind, (*o).me) = (kind, me);
    }

    pub(super) unsafe fn is_what(o: *const Object) -> Is {
        let me = (*o).me;
        match (*o).kind {
            Kind::Still => Is::Still(me.cast()),
            Kind::Shell => Is::Shell(me.cast()),
            Kind::Figure => Is::Figure(me.cast()),
            Kind::Room => Is::Room(me.cast()),
            #[cfg(feature = "rigs")]
            Kind::Any => Is::Any((*o).game, &*me.cast()),
        }
    }

    pub(super) fn add_class(&mut self, class: u32) {
        self.class |= class;
    }
    pub(super) fn set_class(&mut self, class: u32, on: bool) {
        self.class = if on { self.class | class } else { self.class & !class };
    }

    /// `RegisterObjToGroup`
    pub(super) fn join_group(&mut self, group: u32) {
        self.group = group;
        self.class |= class::NOT_IN_GROUP;
    }

    /// The same, if the other is in one
    pub(super) fn join_group_of(&mut self, other: &Object) {
        if other.class & class::NOT_IN_GROUP != 0 {
            self.join_group(other.group);
        }
    }
}

// The game may change an object whenever it is asked something, so these hold no references to objects while they ask.

pub(super) unsafe fn wake(o: *mut Object) {
    let w = world();
    if (*o).is(flag::ACTIVE) {
        return;
    }
    if (*o).is(flag::FROZEN) {
        return thaw(o);
    }
    if (*o).is(flag::RECENT) {
        no_longer_recent(o);
    }
    List::push(addr_of_mut!((*w).objects), o);
    moves(o, true);
    (*o).set(flag::ACTIVE, true);
}

pub(super) unsafe fn sleep(o: *mut Object) {
    let w = world();
    if (*o).is(flag::ACTIVE) {
        List::erase(addr_of_mut!((*w).objects), o);
        moves(o, false);
        (*o).set(flag::ACTIVE, false);
    }
}

/// It has just fallen asleep: what it stood on is remembered for some checks.
pub(super) unsafe fn become_recent(o: *mut Object) {
    let w = world();
    if !(*o).is(flag::RECENT) {
        (*o).checks = *(*(*w).settings).recent_checks as u8;
        (*o).set(flag::RECENT, true);
        List::push(addr_of_mut!((*w).recent), o);
    }
}

pub(super) unsafe fn no_longer_recent(o: *mut Object) {
    let w = world();
    if (*o).is(flag::RECENT) {
        (*o).checks = 0;
        (*o).set(flag::RECENT, false);
        List::erase(addr_of_mut!((*w).recent), o);
    }
}

pub(super) unsafe fn check_recent(o: *mut Object) {
    if (*o).checks == 0 {
        forget_near(o);
        no_longer_recent(o);
    } else {
        (*o).checks -= 1;
    }
}

unsafe fn freeze(o: *mut Object) {
    let w = world();
    if (*o).is(flag::ACTIVE) {
        List::erase(addr_of_mut!((*w).objects), o);
        List::push(addr_of_mut!((*w).frozen), o);
        kinds::freeze(o, true);
    }
}

pub(super) unsafe fn thaw(o: *mut Object) {
    let w = world();
    if (*o).is(flag::FROZEN) {
        kinds::freeze(o, false);
        List::erase(addr_of_mut!((*w).frozen), o);
        List::push(addr_of_mut!((*w).objects), o);
    }
}

/// Does `a` collide with `b`? For the dead, the kinds that they do not collide with change with it.
unsafe fn may_touch(a: *mut Object, b: *mut Object) -> bool {
    if ((*a).flags | (*b).flags) & flag::COLLIDES_NOT != 0 {
        return false;
    }
    if (*b).is(flag::DEAD) {
        let w = world();
        // `g_dead_body_collision`: 0 nobody, 1 only the player, 2 everybody
        let collides = match *(*(*w).settings).dead_body_collision {
            1 => is_player(a),
            who => who == 2,
        };
        if collides {
            (*b).class &= !class::NOT_CHARACTER;
        } else {
            (*b).class |= class::NOT_CHARACTER;
        }
    }
    let (class_a, class_b) = ((*a).class, (*b).class);
    let avoids = |a: u32, b: u32| a & class::NOT_KINDS & (b & class::KINDS) << 1 != 0;
    let is_same_group = class_a & class_b & class::NOT_IN_GROUP != 0 && (*a).group == (*b).group;
    !is_same_group && !avoids(class_a, class_b) && !avoids(class_b, class_a)
}

/// The way of a shape: its direction and length, if it has moved
fn way(from: Vec3, to: Vec3) -> Option<(Vec3, f32)> {
    if from.x == f32::NEG_INFINITY {
        return None; // it was nowhere before
    }
    let way = to.sub(from);
    let length = way.magnitude();
    (!(length < EPS)).then(|| (way.mul(1.0 / length), length))
}

/// Those that the game has just found near this one and that have moved since they were collided
unsafe fn each_found(w: *mut World, count: u32, o: *mut Object, mut act: impl FnMut(*mut Object)) {
    for i in 0..count {
        let other = ((*(*w).game).found)(i);
        if !other.is_null() && other != o && (*other).is(flag::DIRTY) {
            act(other);
        }
    }
}

unsafe fn collide_others(o: *mut Object) {
    let w = world();
    let game = &*(*w).game;
    let count = (game.near_box)((*o).game);
    each_found(w, count, o, |other| {
        if may_touch(o, other) {
            near(o, other, shape(o), shape(other));
        }
    });
}

/// `CPHObject::Collide`: with others, also on the way of the last step if it is fast, and with the level
pub(super) unsafe fn collide(o: *mut Object) {
    let w = world();
    let game = &*(*w).game;
    if (*o).is(flag::FAST) {
        for fast in (0..).map_while(|i| fast_shape(o, i)) {
            let (mut from, mut to) = (null(), null());
            xr_rs_ph_geom_way(&*fast, &mut from, &mut to);
            let Some((dir, length)) = way(*from, *to) else { continue };
            let count = (game.near_ray)(from, &dir, length);
            each_found(w, count, o, |other| {
                let ray = (*w).ray;
                aim(ray, (*fast).holder.cast(), *from, dir, length);
                near(o, other, ray, shape(other));
            });
        }
    }
    collide_others(o);
    if (*o).class & class::NOT_LEVEL == 0 && !(*o).is(flag::COLLIDES_NOT) {
        near_level(shape(o), o);
    }
    (*o).set(flag::DIRTY, false);
}

// ---- a step of one object while the others wait ----

/// Undoes what [`collide_others`] has done to islands, and forgets the contacts.
unsafe fn reinit(o: *mut Object) {
    let w = world();
    let game = &*(*w).game;
    islands::unmerge(addr_of_mut!((*o).island));
    let mut i = 0;
    loop {
        let other = (game.found)(i);
        if other.is_null() {
            break;
        }
        islands::unmerge(addr_of_mut!((*other).island));
        i += 1;
    }
    (game.forget_found)();
    (*w).forget_contacts();
}

unsafe fn step_island(o: *mut Object) {
    islands::step_island(addr_of_mut!((*o).island), *(*(*world()).settings).step);
}

/// Has the island of this object got bodies of others?
unsafe fn is_crowded(o: *mut Object) -> bool {
    (*o).island.is_crowded()
}

/// Its own memory
pub(crate) unsafe fn xr_rs_ph_object_init(o: *mut Object, game: *mut GameObject) {
    o.write_bytes(0, 1);
    (*o).game = game;
    (*o).class = class::DYNAMIC;
    islands::init(addr_of_mut!((*o).island));
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_object_wake(o: *mut Object) {
    wake(o);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_object_sleep(o: *mut Object) {
    sleep(o);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_object_freeze(o: *mut Object, is: bool) {
    if is {
        freeze(o);
    } else {
        thaw(o);
    }
}

pub(crate) unsafe fn xr_rs_ph_object_collide(o: *mut Object) {
    collide(o);
}

/// `reinit_single`: what comes after a [`collide`] by hand
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_ph_object_reinit(o: *mut Object) {
    reinit(o);
}

/// `step`: without looking at what follows from it
pub(crate) unsafe fn xr_rs_ph_object_step(o: *mut Object) {
    let game = &*(*world()).game;
    (game.forget_found)();
    reinit(o);
    meet_all(o);
    step_island(o);
    reinit(o);
}

/// `step_single`: was it free of others, before and after?
pub(super) unsafe fn step_free(o: *mut Object) -> bool {
    collide_others(o);
    let mut is_free = !is_crowded(o);
    if is_free {
        step_island(o);
        reinit(o);
        ((*(*world()).game).shift)((*o).game);
        collide_others(o);
        is_free = !is_crowded(o);
    }
    reinit(o);
    is_free
}

/// `DoCollideObj`
pub(super) unsafe fn touches(o: *mut Object) -> bool {
    collide_others(o);
    let touches = is_crowded(o);
    reinit(o);
    touches
}

pub(crate) unsafe fn xr_rs_ph_updated_set(o: *mut Updated, is_active: bool) {
    if (*o).is_active == is_active {
        return;
    }
    let list = addr_of_mut!((*world()).updated);
    if is_active {
        List::push(list, o);
    } else {
        List::erase(list, o);
    }
    (*o).is_active = is_active;
}

// ---- groups ----

static GROUPS: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
pub extern "C" fn xr_rs_ph_group_new() -> u32 {
    GROUPS.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn xr_rs_ph_groups_reset() {
    GROUPS.store(0, Ordering::Relaxed);
}
