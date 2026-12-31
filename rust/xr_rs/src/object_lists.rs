//! The game's lists of objects: who is active, who sleeps, who is a "crow" (is updated in the next
//! frame) and who waits to be destroyed. From `src/xrEngine/xr_object_list.cpp`.
//!
//! Objects are C++ and only an address here. The few fields that the lists go by are read and
//! written in place, where [`Layout`] says. Also here: which number belongs to whom, in which order the
//! objects are updated, and how one goes: all others are told, then it is taken down and deleted. What
//! is to be done with an object is asked of the C++ ([`Steps`]). No list is held meanwhile, because the
//! game changes them all the time.

use crate::configs::{log, stop, SharedStr};
use crate::engine_device::{data, is_paused};
use crate::engine_settings::{flags, psDeviceFlags};
use crate::game_settings::mt_Scheduler;
use crate::math::EPS_S;
use crate::object::{bits, Object as Thing, State};
use crate::object_pool;
use crate::rules::ffi::exports;
use crate::scheduler::xr_rs_scheduler_flush;
use crate::stats::{self, xr_rs_counted};
use crate::things;
use crate::whole::{Deed, What};
use crate::windows_api::this_thread;
use std::ffi::{c_void, CStr};
use std::mem::offset_of;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Mutex, MutexGuard};

/// Address of a `CObject`, 0 for none.
pub type Object = usize;

/// `force_destroy_queue`
pub const FORCED: usize = 0;
/// `destroy_queue`
pub const DOOMED: usize = 1;
/// `objects_active`
pub const ACTIVE: usize = 2;
/// `objects_sleeping`
pub const SLEEPING: usize = 3;
/// `m_crows[0]`: from the thread that made the lists
pub const CROWS: usize = 4;
/// `m_crows[1]`: from all other threads
pub const OTHER_CROWS: usize = 5;
/// Who is updated in this frame
pub const WORKLOAD: usize = 6;
pub const LISTS: usize = 7;

/// Where the fields of a `CObject` are, in bytes, and which bits of `Props` are what.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub props: u32,
    pub parent: u32,
    pub class: u32,
    pub updated: u32,
    pub crow_since: u32,
    /// `bActiveCounter`
    pub active_bits: u32,
    pub destroy_bit: u32,
    pub crow_bit: u32,
}

// SAFETY of all these: the lists only hold objects that exist, and C++ has measured the layout. The
// engine packs CObject to 4 bytes, so its pointers may lie across an 8-byte boundary.
impl Layout {
    fn read<T: Copy>(&self, object: Object, field: u32) -> T {
        unsafe { ((object + field as usize) as *const T).read_unaligned() }
    }
    fn write(&self, object: Object, field: u32, value: u32) {
        unsafe { ((object + field as usize) as *mut u32).write_unaligned(value) }
    }
    fn has(&self, object: Object, bits: u32) -> bool {
        self.read::<u32>(object, self.props) & bits != 0
    }
    /// `IAmNotACrowAnyMore`
    fn not_a_crow(&self, object: Object) {
        self.write(object, self.props, self.read::<u32>(object, self.props) & !self.crow_bit);
    }
}

/// For the statistics of a frame
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub crows: u32,
    pub active: u32,
    pub total: u32,
}

type With = unsafe extern "C-unwind" fn(Object);

/// What the C++ does with an object. Any of them may throw; nothing is cleaned up here then, as before.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Steps {
    /// `Device.dwFrame`
    frame: *const u32,
    /// Before anybody is updated in a frame
    begins: unsafe extern "C-unwind" fn(&Counts),
    /// Its own update, not that of its parents
    update: With,
    /// The first forgets the second (`net_Relcase`)
    forget: unsafe extern "C-unwind" fn(Object, gone: Object),
    /// Sound, everybody who has registered, and the HUD forget it
    others_forget: unsafe extern "C-unwind" fn(&ObjectLists, gone: Object),
    /// `net_Destroy`
    take_down: With,
    /// Back into the pool
    delete: With,
    /// Somebody destroys an object that is in no list. Does not come back
    unknown: With,
    /// The parent goes, the child was not told so
    child_goes: unsafe extern "C-unwind" fn(parent: Object, child: Object),
    /// The other queue shall be worked off beside the frame
    later: unsafe extern "C-unwind" fn(&ObjectLists),
    /// So many are there when the level ends
    left: unsafe extern "C-unwind" fn(count: u32),
    /// One of them
    left_over: unsafe extern "C-unwind" fn(Object, active: i32),
}

/// Numbers of objects in the network packets. `0xffff` is nobody's.
const NUMBERS: usize = 0xffff;

