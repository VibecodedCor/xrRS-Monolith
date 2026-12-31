//! The update scheduler: decides which objects of the game think in this frame and for how long all
//! of them together may take. From `src/xrEngine/xrSheduler.cpp`.
//!
//! Objects are C++ and only a number here. Everything the scheduler wants from them goes through [`Host`].
//!
//! Some parts run on a second thread while the game registers and unregisters objects on the first,
//! and updated objects do that too. So no lock is held while an object is updated.
//!
//! A C++ exception that an object throws goes through here to whoever catches it. The guards
//! [`Part`] and [`Round`] then leave the lists as after an ordinary frame.

use crate::configs::log;
use crate::engine_cpp::{now, the};
use crate::engine_device::data;
use crate::game_settings::{SchedulerBatchSize, SchedulerLog};
use crate::stats::xr_rs_counted;
use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Release, Ordering::SeqCst};
use std::sync::{LazyLock, Mutex, MutexGuard};

use crate::math::scalar::{clamp, i_floor};

/// How much the time for scheduled objects changes per frame, in milliseconds.
const REACTION: f32 = 0.1;

/// Address of an `ISheduled`, 0 if it was unregistered.
pub type Object = usize;

/// `CSheduler::Item`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// `dwTimeForExecute`: not before this time
    pub next: u32,
    /// `dwTimeOfLastExecute`
    pub last: u32,
    pub object: Object,
}

/// `CSheduler::ItemReg`: an object that waits to be put in or taken out.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub add: u32,
    pub realtime: u32,
    pub object: Object,
}

/// What an object says before its update.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wishes {
    /// `shedule.t_min` and `t_max`, milliseconds
    pub min: u32,
    pub max: u32,
    /// `shedule_Scale()`: 0 for often, 1 for seldom
    pub scale: f32,
    /// `t_max` after `shedule_Scale()`
    pub max_now: u32,
}

/// What the scheduler asks of the game.
pub trait Host {
    /// The processor's clock, or 0 if time does not matter because the level is still loading.
    fn clock(&mut self, s: &Scheduler) -> u64;
    fn needed(&mut self, s: &Scheduler, object: Object) -> bool;
    fn wishes(&mut self, s: &Scheduler, object: Object) -> Wishes;
    fn update(&mut self, s: &Scheduler, object: Object, elapsed: u32);
    /// The object has left during this part of the frame and is about to be asked and updated all the
    /// same. `destroyed`: it does not exist any more.
    fn left_already(&mut self, _object: Object, _destroyed: bool) {}
}

/// Faults of the C++ that are the same here, counted to see whether they happen in the game.
#[derive(Default)]
struct Faults {
    /// Updated after leaving in the same part of the frame
    left: AtomicU32,
    /// Of these, already destroyed
    destroyed: AtomicU32,
    /// Listed twice after leaving and joining in one frame
    twice: AtomicU32,
    /// Parts of a frame that began while another was running. The engine never does that: the main
    /// thread is done with the realtime objects before it starts the thread for the others, and
    /// waits for that one before the next frame.
    overlaps: AtomicU32,
}

// ---- the heap ----------------------------------------------------------------------------------
// The algorithms of std::push_heap, pop_heap and make_heap, the same in Microsoft's and GNU's
// library. They decide who goes first among objects with the same time.

/// `Item::operator<`: the top of the heap is the one that is due first.
fn less(a: &Item, b: &Item) -> bool {
    a.next > b.next
}

fn sift_up(heap: &mut [Item], mut hole: usize, top: usize, value: Item) {
    while hole > top {
        let parent = (hole - 1) / 2;
        if !less(&heap[parent], &value) {
            break;
        }
        heap[hole] = heap[parent];
        hole = parent;
    }
    heap[hole] = value;
}

/// Moves the hole at `top` down to the bottom, then `value` up from there.
fn sift_down(heap: &mut [Item], top: usize, value: Item) {
    let len = heap.len();
    let mut hole = top;
    while 2 * hole + 2 < len {
        let mut child = 2 * hole + 2;
        if less(&heap[child], &heap[child - 1]) {
            child -= 1;
        }
        heap[hole] = heap[child];
        hole = child;
    }
    if 2 * hole + 2 == len {
        heap[hole] = heap[len - 1];
        hole = len - 1;
    }
    sift_up(heap, hole, top, value);
}

