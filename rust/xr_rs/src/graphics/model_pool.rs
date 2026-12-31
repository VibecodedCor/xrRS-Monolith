//! The model pool, `CModelPool` in `src/Layers/xrRender/ModelPool.cpp`: which models are loaded and
//! how many copies of each are in use, which copy was made of which model, which copies are free to be
//! used again, and which are to be deleted later. Here a [`Visual`] is only a number, its address. Several threads load and give back models at the same time.

use super::model::{self, Visual};
use super::resources::Quick;
use crate::core_code::stream::Reader;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

type Address = usize;

struct Base {
    model: Address,
    uses: u32,
}

/// The models that all copies are made of.
#[derive(Default)]
pub struct Bases {
    by_name: HashMap<CString, Base, Quick>,
    /// Also gives the order in which they are listed and deleted.
    names: BTreeMap<Address, CString>,
}

impl Bases {
    pub fn find(&self, name: &CStr) -> Option<Address> {
        self.by_name.get(name).map(|b| b.model)
    }

    /// The same for somebody who makes a copy of it, which is another use.
    pub fn find_to_copy(&mut self, name: &CStr) -> Option<Address> {
        let base = self.by_name.get_mut(name)?;
        base.uses = base.uses.wrapping_add(1);
        Some(base.model)
    }

    /// For somebody who makes a copy of it. If another thread has loaded the same model meanwhile, that one gets another use and is
    /// returned.
    pub fn register(&mut self, name: &CStr, model: Address) -> Address {
        if let Some(base) = self.by_name.get_mut(name) {
            base.uses = base.uses.wrapping_add(1);
            return base.model;
        }
        self.by_name.insert(name.into(), Base { model, uses: 1 });
        self.names.insert(model, name.into());
        model
    }

    /// Somebody has copied a model. Parts of models are copied too, and are not in here.
    pub fn add_use(&mut self, model: Address) {
        if let Some(base) = self.names.get(&model).and_then(|n| self.by_name.get_mut(n)) {
            base.uses = base.uses.wrapping_add(1);
        }
    }

    /// A copy is gone. Returns the model if that was the last one and it is to go too: always if `is_complete`,
    /// else only those with a `#` in their name.
    pub fn end_use(&mut self, name: &CStr, is_complete: bool) -> Option<Address> {
        let base = self.by_name.get_mut(name)?;
        if !is_complete && !name.to_bytes().contains(&b'#') {
            base.uses = base.uses.saturating_sub(1);
            return None;
        }
        base.uses = base.uses.wrapping_sub(1);
        if base.uses != 0 {
            return None;
        }
        let model = base.model;
        self.by_name.remove(name);
        self.names.remove(&model);
        Some(model)
    }

    /// All of them by address.
    pub fn list(&self) -> impl Iterator<Item = (&CStr, Address, u32)> {
        self.names.iter().map(|(&model, name)| (name.as_c_str(), model, self.by_name[name].uses))
    }

}

/// The copies.
#[derive(Default)]
pub struct Copies {
    names: BTreeMap<Address, CString>,
    /// Those that nobody uses, the one that has waited longest first.
    free: BTreeMap<CString, VecDeque<Address>>,
}

impl Copies {
    pub fn enter(&mut self, model: Address, name: &CStr) {
        self.names.entry(model).or_insert_with(|| name.into());
    }

    pub fn has(&self, model: Address) -> bool {
        self.names.contains_key(&model)
    }

    pub fn put_back(&mut self, model: Address) {
        if let Some(name) = self.names.get(&model) {
            self.free.entry(name.clone()).or_default().push_back(model);
        }
    }

    pub fn take(&mut self, name: &CStr) -> Option<Address> {
        let list = self.free.get_mut(name)?;
        let model = list.pop_front();
        if list.is_empty() {
            self.free.remove(name);
        }
        model
    }

    pub fn has_free(&self, name: &CStr) -> bool {
        self.free.contains_key(name)
    }

