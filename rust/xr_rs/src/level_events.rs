//! What waits on the level to happen: the events that the server has sent, and new objects until their models are
//! loaded. Owns the queues, the order and the thread that loads. Takes the place of `NET_Queue.h` and of
//! `ProcessGameEvents`, `ProcessPrefetchEvents`, `SortSpawnEventsQueue` and `ProcessSpawnEvents` of
//! `src/xrGame/Level.cpp`. The rules for single objects are in `level_client.rs`.
//!
//! The way of a new object: `events`, then `to_load`, then the thread, then `ready`, then the level. One that needs
//! no models and has its parent, or comes while the game is still loading, goes to the level at once.
//!
//! The game is only called while nothing is locked and nothing of the queues is borrowed. So whatever it does may
//! send new events. They wait for the next round.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::alife::{self, life::List};
use crate::entities::fields::{ALifeObjectFields, Entity, VisualFields};
use crate::entities::kinds::Kind;
use crate::game_settings::spawn_antifreeze_debug;
use crate::level_client::*;
use crate::graphics::model_pool::xr_rs_pool_prefetch;
use crate::{engine_cpp, object_lists, things};
use crate::num::atoi;

/// What does the waiting things in the end. No borrow of the queues is held then.
pub(crate) trait Takes {
    fn spawn(&self, packet: &[u8]);
    fn event(&self, to: u16, what: u16, packet: &[u8]);
}

const ON_LEVEL: u32 = 1;
const LEAVES_LEVEL: u32 = 2;

/// One message, its bytes are in the batch
#[derive(Clone, Copy)]
struct Event {
    kind: u16,
    to: u16,
    what: u16,
    begin: usize,
    end: usize,
}

#[derive(Default)]
struct Batch {
    events: Vec<Event>,
    bytes: Vec<u8>,
}

impl Batch {
    /// `NET_Event::import`: takes off what says where it goes. A packet for a new object stays whole.
    fn push(&mut self, packet: &[u8]) {
        let word = |at: usize| packet.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        let kind = word(0);
        let (to, what, rest) = match kind as u32 {
            message::SPAWN => (0, 0, 0),
            message::EVENT => (word(8), word(6), 10), // 4 bytes of time are before them
            _ => (0, 0, 2),
        };
        let begin = self.bytes.len();
        self.bytes.extend_from_slice(packet.get(rest..).unwrap_or_default());
        self.events.push(Event { kind, to, what, begin, end: self.bytes.len() });
    }

    fn clear(&mut self) {
        self.events.clear();
        self.bytes.clear();
    }
}

/// A new object that waits
struct Coming {
    packet: Vec<u8>,
    info: SpawnInfo,
    /// The simulation knew it when it was sent
    known: bool,
    models: Vec<CString>,
}

/// The section of the object
fn section(packet: &[u8]) -> &CStr {
    packet.get(SECTION..).and_then(|rest| CStr::from_bytes_until_nul(rest).ok()).unwrap_or_default()
}

#[derive(Default)]
struct Queues {
    events: Batch,
    to_load: Vec<Coming>,
    /// Are with the thread
    loading: usize,
    ready: Vec<Coming>,
    closing: bool,
    thread_has_left: bool,
}

#[derive(Default)]
struct Shared {
    queues: Mutex<Queues>,
    /// Something to load, or the end
    wake: Condvar,
    left: Condvar,
    /// The same as in the queues, to be asked between two models
    closing: AtomicBool,
}

pub struct LevelEvents {
    shared: Arc<Shared>,
    /// Memory of the last round
    spare: Mutex<Batch>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

macro_rules! say {
    ($shared:expr, $($text:tt)*) => {
        if spawn_antifreeze_debug.get() != 0 {
            engine_cpp::say(format!($($text)*))
        }
    };
}

impl Shared {
    fn value(&self, section: &CStr, line: &CStr) -> Option<&'static CStr> {
        things::line(section.to_bytes(), line.to_bytes()).map(|line| line.second.c_str().unwrap_or_default())
    }

    fn class(&self, section: &CStr) -> u32 {
        self.value(section, c"class").map_or(0, |class| class_is(class.to_bytes()))
    }