pub fn push_heap(heap: &mut Vec<Item>, item: Item) {
    heap.push(item);
    let last = heap.len() - 1;
    sift_up(heap, last, 0, item);
}

pub fn pop_heap(heap: &mut Vec<Item>) -> Option<Item> {
    let last = heap.pop()?;
    let Some(&first) = heap.first() else {
        return Some(last);
    };
    sift_down(heap, 0, last);
    Some(first)
}

pub fn make_heap(heap: &mut [Item]) {
    for top in (0..heap.len() / 2).rev() {
        sift_down(heap, top, heap[top]);
    }
}

// ---- the scheduler -----------------------------------------------------------------------------

/// `CSheduler`
#[derive(Default)]
pub struct Scheduler {
    /// `ItemsRT`: updated every frame, in this order
    realtime: Mutex<Vec<Item>>,
    /// `Items`: a heap of the others
    items: Mutex<Vec<Item>>,
    /// `Registration`
    requests: Mutex<Vec<Request>>,
    /// `m_current_step_obj`: the scheduled object that is being updated
    current: AtomicUsize,
    in_step: AtomicBool,
    in_realtime: AtomicBool,
    terminating: AtomicBool,
    /// Objects that wait to be taken out, and whether they are destroyed
    leaving: Mutex<HashMap<Object, bool>>,
    /// Up when there may be one. Nearly always there is none, and then nobody looks.
    any_leaves: AtomicBool,
    faults: Faults,
    /// How many parts of a frame are running
    running: AtomicU32,
    /// Kept for their memory
    lists: Mutex<[Vec<Item>; 2]>,
    /// Only the thread that runs the part of the frame uses it
    budget: Mutex<Budget>,
}

/// The engine's only one. It lives as long as the program, because global objects of C++ leave it after `WinMain`, and
/// join it before.
static ENGINES: LazyLock<Scheduler> = LazyLock::new(Scheduler::default);

/// A part of a frame that is running. Ends it however it ends.
struct Part<'a> {
    s: &'a Scheduler,
    /// Up while objects are updated
    busy: Option<&'a AtomicBool>,
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        if let Some(busy) = self.busy {
            busy.store(false, SeqCst);
        }
        self.s.running.fetch_sub(1, SeqCst);
    }
}

/// The objects taken out of the heap for one step. Puts them back however the step ends.
struct Round<'a> {
    s: &'a Scheduler,
    batch: Vec<Item>,
    processed: Vec<Item>,
    /// How many of the batch had their turn
    done: usize,
}

impl Drop for Round<'_> {
    fn drop(&mut self) {
        let Round { s, batch, processed, done } = self;
        s.current.store(0, SeqCst);
        if !batch.is_empty() {
            let mut items = lock(&s.items);
            let back = processed.iter().chain(&batch[*done..]).copied();
            let k = processed.len() + batch.len() - *done;
            if k < 256 || k < items.len() >> 4 {
                back.for_each(|t| push_heap(&mut items, t));
            } else {
                items.extend(back);
                make_heap(&mut items);
            }
        }
        *lock(&s.lists) = [core::mem::take(batch), core::mem::take(processed)];
    }
}

/// What a step of scheduled updates starts from.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// `Device.dwTimeGlobal`
    pub time: u32,
    /// The most objects to take
    pub batch: u32,
    /// The processor's clock now, and its ticks per second
    pub start: u64,
    pub frequency: u64,
}

/// `psShedulerCurrent` and `psShedulerTarget`: milliseconds per frame for scheduled objects.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub current: f32,
    pub target: f32,
}

impl Default for Budget {
    fn default() -> Self {
        Budget { current: 10.0, target: 10.0 }
    }
}

/// For the log
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub limit: u64,
    pub items: u32,
    pub batch: u32,
    pub done: u32,
    /// The target before and after the step
    pub target: [f32; 2],
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds until the next update.
fn interval(w: &Wishes) -> u32 {
    let min = w.min.max(30);
    let max = (1000 + w.max) / 2;
    let wanted = min.wrapping_add(i_floor(max.wrapping_sub(min) as f32 * w.scale) as u32);
    // clamp() of the engine: the lower bound wins if it is above the other.
    if wanted < min {
        min
    } else if wanted > max {
        max
    } else {
        wanted
    }
}