    /// One after the other by name, for emptying the pool.
    pub fn take_any(&mut self) -> Option<Address> {
        let mut first = self.free.first_entry()?;
        let model = first.get_mut().pop_front();
        if first.get().is_empty() {
            first.remove();
        }
        model
    }

    pub fn first(&self) -> Option<Address> {
        self.names.keys().next().copied()
    }

    /// Returns its name.
    pub fn forget(&mut self, model: Address) -> Option<CString> {
        self.names.remove(&model)
    }

    /// All of them by address, and whether there is a free one of that name.
    pub fn list(&self) -> impl Iterator<Item = (&CStr, Address, u32)> {
        self.names.iter().map(|(&model, name)| (name.as_c_str(), model, self.has_free(name) as u32))
    }
}

/// Models that are not deleted at once.
#[derive(Default)]
pub struct Later {
    models: Vec<Address>,
}

/// Why a model is not deleted at once.
#[derive(Clone, Copy, PartialEq)]
pub enum Wait {
    /// A picture is being drawn, perhaps with it. The game says that only once for each model.
    Picture,
    /// The game has asked for it, and may do so more than once.
    Asked,
}

impl Later {
    fn add(&mut self, model: Address, wait: Wait) {
        if wait == Wait::Picture || !self.models.contains(&model) {
            self.models.push(model);
        }
    }
}

// What a thread is doing right now
thread_local! {
    /// The copies of a base model that goes go too, and are not kept for later.
    static DISCARDS: Cell<bool> = const { Cell::new(false) };
    /// The parts of a base model are not copied for it.
    static LOADS_BASE: Cell<bool> = const { Cell::new(false) };
}

/// All of it. Locks are held only while something is looked up, never while a model is worked on, so
/// that what has parts of its own can come back for them.
#[derive(Default)]
struct Pool {
    bases: RwLock<Bases>,
    copies: Mutex<Copies>,
    after_picture: Mutex<Later>,
    asked: Mutex<Later>,
}

static POOL: LazyLock<Pool> = LazyLock::new(Pool::default);

/// In small letters and without the end of the file name
fn pool_name(name: &CStr) -> CString {
    let mut name = name.to_bytes().to_ascii_lowercase();
    if let Some(dot) = name.iter().rposition(|&c| c == b'.') {
        name.truncate(dot);
    }
    CString::new(name).unwrap_or_default()
}

impl Pool {
    fn bases(&self) -> RwLockReadGuard<'_, Bases> {
        self.bases.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn change_bases(&self) -> RwLockWriteGuard<'_, Bases> {
        self.bases.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn copies(&self) -> MutexGuard<'_, Copies> {
        self.copies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn later(&self, wait: Wait) -> MutexGuard<'_, Later> {
        let list = if wait == Wait::Picture { &self.after_picture } else { &self.asked };
        list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A copy is gone for good. Returns the model it was made of if that is to go too, see [`Bases::end_use`].
    fn forget(&self, copy: Address, is_complete: bool) -> Option<Address> {
        let name = self.copies().forget(copy)?;
        self.change_bases().end_use(&name, is_complete)
    }

    // Safety, for all of these: every address is that of a living model, and there are graphics. No lock is held
    // while a model is worked on: each `let` ends with its lock.