    /// Is an object on the level? [`ON_LEVEL`], [`LEAVES_LEVEL`]
    fn is_here(&self, id: u16) -> u32 {
        let object = object_lists::of_level().and_then(|all| all.numbered(id));
        object.map_or(0, |object| if object.goes() { ON_LEVEL | LEAVES_LEVEL } else { ON_LEVEL })
    }

    /// Whether a new object has to wait, and what for
    fn must_wait(&self, packet: &[u8]) -> Option<Coming> {
        let info = spawn_info(packet).unwrap_or_default();
        let section = section(packet);
        let mut known = false;
        let mut models = Vec::new();
        let ignored = self.value(c"spawn_antifreeze_ignore", section).is_some();
        if !ignored && self.class(section) & CLASS_AT_ONCE == 0 {
            let mut add = |model: &CStr| {
                let name = model_name(model.to_bytes()).and_then(|name| CString::new(name).ok());
                if let Some(name) = name.filter(|name| !models.contains(name)) {
                    models.push(name);
                }
            };
            if let Some(model) = self.value(section, c"visual") {
                add(model);
            }
            if let Some(object) = known_as(info.id) {
                known = true;
                if object.is(Kind::Visual) {
                    add(object.of::<VisualFields>().visual_name.c_str().unwrap_or_default());
                }
            }
        }
        if models.is_empty() {
            // Without its parent it would drop to the ground where that stands.
            if info.parent == NOBODY || self.is_here(info.parent) != 0 {
                return None;
            }
            known = known_as(info.id).is_some();
        }
        say!(self, "[new objects] {section:?}, id {}, parent {}, waits for {models:?}", info.id, info.parent);
        Some(Coming { packet: packet.to_vec(), info, known, models })
    }

    /// `ProcessPrefetchEvents`
    fn load_ahead(&self) {
        let mut loaded = HashSet::new();
        loop {
            let mut q = lock(&self.queues);
            while q.to_load.is_empty() && !q.closing {
                q = self.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
            }
            if q.closing {
                q.thread_has_left = true;
                self.left.notify_all();
                return;
            }
            let coming = std::mem::take(&mut q.to_load);
            q.loading = coming.len();
            drop(q);

            for model in coming.iter().flat_map(|c| &c.models) {
                if self.closing.load(Relaxed) {
                    break; // load nothing more
                }
                if !loaded.contains(model) {
                    say!(self, "[new objects] loads model {model:?}");
                    // SAFETY: any thread may load models.
                    unsafe { xr_rs_pool_prefetch(model.as_ptr(), true) };
                    loaded.insert(model.clone());
                }
            }
            // All of them together, so that none overtakes its parent
            let mut q = lock(&self.queues);
            q.loading = 0;
            q.ready.extend(coming);
        }
    }
}

/// What the simulation has under this number
fn known_as<'a>(id: u16) -> Option<Entity<'a>> {
    // SAFETY: the main thread, on which objects of the simulation come and go
    unsafe { if alife::game::life().is_null() { None } else { alife::game::life_of(List::Objects, id) } }
}
/// Has the simulation put it on the level?
fn is_online(id: u16) -> bool {
    known_as(id).is_some_and(|object| object.of::<ALifeObjectFields>().online)
}