impl Scheduler {
    /// `Initialize`
    pub fn initialize(&self) {
        self.current.store(0, SeqCst);
        self.in_step.store(false, SeqCst);
        self.in_realtime.store(false, SeqCst);
        self.terminating.store(false, SeqCst);
    }

    /// `Destroy`
    pub fn destroy(&self) {
        self.terminating.store(true, SeqCst);
        lock(&self.requests).clear();
        self.nobody_leaves();
        lock(&self.realtime).clear();
        lock(&self.items).clear();
    }

    /// `Register`: from the next frame or the end of this one on.
    pub fn register(&self, object: Object, realtime: bool) {
        // A new object may have the address of one that is gone.
        if self.any_leaves.load(SeqCst) {
            lock(&self.leaving).remove(&object);
        }
        lock(&self.requests).push(Request { add: 1, realtime: realtime as u32, object });
    }

    /// The first part of `Unregister`: waits until another thread is done updating the object.
    pub fn wait_for(&self, object: Object) {
        let mut spins = 0u32;
        while self.current.load(SeqCst) == object {
            spins += 1;
            if spins % 16 == 0 {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        }
    }

    /// The rest of `Unregister`
    pub fn unregister(&self, object: Object, realtime: bool) {
        let busy = if realtime { &self.in_realtime } else { &self.in_step };
        if !busy.load(SeqCst) && self.remove(object, realtime) {
            return;
        }
        let mut leaving = lock(&self.leaving);
        leaving.entry(object).or_insert(false);
        self.any_leaves.store(true, SeqCst);
        drop(leaving);
        lock(&self.requests).push(Request { add: 0, realtime: realtime as u32, object });
    }

    /// The object is being destroyed and has unregistered itself. Only for counting.
    pub fn destroyed(&self, object: Object) {
        if !self.any_leaves.load(SeqCst) {
            return;
        }
        if let Some(gone) = lock(&self.leaving).get_mut(&object) {
            *gone = true;
        }
    }

    fn nobody_leaves(&self) {
        let mut leaving = lock(&self.leaving);
        leaving.clear();
        self.any_leaves.store(false, SeqCst);
    }

    /// Counts an object that has left but gets its turn.
    fn count_left(&self, host: &mut impl Host, object: Object) {
        if !self.any_leaves.load(SeqCst) {
            return;
        }
        let gone = lock(&self.leaving).get(&object).copied();
        if let Some(gone) = gone {
            self.faults.left.fetch_add(1, SeqCst);
            self.faults.destroyed.fetch_add(gone as u32, SeqCst);
            host.left_already(object, gone);
        }
    }

    /// `internal_Unregister`
    fn remove(&self, object: Object, realtime: bool) -> bool {
        if realtime {
            let mut list = lock(&self.realtime);
            let found = list.iter().position(|t| t.object == object);
            if let Some(i) = found {
                list.remove(i);
            }
            return found.is_some();
        }
        if self.current.compare_exchange(object, 0, SeqCst, SeqCst).is_ok() {
            return true;
        }
        let mut list = lock(&self.items);
        let found = list.iter_mut().find(|t| t.object == object);
        found.map(|t| t.object = 0).is_some()
    }

    /// Begins a part of a frame.
    fn part<'a>(&'a self, busy: Option<&'a AtomicBool>) -> Part<'a> {
        if self.running.fetch_add(1, SeqCst) != 0 {
            self.faults.overlaps.fetch_add(1, SeqCst);
        }
        if let Some(busy) = busy {
            busy.store(true, SeqCst);
        }
        Part { s: self, busy }
    }

    /// `internal_Registration`: carries out the last request for each object, in the order these
    /// came in.
    pub fn carry_out_requests(&self, time: u32) {
        let _part = self.part(None);
        let requests = std::mem::take(&mut *lock(&self.requests));
        if self.any_leaves.load(SeqCst) {
            self.nobody_leaves();
        }
        if requests.is_empty() {
            return;
        }
        let mut last = HashMap::with_capacity(requests.len());
        // Objects whose request to leave is overruled by a later one
        let mut stayed = Vec::new();
        for (i, r) in requests.iter().enumerate() {
            if last.insert(r.object, i).is_some_and(|before: usize| requests[before].add == 0) && r.add != 0 {
                stayed.push(r.object);
            }
        }
        for (i, r) in requests.iter().enumerate() {
            if last[&r.object] != i {
                continue;
            }
            if r.add != 0 && stayed.contains(&r.object) {
                let listed = |list: &Mutex<Vec<Item>>| lock(list).iter().any(|t| t.object == r.object);
                if listed(&self.realtime) || listed(&self.items) {
                    self.faults.twice.fetch_add(1, SeqCst);
                }
            }
            let item = Item { next: time, last: time, object: r.object };
            match (r.add != 0, r.realtime != 0) {
                (true, true) => lock(&self.realtime).push(item),
                (true, false) => push_heap(&mut lock(&self.items), item),
                (false, realtime) => {
                    self.remove(r.object, realtime);
                }
            }
        }
    }

    /// `UpdateRT`
    pub fn update_realtime(&self, host: &mut impl Host, time: u32) {
        let _part = self.part(Some(&self.in_realtime));
        let at = |i: usize| lock(&self.realtime).get(i).copied();
        let mut i = 0;
        while let Some(t) = at(i) {
            self.count_left(host, t.object);
            if host.needed(self, t.object) {
                host.update(self, t.object, time.wrapping_sub(t.last));
            }
            // Whichever is there now: an object may have changed the order.
            if let Some(t) = lock(&self.realtime).get_mut(i) {
                t.last = time;
            }
            i += 1;
        }
    }

    /// `UpdateDeferred`
    pub fn update_scheduled(&self, host: &mut impl Host, frame: &Frame, budget: &mut Budget) -> Report {
        // Parts of a millisecond count, too.
        let limit = frame.start.wrapping_add((frame.frequency as f64 * f64::from(budget.current) / 1000.0 + 0.5) as u64);
        let _part = self.part(Some(&self.in_step));
        self.step(host, frame, limit, &mut budget.target)
    }

    /// `ProcessStep`
    fn step(&self, host: &mut impl Host, frame: &Frame, limit: u64, target: &mut f32) -> Report {
        let before = *target;
        let [mut batch, mut processed] = std::mem::take(&mut *lock(&self.lists));
        batch.clear();
        processed.clear();
        let mut round = Round { s: self, batch, processed, done: 0 };

        // The C++ keeps the list locked while it asks the game. Here nobody has to wait for the game,
        // so another thread may change the list between two looks at it.
        let count = lock(&self.items).len();
        let due = |t: &Item| t.next < frame.time;
        let mut has_looked = false;
        loop {
            // Only the clock is asked with the list locked. It asks nothing back.
            let mut items = lock(&self.items);
            let Some(top) = items.first().copied().filter(due) else { break };
            // It looks at one at least, or the others would never have their turn when there is no time.
            if round.batch.len() >= frame.batch as usize || has_looked && host.clock(self) >= limit {
                break;
            }
            pop_heap(&mut items);
            has_looked = true;
            drop(items);
            if top.object == 0 {
                continue;
            }
            // Before the game is asked, so that an object that throws comes back.
            round.batch.push(top);
            // An object that needs no updates leaves for good.
            if !host.needed(self, top.object) {
                round.batch.pop();
            }
        }

        let mut is_late = false;
        for i in 0..round.batch.len() {
            if self.terminating.load(SeqCst) {
                break;
            }
            // One has its turn, though to choose has taken all of the time.
            if host.clock(self) >= limit {
                if !is_late {
                    *target += REACTION * 3.0;
                    is_late = true;
                }
                if round.done > 0 {
                    break;
                }
            }
            let t = round.batch[i];
            self.current.store(t.object, Release);
            self.count_left(host, t.object);
            let elapsed = frame.time.wrapping_sub(t.last);
            let wishes = host.wishes(self, t.object);
            // Before the update, so that an object that throws has had its turn.
            round.done += 1;
            round.processed.push(Item {
                next: frame.time.wrapping_add(interval(&wishes)),
                last: frame.time,
                object: t.object,
            });
            host.update(self, t.object, elapsed.clamp(1, wishes.max_now.max(1000)));
            self.current.store(0, Release);
        }
        // Always try to get by with less.
        *target -= REACTION;

        let report = Report { limit, items: count as u32, batch: round.batch.len() as u32, done: round.done as u32, target: [before, *target] };
        drop(round);
        report
    }

    /// `UpdateFinalize`
    pub fn finalize(&self, time: u32, budget: &mut Budget) {
        budget.target = clamp(budget.target, 3.0, 66.0);
        budget.current = 0.9 * budget.current + 0.1 * budget.target;
        self.carry_out_requests(time);
    }

    /// Milliseconds for scheduled objects, to look at and to change. For the test rig.
    pub fn budget(&self) -> MutexGuard<'_, Budget> {
        lock(&self.budget)
    }