/// Faults of the C++ that are the same here, counted to see whether they happen in the game.
/// Wanted to be destroyed while the queue was worked off, and were dropped with it.
static FORGOTTEN: AtomicU32 = AtomicU32::new(0);
/// Were to change lists but not in the one they should have been in. The C++ would have damaged its
/// memory.
static STRANGERS: AtomicU32 = AtomicU32::new(0);

/// A list and its length, which is asked for all the time, once per object by those who go through all
/// objects, and so must not take the lock.
#[derive(Default)]
struct List {
    objects: Mutex<Vec<Object>>,
    count: AtomicUsize,
}

/// A list that this thread holds. Its length is noted when it is let go.
struct Held<'a> {
    objects: MutexGuard<'a, Vec<Object>>,
    count: &'a AtomicUsize,
}

impl Deref for Held<'_> {
    type Target = Vec<Object>;
    fn deref(&self) -> &Vec<Object> {
        &self.objects
    }
}

impl DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Vec<Object> {
        &mut self.objects
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.count.store(self.objects.len(), Relaxed);
    }
}

/// The newest crows from the thread that made the lists, which adds one per object it updates. It is
/// alone in that, so it takes no lock here. Whoever takes the lock of [`CROWS`] first moves these to
/// the list, and must be that same thread: taken by another one in the middle of a push, a crow would
/// be lost. The C++ has the same rule for `m_crows[0]`, which has no lock at all.
struct Fresh {
    objects: [AtomicUsize; Fresh::ROOM],
    count: AtomicUsize,
}

impl Fresh {
    const ROOM: usize = 1024;

    /// False if there is no room.
    fn push(&self, object: Object) -> bool {
        let count = self.count.load(Relaxed);
        let Some(place) = self.objects.get(count) else { return false };
        place.store(object, Relaxed);
        self.count.store(count + 1, Release);
        true
    }

    fn move_to(&self, list: &mut Vec<Object>) {
        let count = self.count.load(Acquire);
        if count != 0 {
            list.extend(self.objects[..count].iter().map(|o| o.load(Relaxed)));
            self.count.store(0, Relaxed);
        }
    }
}

pub struct ObjectLists {
    layout: Layout,
    steps: Steps,
    /// `map_NETID`: C++ reads it in place
    by_number: Box<[AtomicUsize]>,
    lists: [List; LISTS],
    /// Counts whenever somebody comes, goes, wakes or falls asleep
    changes: AtomicU32,
    fresh: Fresh,
    /// The thread that made the lists, the main one
    owner: u32,
    /// Who wants to be told that an object goes, and that one has another model
    listeners: [Mutex<Vec<Listener>>; 2],
    /// The queue is to be worked off before the next picture.
    waits: AtomicBool,
    /// While a level ends: objects are destroyed in the order in which they were to be, those that hang on others before them.
    in_order: AtomicBool,
}

/// Somebody who wants to be told of objects
#[derive(Clone, Copy)]
struct Listener {
    who: *mut c_void,
    call: Told,
}
pub(crate) type Told = unsafe extern "C-unwind" fn(who: *mut c_void, Object);
// SAFETY: C++ only listens and leaves on the main thread, and is only told there.
unsafe impl Send for Listener {}

fn take_out(list: &mut Vec<Object>, object: Object) -> bool {
    let found = list.iter().position(|&o| o == object);
    if let Some(i) = found {
        list.remove(i);
    }
    found.is_some()
}

impl ObjectLists {
    pub fn new(layout: Layout, steps: Steps) -> Self {
        ObjectLists {
            layout,
            steps,
            by_number: (0..NUMBERS).map(|_| AtomicUsize::new(0)).collect(),
            lists: Default::default(),
            changes: AtomicU32::new(0),
            fresh: Fresh { objects: [const { AtomicUsize::new(0) }; Fresh::ROOM], count: AtomicUsize::new(0) },
            owner: 0,
            listeners: Default::default(),
            waits: AtomicBool::new(false),
            in_order: AtomicBool::new(false),
        }
    }