    /// A model for the game: one that is free, or a copy of the base model, which is loaded if need be
    unsafe fn create(&self, name: &CStr, may_miss: bool) -> Option<Address> {
        let name = &*pool_name(name);
        let free = self.copies().take(name);
        if let Some(model) = free {
            model::spawn(model as *mut Visual);
            return Some(model);
        }
        // The use counts from here on, so that the last other copy does not take the model with it before this one is made.
        let known = self.change_bases().find_to_copy(name);
        let base = match known {
            Some(base) => base,
            None => {
                LOADS_BASE.set(true);
                let base = self.load_base(name, may_miss);
                LOADS_BASE.set(false);
                base?
            }
        };
        let model = Visual::copy(base as *mut Visual) as Address;
        self.copies().enter(model, name);
        Some(model)
    }
    unsafe fn load_base(&self, name: &CStr, may_miss: bool) -> Option<Address> {
        let loaded = model::load::from_file(name, may_miss)? as Address;
        // Another thread may have loaded the same model meanwhile.
        let base = self.change_bases().register(name, loaded);
        if base != loaded {
            model::remove(loaded as *mut Visual);
        }
        Some(base)
    }
    /// A part of a model. That of a base model is not a copy itself, and is not in the books.
    unsafe fn create_child(&self, name: &CStr, data: Option<&Reader>) -> Address {
        let name = &*pool_name(name);
        let is_copied = !LOADS_BASE.get();
        let known = if is_copied { self.change_bases().find_to_copy(name) } else { self.bases().find(name) };
        let base = known.unwrap_or_else(|| match data {
            Some(data) => model::load::load(Some(name), data) as Address,
            None => model::load::from_file(name, false).map_or(0, |v| v as Address),
        });
        if is_copied { Visual::copy(base as *mut Visual) as Address } else { base }
    }
    unsafe fn copy(&self, model: Address) -> Address {
        let copy = Visual::copy(model as *mut Visual) as Address;
        self.change_bases().add_use(model);
        copy
    }

    /// The game does not need it any more.
    unsafe fn give_back(&self, model: Address, is_final: bool) {
        if (model::host().is_drawing)() {
            self.later(Wait::Picture).add(model, Wait::Picture);
        } else {
            self.give_back_now(model, is_final);
        }
    }
    unsafe fn give_back_now(&self, model: Address, is_final: bool) {
        let v = model as *mut Visual;
        model::depart(v);
        if is_final || DISCARDS.get() {
            return self.discard(model, true);
        }
        let is_known = self.copies().has(model);
        if is_known {
            model::reset(v);
            self.copies().put_back(model);
        } else {
            model::remove(v); // effects and the like
        }
    }
    unsafe fn discard(&self, model: Address, is_complete: bool) {
        if let Some(base) = self.forget(model, is_complete) {
            DISCARDS.set(true);
            model::remove(base as *mut Visual);
            DISCARDS.set(false);
        }
        model::remove(model as *mut Visual);
    }
    /// What was to be deleted later
    unsafe fn delete_due(&self, wait: Wait) {
        let due = std::mem::take(&mut *self.later(wait));
        for model in due.models {
            self.give_back_now(model, false);
        }
    }
    /// All free copies go.
    unsafe fn clear(&self, is_complete: bool) {
        loop {
            let model = self.copies().take_any();
            let Some(model) = model else { break };
            self.discard(model, is_complete);
        }
    }
    /// Loads it, so that it is there when the game wants it. False if there is none.
    unsafe fn prefetch(&self, name: &CStr, may_miss: bool) -> bool {
        let model = self.create(name, may_miss);
        if let Some(model) = model {
            self.give_back(model, false);
        }
        model.is_some()
    }
    unsafe fn exists(&self, name: &CStr, only_look: bool) -> bool {
        let short = pool_name(name);
        let is_known = self.copies().has_free(&short) || self.bases().find(&short).is_some();
        is_known || !only_look && self.prefetch(name, true)
    }
    /// All of them go, free or not.
    unsafe fn end(&self) {
        self.copies().free.clear();
        loop {
            let first = self.copies().first();
            let Some(model) = first else { break };
            self.give_back_now(model, true);
        }
        let bases = std::mem::take(&mut *self.change_bases());
        for (_, model, _) in bases.list() {
            model::remove(model as *mut Visual);
        }
        super::animation::store::clean();
    }
}

// ---- for the models themselves. Safety: they are living ones ------------------------------------------