    /// Copies of the scheduled objects, the realtime ones and the requests. For the test rig.
    pub fn lists(&self) -> (Vec<Item>, Vec<Item>, Vec<Request>) {
        (lock(&self.items).clone(), lock(&self.realtime).clone(), lock(&self.requests).clone())
    }

    /// Whether a part of a frame is in the middle of updating objects. For the test rig.
    pub fn updating(&self) -> bool {
        self.in_step.load(SeqCst) || self.in_realtime.load(SeqCst)
    }
}

/// The scheduler of the engine.
pub fn engines() -> &'static Scheduler {
    &ENGINES
}

// ---- the engine's ------------------------------------------------------------------------------
/// The table of an `ISheduled`, in the order of its functions. A program of another compiler has two for the destructor.
#[repr(C)]
pub(crate) struct Table {
    delete: [*const c_void; if cfg!(windows) { 1 } else { 2 }],
    scale: unsafe extern "C-unwind" fn(Object) -> f32,
    update: unsafe extern "C-unwind" fn(Object, u32),
    name: *const c_void,
    needed: unsafe extern "C-unwind" fn(Object) -> bool,
}
impl Table {
    /// Of a thing of Rust that is always updated, as often as its range says
    pub(crate) const fn always(update: Update) -> Table {
        unsafe extern "C-unwind" fn scale(_: Object) -> f32 {
            0.0
        }
        unsafe extern "C-unwind" fn needed(_: Object) -> bool {
            true
        }
        Table::new(scale, update, needed)
    }
}
/// An `ISheduled` as far as the scheduler knows it
#[repr(C)]
pub(crate) struct Planned {
    table: *const Table,
    /// `shedule`: 14 bits each for `t_min` and `t_max`, then flags
    range: u32,
}
impl Planned {
    /// Asks these from now on.
    pub(crate) unsafe fn set_table(it: *mut Planned, table: &'static Table) {
        (*it).table = table;
    }
    /// `shedule_register`, `shedule_unregister`. `always`: in every frame
    ///
    /// # Safety
    /// It is there until it is not in the list any more.
    pub(crate) unsafe fn plan(it: *mut Planned, on: bool, always: bool) {
        let object = it as Object;
        let range = &raw mut (*it).range;
        if on {
            range.write_unaligned(range.read_unaligned() & !REALTIME | if always { REALTIME } else { 0 });
            xr_rs_scheduler_register(object, always as i32);
        } else {
            xr_rs_scheduler_unregister(object, (range.read_unaligned() & REALTIME != 0) as i32);
        }
    }
    /// What [`set_pace`](Planned::set_pace) has set
    ///
    /// # Safety
    /// It is there.
    pub(crate) unsafe fn pace(it: *const Planned) -> [u32; 2] {
        let range = (&raw const (*it).range).read_unaligned();
        [range & (1 << 14) - 1, range >> 14 & (1 << 14) - 1]
    }
    /// `t_min` and `t_max`: the milliseconds between two times that it thinks, at least and at most
    ///
    /// # Safety
    /// It is there.
    pub(crate) unsafe fn set_pace(it: *mut Planned, least: u32, most: u32) {
        const PART: u32 = (1 << 14) - 1;
        let range = &raw mut (*it).range;
        range.write_unaligned(range.read_unaligned() & !(PART | PART << 14) | least & PART | (most & PART) << 14);
    }
}
/// `b_RT`
const REALTIME: u32 = 1 << 28;
type Scale = unsafe extern "C-unwind" fn(Object) -> f32;
type Update = unsafe extern "C-unwind" fn(Object, u32);
type Needed = unsafe extern "C-unwind" fn(Object) -> bool;
impl Table {
    /// Of something that is only Rust's. Nobody deletes it or asks for its name.
    pub(crate) const fn new(scale: Scale, update: Update, needed: Needed) -> Self {
        Self { delete: [core::ptr::null(); if cfg!(windows) { 1 } else { 2 }], scale, update, name: core::ptr::null(), needed }
    }
}
// SAFETY: functions
unsafe impl Sync for Table {}
impl Planned {
    /// `min` and `max` in milliseconds
    pub(crate) const fn new(table: &'static Table, min: u32, max: u32) -> Self {
        Self { table, range: min & 0x3fff | (max & 0x3fff) << 14 }
    }
}