    fn list(&self, which: usize) -> Held<'_> {
        let List { objects, count } = &self.lists[which];
        let mut objects = objects.lock().unwrap_or_else(|e| e.into_inner());
        if which == CROWS {
            self.fresh.move_to(&mut objects);
        }
        Held { objects, count }
    }

    pub fn count(&self, which: usize) -> usize {
        match which {
            CROWS => self.list(which).len(),
            _ => self.lists[which].count.load(Relaxed),
        }
    }

    pub fn at(&self, which: usize, i: usize) -> Object {
        self.list(which).get(i).copied().unwrap_or(0)
    }

    /// `o_get_by_iterator`: the active ones first.
    pub fn at_all(&self, i: usize) -> Object {
        match i.checked_sub(self.count(ACTIVE)) {
            None => self.at(ACTIVE, i),
            Some(i) => self.at(SLEEPING, i),
        }
    }

    /// All objects from place `start` on, as [`at_all`](Self::at_all) counts them, as many as there is
    /// room for. Returns how many.
    pub fn copy_all(&self, start: usize, out: &mut [Object]) -> usize {
        let active = self.list(ACTIVE);
        let sleeping = self.list(SLEEPING);
        let from = active.iter().chain(sleeping.iter()).skip(start);
        out.iter_mut().zip(from).map(|(place, &o)| *place = o).count()
    }

    pub fn push(&self, which: usize, object: Object) {
        if which != CROWS || !self.fresh.push(object) {
            self.list(which).push(object);
        }
        if matches!(which, ACTIVE | SLEEPING) {
            self.changes.fetch_add(1, Release);
        }
    }

    /// The bookkeeping of `o_activate` and `o_sleep`
    pub fn change(&self, object: Object, from: usize, to: usize) {
        if !take_out(&mut self.list(from), object) {
            STRANGERS.fetch_add(1, Relaxed);
        }
        self.push(to, object);
    }

    /// The bookkeeping of `Destroy`. False if nobody knows the object.
    pub fn remove(&self, object: Object) -> bool {
        for which in [OTHER_CROWS, CROWS] {
            let mut crows = self.list(which);
            if let Some(i) = crows.iter().position(|&o| o == object) {
                crows.swap_remove(i);
            }
        }
        let known = take_out(&mut self.list(ACTIVE), object) || take_out(&mut self.list(SLEEPING), object);
        self.changes.fetch_add(1, Release);
        known
    }

    /// The first part of `Update`: decides whom to update, all active objects or the crows, and
    /// makes the crows ordinary objects again.
    pub fn begin_update(&self, all: bool) -> Counts {
        let mut crows = self.list(CROWS);
        crows.append(&mut self.list(OTHER_CROWS));
        let active = self.list(ACTIVE);
        let mut workload = self.list(WORKLOAD);
        workload.clear();
        let counts = Counts {
            crows: crows.len() as u32,
            active: active.len() as u32,
            total: (active.len() + self.count(SLEEPING)) as u32,
        };
        if all {
            crows.iter().for_each(|&o| self.layout.not_a_crow(o));
            workload.extend_from_slice(&active);
        } else {
            workload.extend_from_slice(&crows);
        }
        crows.clear();
        for &o in workload.iter() {
            self.layout.not_a_crow(o);
            self.layout.write(o, self.layout.crow_since, u32::MAX);
        }
        counts
    }

    /// The object and those parents that need an update, the object first: up to one that has had its
    /// update in this frame or that takes none.
    fn who_needs_update(&self, object: Object, frame: u32) -> impl Iterator<Item = Object> + '_ {
        let l = &self.layout;
        let needs = move |&o: &Object| o != 0 && l.read::<u32>(o, l.updated) != frame && l.has(o, l.active_bits);
        std::iter::successors(Some(object), |&o| (o != 0).then(|| l.read(o, l.parent))).take_while(needs)
    }

    /// `SingleUpdate`: the parents first
    unsafe fn update_with_parents(&self, object: Object) {
        const USUAL: usize = 16;
        let mut family = [0; USUAL];
        let mut count = 0;
        for o in self.who_needs_update(object, unsafe { *self.steps.frame }) {
            if count == USUAL {
                return unsafe { self.update_long_family(object) };
            }
            family[count] = o;
            count += 1;
        }
        for &o in family[..count].iter().rev() {
            unsafe { (self.steps.update)(o) };
        }
    }

    #[cold]
    unsafe fn update_long_family(&self, object: Object) {
        let family: Vec<Object> = self.who_needs_update(object, unsafe { *self.steps.frame }).take(NUMBERS + 1).collect();
        assert!(family.len() <= NUMBERS, "object lists: the parents of an object go round in a ring");
        for &o in family.iter().rev() {
            unsafe { (self.steps.update)(o) };
        }
    }

    /// `Update`. `run`: not paused. `all`: not only the crows. `beside`: objects may be destroyed beside the frame.
    unsafe fn frame(&self, run: bool, all: bool, beside: bool) {
        unsafe {
            if run {
                let counts = self.begin_update(all);
                (self.steps.begins)(&counts);
                let workload = std::mem::take(&mut *self.list(WORKLOAD));
                for &o in &workload {
                    self.update_with_parents(o);
                }
                *self.list(WORKLOAD) = workload; // keeps its room
            }
            self.work_off(FORCED);
            if beside {
                (self.steps.later)(self);
            } else {
                self.work_off(DOOMED);
            }
        }
    }

    /// `SetDestroyInEventOrder`. Those that wait already keep their turns.
    pub(crate) fn destroy_in_order(&self, on: bool) {
        if self.in_order.swap(on, Relaxed) != on {
            self.list(DOOMED).reverse();
        }
    }

    /// `ProcessDestroyQueue`: the last one first, unless they keep their order. Objects that come into the queue meanwhile are not destroyed.
    unsafe fn work_off(&self, queue: usize) {
        let count = self.count(queue);
        if count == 0 {
            return;
        }
        let in_order = queue == DOOMED && self.in_order.load(Relaxed);
        for i in 0..count {
            let gone = self.at(queue, if in_order { i } else { count - 1 - i });
            unsafe {
                for which in [ACTIVE, SLEEPING] {
                    let all = self.list(which).clone();
                    for o in all {
                        (self.steps.forget)(o, gone);
                    }
                }
                (self.steps.others_forget)(self, gone);
                crate::shots::forget(gone as *mut _);
                self.end(gone);
            }
        }
        self.clear(queue, count);
    }

    unsafe fn end(&self, object: Object) {
        unsafe {
            (self.steps.take_down)(object);
            self.destroy(object);
        }
    }

    /// `Destroy`
    unsafe fn destroy(&self, object: Object) {
        self.set_number(object, 0);
        unsafe {
            if !self.remove(object) {
                (self.steps.unknown)(object);
            }
            (self.steps.delete)(object);
        }
    }

    /// `net_Find`
    pub(crate) fn numbered(&self, number: u16) -> Option<Thing> {
        let object = self.by_number.get(number as usize)?.load(Relaxed);
        Thing::new(object as *mut c_void)
    }

    /// `net_Register`, or with 0 `net_Unregister`
    fn set_number(&self, object: Object, to: Object) {
        let number = self.layout.read::<u32>(object, self.layout.props) as usize & NUMBERS;
        if let Some(place) = self.by_number.get(number) {
            place.store(to, Relaxed);
        }
    }

    /// `register_object_to_destroy`
    unsafe fn doom(&self, object: Object, force: bool) {
        let in_order = self.in_order.load(Relaxed);
        if !in_order {
            self.push(if force { FORCED } else { DOOMED }, object);
        }
        let mut next = 0;
        loop {
            match self.next_child(object, &mut next) {
                0 => break,
                child => unsafe { (self.steps.child_goes)(object, child) },
            }
        }
        if in_order {
            self.push(DOOMED, object);
        }
    }

    /// `Unload`: the level ends, and nobody stays.
    unsafe fn end_all(&self) {
        unsafe {
            self.work_off(FORCED);
            self.work_off(DOOMED);
            let left = self.count(ACTIVE) + self.count(SLEEPING);
            if left != 0 {
                (self.steps.left)(left as u32);
            }
            for which in [SLEEPING, ACTIVE] {
                while let Some(last) = self.count(which).checked_sub(1) {
                    let o = self.at(which, last);
                    (self.steps.left_over)(o, (which == ACTIVE) as i32);
                    self.end(o);
                }
            }
        }
        for queue in [FORCED, DOOMED] {
            self.clear(queue, usize::MAX);
        }
    }

    /// Empties a queue of which `handled` objects have been destroyed.
    fn clear(&self, which: usize, handled: usize) {
        let mut list = self.list(which);
        FORGOTTEN.fetch_add(list.len().saturating_sub(handled) as u32, Relaxed);
        list.clear();
    }

    /// For `register_object_to_destroy`: the next object, from place `*next` of all on, that hangs on
    /// `parent` and is not to be destroyed yet.
    pub fn next_child(&self, parent: Object, next: &mut u32) -> Object {
        let l = &self.layout;
        let active = self.list(ACTIVE);
        let sleeping = self.list(SLEEPING);
        for &o in active.iter().chain(sleeping.iter()).skip(*next as usize) {
            *next += 1;
            if !l.has(o, l.destroy_bit) && l.read::<Object>(o, l.parent) == parent {
                return o;
            }
        }
        0
    }

    /// The first object, active ones first, with this value in one of its fields.
    pub fn find(&self, field: u32, value: u64) -> Object {
        let found = |which| self.list(which).iter().copied().find(|&o| self.layout.read::<u64>(o, field) == value);
        found(ACTIVE).or_else(|| found(SLEEPING)).unwrap_or(0)
    }
}

