//! Who waits for which object to appear, from `CClientSpawnManager`: scripts, the player for a vehicle, and NPCs for those
//! that a saved game says they know. All of it is on the main thread; the lock is only there for the compiler and never held while somebody is told.

use crate::npc_memory::mind::Mind;
use crate::object::Object;
use crate::scripts::bind::{
    offer::{known, overload, Nothing, Any, LuaFunction, Pointer},
    whole::Whole,
};
use crate::scripts::calls::Callback;
use crate::scripts::errors::Kind;
use crate::scripts::lua::State;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub enum Then {
    /// Hears the number of the object, and the object.
    Script(Callback),
    Mind(*const Mind),
    /// C++ of somebody who is there as long as he waits
    Engine(Object, unsafe extern "C-unwind" fn(who: Object, it: Object)),
}

impl Then {
    unsafe fn happen(self, it: Object) {
        match self {
            Then::Script(callback) => Callback::call(&raw const callback, (f64::from(it.id()), it.for_scripts())),
            Then::Mind(mind) => (*mind).meets(it),
            Then::Engine(who, tell) => tell(who, it),
        }
    }
}

/// By the numbers of the object that is awaited and of the one that waits for it
struct Waits(BTreeMap<(u16, u16), Then>);
// SAFETY: only the main thread uses it.
unsafe impl Send for Waits {}
static WAITS: Mutex<Waits> = Mutex::new(Waits(BTreeMap::new()));

fn waits() -> MutexGuard<'static, Waits> {
    WAITS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// It happens at once if the object is there. An older wish of the same two is gone.
///
/// # Safety
/// There is a level.
pub unsafe fn wait(awaited: u16, who: u16, then: Then) {
    match crate::whole::game().find_any(awaited) {
        Some(it) => then.happen(it),
        None => {
            let old = waits().0.insert((awaited, who), then);
            drop(old);
        }
    }
}

/// False if there was none
pub fn stop(awaited: u16, who: u16) -> bool {
    let old = waits().0.remove(&(awaited, who));
    old.is_some()
}

fn forget(which: impl Fn(u16) -> bool) {
    let mut gone = Vec::new();
    {
        let mut waits = waits();
        let keys: Vec<_> = waits.0.keys().copied().filter(|&(_, who)| which(who)).collect();
        gone.extend(keys.iter().filter_map(|key| waits.0.remove(key)));
    }
    drop(gone);
}

unsafe fn stop_or_complain(awaited: u16, who: u16) {
    if !stop(awaited, who) {
        let text = format!("There is no spawn callback on object with id {awaited} from object with id {who}!");
        crate::scripts::engine::engine().script_log(Kind::Error, text.as_bytes());
    }
}

// ---- for C++, xr_rs_leftovers.h ----

/// # Safety
/// `who` is there until it has come, or he does not wait any more.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_spawn_waits_add(awaited: u16, who: Object, tell: unsafe extern "C-unwind" fn(who: Object, it: Object)) {
    wait(awaited, who.id(), Then::Engine(who, tell));
}

/// # Safety
/// Scripts are there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_spawn_waits_remove(awaited: u16, who: u16) {
    stop_or_complain(awaited, who);
}

/// The object is there.
///
/// # Safety
/// It is.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_spawn_waits_came(it: Object) {
    let awaited = it.id();
    loop {
        let next = {
            let mut waits = waits();
            let key = waits.0.range((awaited, 0)..=(awaited, u16::MAX)).next().map(|(&key, _)| key);
            key.and_then(|key| waits.0.remove(&key))
        };
        let Some(next) = next else { break };
        next.happen(it);
    }
}

/// This one does not wait for anybody any more.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_spawn_waits_end(who: u16) {
    forget(|other| other == who);
}

#[no_mangle]
pub extern "C-unwind" fn xr_rs_spawn_waits_clear() {
    forget(|_| true);
}

// ---- for scripts ----

/// `client_spawn_manager`, only a name
pub struct SpawnManager(());
known!(SpawnManager = "CClientSpawnManager@");
static MANAGER: SpawnManager = SpawnManager(());

pub fn manager() -> Pointer<SpawnManager> {
    Pointer((&raw const MANAGER).cast_mut())
}

type M = *const SpawnManager;

/// # Safety
/// `l` is a state of scripts.
pub(crate) unsafe fn offer(l: *mut State) {
    let then = |function: LuaFunction, with: i32| Then::Script(Callback::at(function.l, function.at, with));
    Whole::<SpawnManager>::new(c"client_spawn_manager")
        .functions(vec![
            (
                c"add",
                vec![
                    overload(move |_: M, awaited: u16, who: u16, function: LuaFunction| { wait(awaited, who, then(function, 0)); Nothing }),
                    overload(move |_: M, awaited: u16, who: u16, function: LuaFunction, object: Any| { wait(awaited, who, then(function, object.at)); Nothing }),
                ],
            ),
            (c"remove", vec![overload(|_: M, awaited: u16, who: u16| { stop_or_complain(awaited, who); Nothing })]),
        ])
        .register(l, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for() {
        let keys = || waits().0.keys().copied().collect::<Vec<_>>();
        for (awaited, who) in [(7, 65535), (7, 0), (8, 0), (6, 5), (8, 0)] {
            waits().0.insert((awaited, who), Then::Script(Callback::default()));
        }
        assert_eq!(keys(), [(6, 5), (7, 0), (7, 65535), (8, 0)]);
        assert!(stop(7, 65535) && !stop(7, 65535));
        xr_rs_spawn_waits_end(0);
        assert_eq!(keys(), [(6, 5)]);
        xr_rs_spawn_waits_clear();
        assert!(keys().is_empty());
    }
}