/// The objects of the game. What one throws goes through here, and the guards put the lists in order.
struct Engine;
// SAFETY of the calls: `Scheduler` only names objects that the game has registered.
impl Engine {
    unsafe fn of<'a>(object: Object) -> &'a Table {
        &*(*(object as *const Planned)).table
    }
    fn range(object: Object) -> [u32; 2] {
        let range = unsafe { (&raw const (*(object as *const Planned)).range).read() };
        [range & 0x3fff, range >> 14 & 0x3fff]
    }
}
impl Host for Engine {
    /// 0 while a level loads: then the updates may take as long as they want.
    fn clock(&mut self, _: &Scheduler) -> u64 {
        if unsafe { (*data()).hidden_left } == 0 { now() } else { 0 }
    }
    fn needed(&mut self, _: &Scheduler, object: Object) -> bool {
        unsafe { (Self::of(object).needed)(object) }
    }
    fn wishes(&mut self, _: &Scheduler, object: Object) -> Wishes {
        let [min, max] = Self::range(object);
        let scale = unsafe { (Self::of(object).scale)(object) };
        Wishes { min, max, scale, max_now: Self::range(object)[1] }
    }
    fn update(&mut self, _: &Scheduler, object: Object, elapsed: u32) {
        unsafe { (Self::of(object).update)(object, elapsed) }
    }
    /// Said before the object is touched, so that the log has it if the game crashes on it.
    fn left_already(&mut self, object: Object, destroyed: bool) {
        static TOLD: AtomicU32 = AtomicU32::new(0);
        if TOLD.fetch_add(1, SeqCst) < 10 {
            let destroyed = if destroyed { ", is destroyed," } else { "" };
            log(format!("~ xr_rs: scheduler: object {object:#x} has left in this frame{destroyed} and is updated all the same, as in the C++").as_bytes());
        }
    }
}