// ---- the lists of the level ---------------------------------------------------------------------
/// Those of the level that is there. One at a time
static LEVELS: AtomicPtr<ObjectLists> = AtomicPtr::new(std::ptr::null_mut());

/// The lists of the level, if there is one
pub(crate) fn of_level() -> Option<&'static ObjectLists> {
    // SAFETY: the level leaves the place before it goes, and only the main thread makes and deletes levels.
    unsafe { LEVELS.load(Acquire).as_ref() }
}

/// Whom to tell: [`ObjectLists::tell`]
#[derive(Clone, Copy)]
pub(crate) enum News {
    Gone,
    LooksElse,
}

fn frame_now() -> u32 {
    // SAFETY: the engine keeps it.
    unsafe { (*data()).frame }
}
fn thing(object: Object) -> Thing {
    Thing::new(object as *mut c_void).expect("an object")
}
fn say(text: String) {
    log(text.as_bytes());
}
fn text(s: SharedStr) -> String {
    String::from_utf8_lossy(s.text()).into_owned()
}

unsafe extern "C-unwind" fn begins(counts: &Counts) {
    let counted = &mut *xr_rs_counted.as_ptr();
    (counted.crows, counted.active, counted.objects) = (counts.crows, counts.active, counts.total);
}
unsafe extern "C-unwind" fn update(object: Object) {
    let o = thing(object);
    o.set_updated(frame_now());
    things::frame_of(o);
    if let Some(parent) = o.parent().filter(|p| p.goes() || o.root().goes()) {
        let (name, section) = (text(o.name()), text(o.section()));
        say(format!("! ERROR: incorrect destroy sequence for object[{}:{name}], section[{section}], parent[{}:{}]", o.id(), parent.id(), text(parent.name())));
    }
}
unsafe extern "C-unwind" fn forget(object: Object, gone: Object) {
    thing(object).is_told(Deed::of(What::Forgets, 0, thing(gone).address()));
}
unsafe extern "C-unwind" fn others_forget(l: &ObjectLists, gone: Object) {
    crate::sound::engine::game::forget_object(thing(gone).address());
    l.tell(News::Gone, gone);
    crate::interface::overlay::xr_rs_overlay_forget(gone as *mut _);
}
unsafe extern "C-unwind" fn take_down(object: Object) {
    things::leaves(thing(object));
}
unsafe extern "C-unwind" fn delete(object: Object) {
    crate::object::made::end(thing(object));
}
unsafe extern "C-unwind" fn unknown(_: Object) {
    stop(b"! Unregistered object being destroyed");
}
unsafe extern "C-unwind" fn child_goes(parent: Object, child: Object) {
    say(format!("setDestroy called, but not-destroyed child found parent[{}] child[{}]", thing(parent).id(), thing(child).id()));
    things::doom(thing(child), true);
}
unsafe extern "C-unwind" fn later(l: &ObjectLists) {
    l.waits.store(true, Release);
}
unsafe extern "C-unwind" fn left(count: u32) {
    say(format!("! objects-leaked: {count}"));
}
unsafe extern "C-unwind" fn left_over(object: Object, active: i32) {
    let o = thing(object);
    let kind = if active != 0 { 'a' } else { 's' };
    say(format!("! [{object:x}] {kind}[{:4}]-[{}]-[{}]", o.id(), text(o.section()), text(o.name())));
    things::doom(o, true);
}

