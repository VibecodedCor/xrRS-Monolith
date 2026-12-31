//! `prof_capture 100` in the console writes what the engine did in the next 100 frames, and how long each thing took, into
//! `profile.json` in the folder of the logs. Browsers show it: `chrome://tracing`, or `ui.perfetto.dev`. As long as nothing is
//! recorded, this costs one look at a number for each thing. It does what the outside library Optick did for special builds.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::say::say;
use crate::engine_cpp::{now, the, During};
use crate::file_system::game::files;
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Mutex, PoisonError};

struct Work {
    what: During,
    thread: u32,
    /// Ticks
    from: u64,
    to: u64,
}
/// So many frames are still to be recorded.
static LEFT: AtomicI32 = AtomicI32::new(0);
static BEGIN: AtomicU64 = AtomicU64::new(0);
static ALL: Mutex<Vec<Work>> = Mutex::new(Vec::new());

fn number_of_thread() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    std::thread_local!(static NUMBER: u32 = NEXT.fetch_add(1, Relaxed));
    NUMBER.with(|number| *number)
}

/// Does the work, and writes down how long it took if that is wanted
pub fn watch(what: During, work: &mut dyn FnMut()) {
    if LEFT.load(Acquire) <= 0 {
        return work();
    }
    let from = now();
    work();
    let done = Work { what, thread: number_of_thread(), from, to: now() };
    if from >= BEGIN.load(Relaxed) {
        ALL.lock().unwrap_or_else(PoisonError::into_inner).push(done);
    }
}

/// Records so many frames, unless some are left of the last time: how many. The main thread asks.
pub fn record_frames(count: i32) -> i32 {
    let left = LEFT.load(Relaxed);
    if left <= 0 {
        ALL.lock().unwrap_or_else(PoisonError::into_inner).clear();
        BEGIN.store(now(), Relaxed);
        LEFT.store(count, Release);
    }
    left.max(0)
}

/// In each frame, on the main thread
pub fn end_frame() {
    let left = LEFT.load(Relaxed);
    if left <= 0 {
        return;
    }
    LEFT.store(left - 1, Release);
    if left > 1 {
        return;
    }
    let all = core::mem::take(&mut *ALL.lock().unwrap_or_else(PoisonError::into_inner));
    let page = page(&all, BEGIN.load(Relaxed), the().counter().per_second);
    let name = files().path_in(c"$logs$", b"profile.json");
    let shown = String::from_utf8_lossy(&name);
    say(match std::fs::write(&*shown, page) {
        Ok(()) => format!("~ profiler capture saved to {shown}"),
        Err(problem) => format!("! profiler capture could not be saved to {shown}: {problem}"),
    });
}

/// Trace Event Format: whole events with microseconds
fn page(all: &[Work], begin: u64, per_second: u64) -> String {
    let micros = |ticks: u64| ticks as f64 * 1e6 / per_second.max(1) as f64;
    let mut to = String::from("{\"traceEvents\":[");
    let main = all.iter().find(|work| matches!(work.what, During::Frame)).map_or(0, |work| work.thread);
    to += &format!("{{\"name\":\"thread_name\",\"ph\":\"M\",\"pid\":1,\"tid\":{main},\"args\":{{\"name\":\"Main thread\"}}}}");
    for work in all {
        to += &format!(
            ",\n{{\"name\":\"{:?}\",\"ph\":\"X\",\"pid\":1,\"tid\":{},\"ts\":{:.3},\"dur\":{:.3}}}",
            work.what, work.thread, micros(work.from - begin), micros(work.to - work.from)
        );
    }
    to + "\n]}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_names_the_main_thread_and_counts_from_the_begin() {
        let all = [
            Work { what: During::Particles, thread: 7, from: 1_500, to: 1_750 },
            Work { what: During::Frame, thread: 3, from: 1_000, to: 3_000 },
        ];
        let text = page(&all, 1_000, 1_000_000);
        assert!(text.contains(r#""tid":3,"args":{"name":"Main thread"}"#));
        assert!(text.contains(r#"{"name":"Particles","ph":"X","pid":1,"tid":7,"ts":500.000,"dur":250.000}"#));
        assert!(text.contains(r#"{"name":"Frame","ph":"X","pid":1,"tid":3,"ts":0.000,"dur":2000.000}"#));
    }
}