fn time() -> u32 {
    unsafe { (*data()).time.global_ms }
}

/// A script wants everybody to be updated, however long it takes: `IGame_Level::schedulerFlush`
static FLUSHES: AtomicBool = AtomicBool::new(false);

pub(crate) fn begin() {
    ENGINES.initialize();
}
pub(crate) fn end() {
    ENGINES.destroy();
    let f = &ENGINES.faults;
    let [left, destroyed, twice, overlaps] = [&f.left, &f.destroyed, &f.twice, &f.overlaps].map(|n| n.load(SeqCst));
    if left | twice | overlaps != 0 {
        log(format!("* xr_rs: update scheduler: {left} updates of objects that had left in the same frame, {destroyed} of them destroyed; {twice} objects listed twice; {overlaps} parts of a frame overlapped").as_bytes());
    }
}
/// `UpdateDeferred` and `UpdateFinalize`
pub(crate) fn update_planned() {
    let frame = Frame {
        time: time(),
        batch: if FLUSHES.load(SeqCst) { 65536 } else { SchedulerBatchSize.get() as u32 },
        start: now(),
        frequency: the().counter().per_second,
    };
    let mut budget = *ENGINES.budget(); // not locked while the game is called
    let r = ENGINES.update_scheduled(&mut Engine, &frame, &mut budget);
    *ENGINES.budget() = budget;
    if SchedulerLog.get() != 0 && r.batch != 0 {
        let Report { limit, items, batch, done, target: [before, after] } = r;
        let Frame { start, frequency, .. } = frame;
        log(format!("Sheduler: cycles_start[{start}] cycles_limit[{limit}] qpc_freq[{frequency}] Target[{before:.6}] NewTarget[{after:.6}] ItemsCount[{items}] ItemsBatch[{batch}], ItemsActuallyProcessed [{done}]").as_bytes());
    }
    ENGINES.finalize(time(), &mut budget);
    *ENGINES.budget() = budget;
    // SAFETY: only this is counted here, and only by the thread that updates.
    let counted = unsafe { &mut *xr_rs_counted.as_ptr() };
    counted.scheduler_load = budget.current;
    counted.scheduler.stop();
}
/// A whole frame of the scheduler
pub(crate) fn update() {
    xr_rs_scheduler_begin_update();
    xr_rs_scheduler_update_realtime();
    update_planned();
}