impl ObjectLists {
    fn of_engine() -> Self {
        let steps = Steps {
            frame: unsafe { &raw const (*data()).frame },
            begins,
            update,
            forget,
            others_forget,
            take_down,
            delete,
            unknown,
            child_goes,
            later,
            left,
            left_over,
        };
        let mut l = ObjectLists::new(Layout::of_things(), steps);
        l.owner = this_thread();
        l
    }
    fn here(object: Thing) -> Object {
        object.address() as Object
    }
    /// `o_crow`: it is updated in the next frame.
    /// Finds it by its number from now on, or no more: `net_Register`, `net_Unregister`
    pub(crate) fn number(&self, object: Thing, there: bool) {
        if there && object.id() == u16::MAX {
            stop(b"object lists: this object cannot have its number");
        }
        // demo_spectator can have 0xffff, which is in no list.
        let object = object.address() as usize;
        self.set_number(object, if there { object } else { 0 });
    }
    pub(crate) fn add_crow(&self, object: Thing) {
        self.push(if this_thread() == self.owner { CROWS } else { OTHER_CROWS }, Self::here(object));
    }
    /// `o_activate` and `o_sleep`
    pub(crate) fn wake(&self, object: Thing, on: bool) {
        let (from, to) = if on { (SLEEPING, ACTIVE) } else { (ACTIVE, SLEEPING) };
        self.change(Self::here(object), from, to);
        things::be_crow(object);
    }
    /// `register_object_to_destroy`
    pub(crate) fn doom_thing(&self, object: Thing, force: bool) {
        unsafe { self.doom(Self::here(object), force) }
    }
    /// Those who listen are told, the first one first. They may leave meanwhile.
    pub(crate) fn tell(&self, news: News, object: Object) {
        let list = &self.listeners[news as usize];
        let mut next = 0;
        loop {
            let Some(Listener { who, call }) = list.lock().unwrap_or_else(|e| e.into_inner()).get(next).copied() else { return };
            next += 1;
            unsafe { call(who, object) };
        }
    }
    /// `Update`
    pub(crate) unsafe fn engine_frame(&self, force: bool) {
        let run = force || !is_paused() && (*data()).time.delta > EPS_S;
        let timing = run.then(|| stats::begin(|s| &mut s.clients));
        self.frame(run, psDeviceFlags.get() & flags::rsDisableObjectsAsCrows != 0, mt_Scheduler.get() != 0);
        if let Some(timing) = timing {
            timing.end();
        }
    }
}
impl Layout {
    fn of_things() -> Layout {
        let [state, class] = Thing::places();
        Layout {
            props: state,
            parent: state + offset_of!(State, parent) as u32,
            class,
            updated: state + offset_of!(State, updated) as u32,
            crow_since: state + offset_of!(State, crow_since) as u32,
            active_bits: bits::ACTIVE,
            destroy_bit: bits::GOES,
            crow_bit: bits::CROW,
        }
    }
}

