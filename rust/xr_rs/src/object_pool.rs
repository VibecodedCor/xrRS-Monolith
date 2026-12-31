//! New objects of the level, and those that are made once beforehand, so that what they need is there when the first one comes.
//! From `src/xrEngine/IGame_ObjectPool.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::{shared, stop};
use crate::core_math::class_of;
use crate::core_math::start::is_given;
use crate::object::Object;
use crate::engine_core::memory;
use crate::engine_cpp::say;
use crate::engine_device;
use crate::graphics::model_pool;
use crate::things;
use core::ffi::{CStr};
use std::sync::{Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::Instant;

/// Addresses of those that were made beforehand
static KEPT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn make(section: &[u8]) -> Option<Object> {
    let Some(class) = things::line(section, b"class") else {
        stop(&[b"Can't find variable class in [", section, b"]"].concat());
        return None;
    };
    things::make(class_of(class.second.text()))
}

/// `create`: null if the game has no such class
pub(crate) fn create(section: &CStr) -> Option<Object> {
    let new = make(section.to_bytes())?;
    new.set_section(shared(section.to_bytes()));
    // SAFETY: it is new.
    unsafe { things::reads(new, section.as_ptr()) };
    Some(new)
}

/// Reads models and textures while objects are made.
static READS: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// `Prefetch`: loads what this kind of game names, before the first level.
pub(crate) fn prefetch(game: &[u8]) {
    // It looks at the whole heap, which takes long.
    let is_told = ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(is_given);
    let used = || if is_told { memory::in_use(true) } else { 0 };
    say("* [x-ray]: Prefetching Data");
    let (start, before, kind) = (Instant::now(), used(), game.to_vec());
    wait_for_reads();
    let read = move || {
        say("Loading models...");
        let list = [&b"prefetch_visuals_"[..], &kind].concat();
        match things::settings().section(&list) {
            // SAFETY: the renderer is there as long as the game.
            Some(list) => list.lines().iter().for_each(|line| unsafe { model_pool::xr_rs_pool_prefetch(line.first.c_text(), false) }),
            None => stop(&[b"Can't open section '", &list[..], b"'"].concat()),
        }
        say("Loading textures...");
        // SAFETY: as above
        unsafe { engine_device::card::read_textures() }
    };
    *READS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Builder::new().name("Prefetch".into()).spawn(read).expect("a thread"));
    say("Loading objects...");
    fill(game);
    say("* [x-ray]: Prefetched Data");
    say(format!("* [prefetch] time:   {} ms", start.elapsed().as_millis()));
    if is_told {
        say(match (before, used()) {
            (0, _) | (_, 0) => "* [prefetch] memory: unavailable".into(),
            (before, now) => format!("* [prefetch] memory: {}Kb", (now as i64 - before as i64) / 1024),
        });
    }
}
crate::rules::ffi::exports! {
}
/// For who needs all of it
pub(crate) fn wait_for_reads() {
    let reads = READS.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(reads) = reads {
        reads.join().expect("models and textures are read");
    }
}
fn fill(game: &[u8]) {
    let list = [b"prefetch_objects_", game].concat();
    let Some(list) = things::settings().section(&list) else {
        return stop(&[b"Can't open section '", &list[..], b"'"].concat());
    };
    for line in list.lines() {
        let Some(new) = make(line.first.text()) else { continue };
        // SAFETY: it is new.
        unsafe { things::reads(new, line.first.c_text()) };
        kept().push(new.address() as usize);
    }
}
pub(crate) fn clear() {
    let all = core::mem::take(&mut *kept());
    for object in all.into_iter().filter_map(|address| Object::new(address as *mut _)) {
        // SAFETY: nobody has it yet.
        unsafe { crate::object::made::end(object) };
    }
}
fn kept() -> std::sync::MutexGuard<'static, Vec<usize>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}