/// The parts of a model, whose data is that of its file
pub(super) unsafe fn create_child(name: &CStr, data: Option<&Reader>) -> *mut Visual {
    POOL.create_child(name, data) as *mut Visual
}
/// What is drawn instead of a model far away. It belongs to that model alone.
pub(super) unsafe fn far_model(name: &CStr) -> *mut Visual {
    let name = &*pool_name(name);
    let known = POOL.bases().find(name);
    match known {
        Some(base) => Visual::copy(base as *mut Visual),
        None => model::load::from_file(name, false).unwrap_or(null_mut()),
    }
}
pub(super) unsafe fn copy(v: *mut Visual) -> *mut Visual {
    POOL.copy(v as Address) as *mut Visual
}
/// It goes with the next [`xr_rs_pool_delete_due`].
pub(super) fn delete_later(v: *mut Visual) {
    POOL.later(Wait::Asked).add(v as Address, Wait::Asked);
}
pub(super) unsafe fn give_back(v: *mut Visual) {
    POOL.give_back(v as Address, false);
}

// ---- C interface, only for rigs: xr_rs_model.h of oracle/common/last_layers.sh ----
//
// Null for none. Names end with a zero. Safety, for all: models are alive.

/// What C++ is told of a model: its name, itself, and of a base model how many use it, of a copy whether one of that name
/// is free.
type Told = extern "C" fn(ctx: *mut c_void, name: *const c_char, model: *mut Visual, uses: u32);