impl LevelEvents {
    pub(crate) fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let with = shared.clone();
        #[cfg(windows)]
        crate::engine_core::threads::spawn(c"Pre-Spawn Prefetcher Thread", 0, move || with.load_ahead());
        #[cfg(not(windows))]
        std::thread::spawn(move || with.load_ahead());
        LevelEvents { shared, spare: Mutex::default() }
    }

    /// A number of the configs, 0 without that line
    pub(crate) fn number(&self, section: &CStr, line: &CStr) -> i32 {
        self.shared.value(section, line).map_or(0, |value| atoi(value.to_bytes()))
    }

    /// How many new objects wait: for the thread or with it, and for the next [`bring`](Self::bring)
    pub(crate) fn waiting(&self) -> (u32, u32) {
        let q = lock(&self.shared.queues);
        ((q.to_load.len() + q.loading) as u32, q.ready.len() as u32)
    }

    /// Ends the thread and waits until it has left, because it uses what the level takes down next.
    pub(crate) fn close(&self) -> bool {
        self.shared.closing.store(true, Relaxed);
        let mut q = lock(&self.shared.queues);
        q.closing = true;
        self.shared.wake.notify_all();
        let waited = self.shared.left.wait_timeout_while(q, Duration::from_secs(60), |q| !q.thread_has_left);
        waited.unwrap_or_else(PoisonError::into_inner).0.thread_has_left
    }

    pub(crate) fn push(&self, packet: &[u8]) {
        lock(&self.shared.queues).events.push(packet)
    }

    /// `ProcessGameEvents`: everything that waited when it was called. `ahead`: models are loaded beside the game.
    pub(crate) fn work_off(&self, ahead: bool, to: &impl Takes) {
        let s = &*self.shared;
        let spare = std::mem::take(&mut *lock(&self.spare));
        let mut batch = std::mem::replace(&mut lock(&s.queues).events, spare);
        let mut to_load = Vec::new();
        for e in &batch.events {
            let packet = &batch.bytes[e.begin..e.end];
            match e.kind as u32 {
                message::SPAWN => match if ahead { s.must_wait(packet) } else { None } {
                    Some(coming) => to_load.push(coming),
                    None => to.spawn(packet),
                },
                _ => to.event(e.to, e.what, packet),
            }
        }
        if !to_load.is_empty() {
            lock(&s.queues).to_load.append(&mut to_load);
            s.wake.notify_all();
        }
        batch.clear();
        *lock(&self.spare) = batch;
    }

    /// `SortSpawnEventsQueue` and `ProcessSpawnEvents`: the objects whose models are there. Those that lie in others
    /// come last.
    pub(crate) fn bring(&self, to: &impl Takes) {
        let s = &*self.shared;
        let ready = std::mem::take(&mut lock(&s.queues).ready);
        let (first, last): (Vec<_>, Vec<_>) = ready.into_iter().partition(|c| c.info.parent == NOBODY);
        for coming in first.into_iter().chain(last) {
            let Coming { ref packet, info: SpawnInfo { id, parent, .. }, known, .. } = coming;
            let section = section(packet);
            let mut facts = if known { KNOWN } else { 0 };
            if parent != NOBODY {
                facts |= HAS_PARENT | if s.is_here(parent) == ON_LEVEL { PARENT_HERE } else { 0 };
            }
            if id != NOBODY {
                let here = s.is_here(id);
                facts |= if here != 0 { HERE } else { 0 } | if here & LEAVES_LEVEL != 0 { LEAVES } else { 0 };
            }
            if s.class(section) & CLASS_BOLT != 0 {
                facts |= BOLT;
            }
            let mut todo = waiting(facts);
            if todo == Waiting::Ask {
                facts |= ASKED;
                if known && is_online(id) {
                    facts |= ONLINE;
                }
                if parent != NOBODY && is_online(parent) {
                    facts |= PARENT_ONLINE;
                }
                todo = waiting(facts);
            }
            say!(s, "[new objects] {section:?}, id {id}, parent {parent}: {todo:?}, facts {facts:#x}");
            match todo {
                Waiting::Spawn => to.spawn(packet),
                Waiting::WaitMore => lock(&s.queues).ready.push(coming),
                Waiting::AlreadyHere => engine_cpp::say(format!("* spawn of [{}][{id}] skipped: the object is already on the level", section.to_string_lossy())),
                Waiting::Skip | Waiting::Ask => (),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_taken_apart() {
        let mut b = Batch::default();
        b.push(b"\x08\0time\x05\0\x07\x01rest");
        b.push(b"\x01\0name\0");
        b.push(b"\x13\0");
        b.push(b"\x08\0");
        let all: Vec<_> = b.events.iter().map(|e| (e.kind, e.what, e.to, &b.bytes[e.begin..e.end])).collect();
        assert_eq!(all, [(8, 5, 0x107, &b"rest"[..]), (1, 0, 0, b"\x01\0name\0"), (0x13, 0, 0, b""), (8, 0, 0, b"")]);
    }
}