// ---- C interface, declared for C++ in src/xrEngine/ISheduled.h ----------------------------------
#[no_mangle]
pub extern "C" fn xr_rs_scheduler_register(object: Object, realtime: i32) {
    ENGINES.register(object, realtime != 0);
}
#[no_mangle]
pub extern "C" fn xr_rs_scheduler_unregister(object: Object, realtime: i32) {
    ENGINES.wait_for(object);
    ENGINES.unregister(object, realtime != 0);
}
#[no_mangle]
pub extern "C" fn xr_rs_scheduler_destroyed(object: Object) {
    ENGINES.destroyed(object);
}
#[no_mangle]
pub extern "C" fn xr_rs_scheduler_flush(on: bool) {
    FLUSHES.store(on, SeqCst);
}
/// Whoever was registered since the last frame takes part from now on.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_scheduler_begin_update() {
    // SAFETY: as in `update_planned`
    unsafe { &mut *xr_rs_counted.as_ptr() }.scheduler.start();
    ENGINES.carry_out_requests(time());
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_scheduler_update_realtime() {
    ENGINES.update_realtime(&mut Engine, time());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Game {
        updated: Vec<(Object, u32)>,
        /// Ticks per question about the time
        cost: u64,
        now: u64,
        then: Vec<(Object, Request)>,
    }

    impl Host for Game {
        fn clock(&mut self, _: &Scheduler) -> u64 {
            self.now += self.cost;
            self.now
        }
        fn needed(&mut self, _: &Scheduler, object: Object) -> bool {
            object != 99
        }
        fn wishes(&mut self, _: &Scheduler, _: Object) -> Wishes {
            Wishes { min: 20, max: 1000, scale: 0.5, max_now: 1000 }
        }
        fn update(&mut self, s: &Scheduler, object: Object, elapsed: u32) {
            self.updated.push((object, elapsed));
            for (_, r) in self.then.iter().filter(|t| t.0 == object) {
                if r.add != 0 {
                    s.register(r.object, r.realtime != 0);
                } else {
                    s.unregister(r.object, r.realtime != 0);
                }
            }
        }
    }

    const FRAME: Frame = Frame { time: 100, batch: 256, start: 0, frequency: 1000 };
    const BUDGET: Budget = Budget { current: 10.0, target: 10.0 };

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!([size_of::<Wishes>(), size_of::<Planned>()], [16, 16]);
    }

    #[test]
    fn due_objects_are_updated_once() {
        let (s, mut game) = (Scheduler::default(), Game::default());
        for object in [1, 2, 99] {
            s.register(object, false);
        }
        s.register(5, true);
        s.carry_out_requests(40);
        let mut budget = BUDGET;
        s.update_realtime(&mut game, 100);
        s.update_scheduled(&mut game, &FRAME, &mut budget);
        assert_eq!(game.updated.len(), 3);
        assert_eq!(game.updated[0], (5, 60));
        // 30 to 1000 ms, half way; the object that needs no updates is gone.
        assert_eq!(lock(&s.items).iter().map(|t| (t.next, t.last)).collect::<Vec<_>>(), [(615, 100); 2]);
        s.update_scheduled(&mut game, &FRAME, &mut budget);
        assert_eq!(game.updated.len(), 3);
        assert_eq!(budget.target, 10.0 - 0.1 - 0.1);
    }

    #[test]
    fn stops_when_the_time_is_up() {
        let (s, mut game) = (Scheduler::default(), Game { cost: 1, ..Game::default() });
        (1..=9).for_each(|object| s.register(object, false));
        s.carry_out_requests(0);
        let mut budget = BUDGET;
        // 8 questions while collecting, the 9th before the first update, the 10th before the second.
        let report = s.update_scheduled(&mut game, &FRAME, &mut budget);
        assert_eq!((report.limit, report.batch, report.done), (10, 9, 1));
        assert_eq!(lock(&s.items).len(), 9);
        assert!(budget.target > 10.0);
    }

    #[test]
    fn one_has_its_turn_without_any_time() {
        let (s, mut game) = (Scheduler::default(), Game { cost: 100, ..Game::default() });
        (1..=3).for_each(|object| s.register(object, false));
        s.carry_out_requests(0);
        let mut budget = BUDGET;
        for turn in 1..=3 {
            let report = s.update_scheduled(&mut game, &FRAME, &mut budget);
            assert_eq!((report.batch, report.done, game.updated.len()), (1, 1, turn));
        }
        assert!((budget.target - 10.6).abs() < 1e-4, "{}", budget.target);
    }

    #[test]
    fn parts_of_a_millisecond_count() {
        let mut budget = Budget { current: 3.25, target: 10.0 };
        let frame = Frame { frequency: 1_000_000, start: 5, ..FRAME };
        assert_eq!(Scheduler::default().update_scheduled(&mut Game::default(), &frame, &mut budget).limit, 3255);
    }

    #[test]
    fn objects_unregister_others_while_updated() {
        let s = Scheduler::default();
        let mut game = Game::default();
        game.then.push((1, Request { add: 0, realtime: 0, object: 2 }));
        game.then.push((1, Request { add: 0, realtime: 1, object: 5 }));
        s.register(1, false);
        s.register(2, false);
        s.register(5, true);
        s.carry_out_requests(0);
        let mut budget = BUDGET;
        s.update_scheduled(&mut game, &FRAME, &mut budget);
        // The realtime object left at once, the other waits for the end of the frame.
        assert_eq!((lock(&s.realtime).len(), lock(&s.requests).len()), (0, 1));
        s.finalize(100, &mut budget);
        assert_eq!(lock(&s.items).iter().filter(|t| t.object == 2).count(), 0);
    }

    fn counts_of(s: &Scheduler, counts: &mut [u32; 4]) {
        let f = &s.faults;
        *counts = [&f.left, &f.destroyed, &f.twice, &f.overlaps].map(|n| n.load(SeqCst));
    }

    /// Two faults of the C++: they stay, but are counted.
    #[test]
    fn faults_are_counted() {
        let s = Scheduler::default();
        let mut game = Game::default();
        game.then.push((1, Request { add: 0, realtime: 0, object: 2 }));
        s.register(1, false);
        s.register(2, false);
        s.carry_out_requests(0);
        let mut counts = [0; 4];
        s.update_scheduled(&mut game, &FRAME, &mut BUDGET.clone());
        counts_of(&s, &mut counts);
        assert_eq!((game.updated.len(), counts), (2, [1, 0, 0, 0]));
        s.destroyed(2);
        assert_eq!(lock(&s.leaving).get(&2), Some(&true));
        s.register(2, false);
        s.carry_out_requests(100);
        counts_of(&s, &mut counts);
        assert_eq!((lock(&s.items).len(), counts), (3, [1, 0, 1, 0]));
        // Leaving and coming back in different frames is fine.
        s.unregister(1, false);
        s.register(1, false);
        s.carry_out_requests(100);
        counts_of(&s, &mut counts);
        assert_eq!(counts, [1, 0, 1, 0]);
    }

    #[test]
    fn overlaps_are_counted() {
        struct Nested;
        impl Host for Nested {
            fn clock(&mut self, _: &Scheduler) -> u64 {
                0
            }
            fn needed(&mut self, _: &Scheduler, _: Object) -> bool {
                true
            }
            fn wishes(&mut self, _: &Scheduler, _: Object) -> Wishes {
                Wishes::default()
            }
            fn update(&mut self, s: &Scheduler, _: Object, _: u32) {
                s.carry_out_requests(0);
            }
        }
        let s = Scheduler::default();
        s.register(1, false);
        s.carry_out_requests(0);
        s.update_realtime(&mut Nested, 100);
        s.finalize(100, &mut BUDGET.clone());
        assert_eq!(s.faults.overlaps.load(SeqCst), 0);
        s.update_scheduled(&mut Nested, &FRAME, &mut BUDGET.clone());
        assert_eq!((s.faults.overlaps.load(SeqCst), s.running.load(SeqCst)), (1, 0));
    }
}