/// All models go.
///
/// # Safety
/// See the note above, here and below.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_end() {
    POOL.end();
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_create(name: *const c_char, may_miss: bool) -> *mut Visual {
    POOL.create(CStr::from_ptr(name), may_miss).map_or(null_mut(), |v| v as *mut Visual)
}
/// The renderer runs, and models can be made.
pub(super) static IS_THERE: AtomicBool = AtomicBool::new(false);
/// Nothing without a model, or when all of them have gone
pub(crate) unsafe fn give_back_if_there(model: *mut Visual, is_final: bool) {
    if !model.is_null() && IS_THERE.load(Ordering::Relaxed) {
        xr_rs_pool_give_back(model, is_final);
    }
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_give_back(model: *mut Visual, is_final: bool) {
    POOL.give_back(model as Address, is_final);
}
/// Deletes what the game has asked for, or else what waits for the end of a picture.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_delete_due(is_asked: bool) {
    POOL.delete_due(if is_asked { Wait::Asked } else { Wait::Picture });
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_clear(is_complete: bool) {
    POOL.clear(is_complete);
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_prefetch(name: *const c_char, may_miss: bool) {
    POOL.prefetch(CStr::from_ptr(name), may_miss);
}
/// Loads it if it is not there, but for `only_look`.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pool_exists(name: *const c_char, only_look: bool) -> bool {
    POOL.exists(CStr::from_ptr(name), only_look)
}
/// Tells of all base models, or else of all copies, by address. `told` must not come back for the pool.
#[no_mangle]
pub extern "C" fn xr_rs_pool_list(is_base: bool, ctx: *mut c_void, told: Told) {
    let tell = |(name, model, uses): (&CStr, Address, u32)| told(ctx, name.as_ptr(), model as *mut Visual, uses);
    if is_base {
        POOL.bases().list().for_each(tell);
    } else {
        POOL.copies().list().for_each(tell);
    }
}

/// The table of `Models->dump()`. `memory`: of the bones of one, and whether it is a base
fn dump(say: Say, memory: impl Fn(*mut Visual, bool) -> u32) {
    // The names are in the letters of the game, which are not those of Rust.
    let named = |text: String, name: &CStr| say(CString::new([text.as_bytes(), name.to_bytes()].concat()).unwrap_or_default().as_ptr());
    let say = |text: String| named(text, c"");
    let is_boned = |&(_, model, _): &(&CStr, Address, u32)| model::has_body(model as *mut Visual);
    say("--- model pool --- begin:".into());
    let (mut count, mut all) = (0, 0u32);
    for (name, model, uses) in POOL.bases().list().filter(is_boned) {
        let bytes = memory(model as *mut Visual, true);
        named(format!("#{count:3}: [{uses:3}/{:5} Kb] - ", bytes / 1024), name);
        (count, all) = (count + 1, all.wrapping_add(bytes));
    }
    say(format!("--- models: {count}, mem usage: {} Kb ", all / 1024));
    let (mut count, mut all, mut free) = (0, 0u32, 0);
    for (name, model, is_free) in POOL.copies().list().filter(is_boned) {
        let bytes = memory(model as *mut Visual, false);
        named(format!("#{count:3}: [{}] [{:5} Kb] - ", if is_free != 0 { "free" } else { "used" }, bytes / 1024), name);
        (count, all, free) = (count + 1, all.wrapping_add(bytes), free + is_free);
    }
    say(format!("--- instances: {count}, free {free}, mem usage: {} Kb ", all / 1024));
    say("--- model pool --- end.".into());
}
type Say = extern "C" fn(line: *const c_char);
#[no_mangle]
pub extern "C" fn xr_rs_pool_dump(say: Say) {
    dump(say, |v, _| model::memory(v));
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// The same with other numbers for the memory, which the rigs know
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_pool_dump_for_rigs(say: Say, memory: extern "C" fn(*mut Visual, bool) -> u32) {
    dump(say, |v, is_base| memory(v, is_base));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_use_ends_a_model() {
        let mut b = Bases::default();
        assert_eq!(b.register(c"wolf", 16), 16);
        b.add_use(16);
        assert_eq!(b.register(c"wolf", 32), 16);
        assert_eq!((0..3).map(|_| b.end_use(c"wolf", true)).collect::<Vec<_>>(), [None, None, Some(16)]);
        assert_eq!(b.find(c"wolf"), None);
        assert_eq!(b.list().count(), 0);
    }

    #[test]
    fn models_stay_for_a_change_of_level() {
        let mut b = Bases::default();
        b.register(c"wolf", 16);
        b.register(c"wolf#1", 32);
        assert_eq!(b.end_use(c"wolf", false), None);
        assert_eq!(b.end_use(c"wolf", false), None);
        assert_eq!(b.list().next(), Some((c"wolf", 16, 0)), "never below zero");
        assert_eq!(b.end_use(c"wolf#1", false), Some(32));
        assert_eq!(b.find(c"wolf"), Some(16));
    }

    #[test]
    fn the_last_copy_takes_its_model_with_it() {
        let pool = Pool::default();
        pool.change_bases().register(c"wolf", 16);
        assert_eq!(pool.change_bases().find_to_copy(c"wolf"), Some(16));
        for copy in [32, 48] {
            pool.copies().enter(copy, c"wolf");
        }
        assert_eq!(pool.forget(64, true), None, "an effect, which is not in the books");
        assert_eq!((pool.forget(32, true), pool.forget(48, true)), (None, Some(16)));
    }

    #[test]
    fn names() {
        assert_eq!(pool_name(c"Actors\\Wolf.OGF").as_c_str(), c"actors\\wolf");
        assert_eq!(pool_name(c"a.b\\c").as_c_str(), c"a");
        assert_eq!(pool_name(c"a.b.ogf").as_c_str(), c"a.b");
    }

    #[test]
    fn what_was_asked_for_twice_goes_once() {
        let mut later = Later::default();
        for m in [1, 2, 1] {
            later.add(m, Wait::Asked);
        }
        assert_eq!(later.models, [1, 2]);
    }

    #[test]
    fn oldest_free_copy_first() {
        let mut c = Copies::default();
        for m in [30, 10, 20] {
            c.enter(m, c"bird");
            c.put_back(m);
        }
        c.put_back(99);
        assert_eq!(c.take(c"bird"), Some(30));
        assert!(c.has_free(c"bird"));
        assert_eq!((c.take_any(), c.take_any(), c.take_any()), (Some(10), Some(20), None));
        assert!(!c.has_free(c"bird"));
        assert_eq!(c.first(), Some(10));
        assert_eq!(c.forget(10).unwrap().as_c_str(), c"bird");
    }
}