/// Before a picture: objects that wait for it are destroyed.
pub(crate) fn before_picture() {
    if let Some(l) = of_level() {
        if l.waits.swap(false, Acquire) {
            unsafe { l.work_off(DOOMED) }
        }
    }
}

// ---- for the level -------------------------------------------------------------------------------
impl ObjectLists {
    /// The lists of a new level. The main thread
    pub(crate) fn open() -> *mut ObjectLists {
        let l = Box::into_raw(Box::new(ObjectLists::of_engine()));
        LEVELS.store(l, Release);
        things::xr_rs_players.iter().for_each(|place| place.store(std::ptr::null_mut(), Relaxed));
        xr_rs_scheduler_flush(false);
        l
    }
    /// Nobody is left.
    ///
    /// # Safety
    /// It is from [`open`](Self::open), and the main thread.
    pub(crate) unsafe fn close(l: *mut ObjectLists) {
        {
            let l = &*l;
            l.work_off(FORCED);
            l.work_off(DOOMED);
            if [ACTIVE, SLEEPING, FORCED, DOOMED].iter().any(|&which| l.count(which) != 0) {
                stop(b"object lists: the level ends with objects in it");
            }
        }
        let [forgotten, strangers] = [&FORGOTTEN, &STRANGERS].map(|n| n.load(Relaxed));
        if forgotten | strangers != 0 {
            say(format!("* object lists: since the start of the game {forgotten} objects were to be destroyed while others were and got forgotten, {strangers} were not in the list they should have been in"));
        }
        LEVELS.store(std::ptr::null_mut(), Release);
        drop(Box::from_raw(l));
    }
    /// The place where the level keeps who has which number, as long as the lists are there. 0: nobody
    pub(crate) fn numbers(&self) -> *const AtomicUsize {
        self.by_number.as_ptr()
    }
    pub(crate) fn count_all(&self) -> u32 {
        (self.count(ACTIVE) + self.count(SLEEPING)) as u32
    }
    /// The next one from here on for which this is true
    pub(crate) unsafe fn next(&self, at: &mut usize, is_it: impl Fn(Thing) -> bool) -> Option<Thing> {
        while *at < self.count_all() as usize {
            let object = thing(self.at_all(*at));
            *at += 1;
            if is_it(object) {
                return Some(object);
            }
        }
        None
    }
    /// `Destroy`
    pub(crate) unsafe fn delete(&self, object: Thing) {
        self.destroy(object.address() as Object)
    }
    /// `ProcessDestroyQueue`
    pub(crate) unsafe fn destroy_doomed(&self) {
        self.work_off(DOOMED);
    }
    /// `Create`: a new object of this section, or null
    pub(crate) unsafe fn create(&self, section: &CStr) -> Option<Thing> {
        let new = object_pool::create(section)?;
        self.push(SLEEPING, ObjectLists::here(new));
        Some(new)
    }
    /// The level ends, and nobody stays.
    pub(crate) unsafe fn leave(&self) {
        self.waits.store(false, Release);
        self.end_all();
    }
    /// `net_Export`: from the object at place `start` on into the packet, until one more of `max_size` could not fit. The next place
    pub(crate) unsafe fn write_states(&self, packet: *mut c_void, start: u32, max_size: u32) -> u32 {
        const ROOM: usize = 64;
        let (mut block, mut first, mut count) = ([0; ROOM], start, 0);
        let mut seen = self.changes.load(Acquire);
        let mut at = start;
        loop {
            // In blocks, because every single question costs a lock. If the lists have changed, the rest of a block could be gone.
            let now = self.changes.load(Acquire);
            if seen != now || at - first >= count {
                (seen, first) = (now, at);
                count = self.copy_all(at as usize, &mut block) as u32;
                if count == 0 {
                    return at + 1;
                }
            }
            let o = thing(block[(at - first) as usize]);
            if o.is_sent() && !o.goes() && max_size >= o.tells(&mut *packet.cast()) {
                return at + 1;
            }
            at += 1;
        }
    }
}

// ---- C interface, declared for C++ in src/xrEngine/xr_object_list.h -----------------------------
exports! {
    fn xr_rs_objects_set_number(l: *const ObjectLists, object: Object, there: bool) {
        if there && Thing::new(object as *mut c_void).is_none_or(|o| o.id() == u16::MAX) {
            stop(b"object lists: this object cannot have its number");
        }
        // demo_spectator can have 0xffff, which is in no list.
        (*l).set_number(object, if there { object } else { 0 });
    }
    fn xr_rs_objects_count(l: *const ObjectLists) -> u32 { (*l).count_all() }
    fn xr_rs_objects_at(l: *const ObjectLists, i: u32) -> Object {
        (*l).at_all(i as usize)
    }
    fn xr_rs_objects_destroy(l: *const ObjectLists, object: Object) {
        if object != 0 {
            (*l).destroy(object);
        }
    }
    fn xr_rs_objects_listen(who: *mut c_void, call: Told) { listen(false, who, call) }
    fn xr_rs_objects_listen_no_more(who: *mut c_void) { listen_no_more(false, who) }
}

/// `who` is told that an object goes, or, with `looks`, that one has another model.
pub(crate) fn listen(looks: bool, who: *mut c_void, call: Told) {
    let l = of_level().expect("somebody listens to a level that is not there");
    l.listeners[looks as usize].lock().unwrap_or_else(|e| e.into_inner()).push(Listener { who, call });
}
pub(crate) fn listen_no_more(looks: bool, who: *mut c_void) {
    let Some(l) = of_level() else { return };
    let mut list = l.listeners[looks as usize].lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = list.iter().position(|it| it.who == who) {
        list.swap_remove(i); // the last one takes its place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Packed as the engine's, so that the pointers are not aligned.
    #[repr(C, packed(4))]
    #[derive(Default)]
    struct Thing {
        props: u32,
        parent: Object,
        name: u64,
        class: u64,
        updated: u32,
        crow_since: u32,
    }
    const LAYOUT: Layout = Layout {
        props: 0,
        parent: 4,
        class: 20,
        updated: 28,
        crow_since: 32,
        active_bits: 0xff0000,
        destroy_bit: 1 << 26,
        crow_bit: 1 << 30,
    };

    fn steps() -> Steps {
        extern "C-unwind" fn one(_: Object) {}
        extern "C-unwind" fn two(_: Object, _: Object) {}
        Steps {
            frame: &7,
            begins: { extern "C-unwind" fn f(_: &Counts) {} f },
            update: one,
            forget: two,
            others_forget: { extern "C-unwind" fn f(_: &ObjectLists, _: Object) {} f },
            take_down: one,
            delete: one,
            unknown: one,
            child_goes: two,
            later: { extern "C-unwind" fn f(_: &ObjectLists) {} f },
            left: { extern "C-unwind" fn f(_: u32) {} f },
            left_over: { extern "C-unwind" fn f(_: Object, _: i32) {} f },
        }
    }

    fn things<const N: usize>() -> ([Box<Thing>; N], [Object; N]) {
        let mut t: [Box<Thing>; N] = std::array::from_fn(|_| Box::new(Thing { props: 1 << 16, ..Default::default() }));
        let a = std::array::from_fn(|i| &mut *t[i] as *mut Thing as Object);
        (t, a)
    }

    #[test]
    fn crows_of_all_threads_are_updated_once() {
        let (t, a) = things::<3>();
        let l = ObjectLists::new(LAYOUT, steps());
        a.iter().for_each(|&o| l.push(ACTIVE, o));
        LAYOUT.write(a[0], LAYOUT.props, 1 << 30 | 5);
        l.push(OTHER_CROWS, a[2]);
        l.push(CROWS, a[0]);
        assert_eq!(l.begin_update(false), Counts { crows: 2, active: 3, total: 3 });
        assert_eq!(*l.list(WORKLOAD), [a[0], a[2]]);
        assert_eq!((l.count(CROWS), l.count(OTHER_CROWS)), (0, 0));
        assert_eq!({ t[0].props }, 5);
        assert_eq!(({ t[0].crow_since }, { t[1].crow_since }), (u32::MAX, 0));
        l.begin_update(true);
        assert_eq!(l.count(WORKLOAD), 3);
    }

    #[test]
    fn more_crows_than_fit_without_a_lock() {
        let l = ObjectLists::new(LAYOUT, steps());
        let all: Vec<Object> = (1..=2 * Fresh::ROOM + 5).collect();
        all.iter().for_each(|&o| l.push(CROWS, o));
        assert_eq!(l.count(CROWS), all.len());
        assert_eq!(*l.list(CROWS), all);
        l.push(CROWS, 7);
        l.remove(7); // the first of the two, the last one comes in its place
        assert_eq!((l.count(CROWS), l.at(CROWS, 6)), (all.len(), 7));
    }

    #[test]
    fn parents_go_first_and_stop_at_one_that_sleeps() {
        let (_t, a) = things::<4>();
        for i in 0..3 {
            unsafe { ((a[i] + 4) as *mut Object).write_unaligned(a[i + 1]) };
        }
        let l = ObjectLists::new(LAYOUT, steps());
        let who = || l.who_needs_update(a[0], 7).collect::<Vec<_>>();
        assert_eq!(who(), a);
        LAYOUT.write(a[2], LAYOUT.props, 0);
        assert_eq!(who(), a[..2]);
        LAYOUT.write(a[0], LAYOUT.updated, 7);
        assert_eq!(who(), []);
    }

    #[test]
    #[should_panic(expected = "ring")]
    fn its_own_parent() {
        let (_t, a) = things::<1>();
        unsafe { ((a[0] + 4) as *mut Object).write_unaligned(a[0]) };
        LAYOUT.write(a[0], LAYOUT.updated, 1);
        unsafe { ObjectLists::new(LAYOUT, steps()).update_with_parents(a[0]) };
    }

    #[test]
    fn numbers() {
        let (_t, a) = things::<2>();
        let l = ObjectLists::new(LAYOUT, steps());
        a.iter().zip([0x20005, 0x2ffff]).for_each(|(&o, props)| LAYOUT.write(o, LAYOUT.props, props));
        a.iter().for_each(|&o| l.set_number(o, o));
        assert_eq!(l.by_number.iter().position(|o| o.load(Relaxed) == a[0]), Some(5));
        assert_eq!(l.by_number.iter().filter(|o| o.load(Relaxed) != 0).count(), 1);
    }

    #[test]
    fn the_end_of_a_level_keeps_the_order() {
        let (_t, a) = things::<4>();
        let l = ObjectLists::new(LAYOUT, steps());
        unsafe {
            l.doom(a[0], false);
            l.doom(a[1], false);
            l.destroy_in_order(true);
            l.doom(a[2], true);
        }
        assert_eq!((l.count(FORCED), l.list(DOOMED).to_vec()), (0, vec![a[1], a[0], a[2]]));
        l.destroy_in_order(false);
        assert_eq!(l.list(DOOMED).to_vec(), [a[2], a[0], a[1]]);
    }

    #[test]
    fn removal_and_children() {
        let (_t, a) = things::<4>();
        let l = ObjectLists::new(LAYOUT, steps());
        a.iter().for_each(|&o| l.push(SLEEPING, o));
        l.change(a[1], SLEEPING, ACTIVE);
        for i in 1..4 {
            unsafe { ((a[i] + 4) as *mut Object).write_unaligned(a[0]) };
        }
        LAYOUT.write(a[2], LAYOUT.props, 1 << 26);
        let mut next = 0;
        assert_eq!([(); 3].map(|_| l.next_child(a[0], &mut next)), [a[1], a[3], 0]);
        assert_eq!([0, 1, 2, 3, 4].map(|i| l.at_all(i)), [a[1], a[0], a[2], a[3], 0]);
        let mut some = [0; 2];
        assert_eq!([0, 1, 3, 4].map(|i| (l.copy_all(i, &mut some), some[0])), [(2, a[1]), (2, a[0]), (1, a[3]), (0, a[3])]);
        assert!(l.remove(a[1]) && l.remove(a[2]) && !l.remove(a[2]));
        assert_eq!((l.count(ACTIVE), l.count(SLEEPING)), (0, 2));
    }
}
