//! What `r__portal_traverse_stats` shows: how much work it was to find what a frame shows. Counted by one thread, since with
//! these on nothing is looked for beside.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::super::settings::ps_r__portal_traverse_stats;
use core::ffi::{c_char, c_void};
use std::sync::Mutex;

#[derive(Clone, Copy)]
#[rustfmt::skip]
pub(super) enum Count {
    /// Sectors, views into them, and openings by what became of them
    Walks, Views, Portals, Visited, Outside, NoSector, Small, Clipped, Hidden, Passed,
    /// For the level
    Sectors, Frustums, Roots, Found, Again,
    LevelPackets, ThingPackets,
    /// Things that are in the view at all, tests against the views into their sectors, those that passed and those that are drawn
    Things, Tests, Hits, Shown,
}
const COUNTS: usize = Count::Shown as usize + 1;

/// All of it, that of scenes that leave out what is hidden or small, and that of the others
#[derive(Default)]
struct Counts {
    frame: u32,
    all: [[u32; 3]; COUNTS],
    /// Views into one sector at most
    most: [u32; 3],
}
static COUNTED: Mutex<Counts> = Mutex::new(Counts { frame: u32::MAX, all: [[0; 3]; COUNTS], most: [0; 3] });

pub(super) fn enabled() -> bool {
    ps_r__portal_traverse_stats.get() != 0
}
fn counted() -> std::sync::MutexGuard<'static, Counts> {
    COUNTED.lock().unwrap_or_else(|e| e.into_inner())
}
/// Starts anew with another frame.
pub(super) fn frame(number: u32) {
    if enabled() {
        let mut c = counted();
        if c.frame != number {
            *c = Counts { frame: number, ..Default::default() };
        }
    }
}
/// `options`: `VQ_*`
fn kind(options: u32) -> usize {
    if options & 7 != 0 { 1 } else { 2 }
}
#[inline(always)]
pub(super) fn count(options: u32, what: Count, n: u32) {
    #[cold]
    fn add(options: u32, what: Count, n: u32) {
        let c = &mut counted().all[what as usize];
        for i in [0, kind(options)] {
            c[i] = c[i].wrapping_add(n);
        }
    }
    if enabled() {
        add(options, what, n);
    }
}
pub(super) fn count_most(options: u32, n: u32) {
    if enabled() {
        let most = &mut counted().most;
        for i in [0, kind(options)] {
            most[i] = most[i].max(n);
        }
    }
}

fn lines(c: &Counts) -> [String; 12] {
    let one = |what: Count| c.all[what as usize][0];
    let three = |name: &str, [all, with, without]: [u32; 3]| format!("{name}[{all}] o[{with}] n[{without}]");
    let of = |name: &str, what: Count| three(name, c.all[what as usize]);
    let [walks, with, without] = c.all[Count::Walks as usize];
    [
        format!(" **** Portal Traverse ({}) **** ", c.frame),
        format!("trv: all[{walks}] opt[{with}] noopt[{without}]"),
        format!("frustum: {} {}", of("push", Count::Views), three("max", c.most)),
        format!("portal: {} {}", of("chk", Count::Portals), of("rec", Count::Passed)),
        format!("portal: visSkip[{}]", one(Count::Visited)),
        format!("rej: sph[{}] sec[{}] ssa[{}] clip[{}] hom[{}]", one(Count::Outside), one(Count::NoSector), one(Count::Small), one(Count::Clipped), one(Count::Hidden)),
        format!("static: {} {}", of("sec", Count::Sectors), of("fr", Count::Frustums)),
        format!("static: {}", of("root", Count::Roots)),
        format!("dynamic: {} {}", of("sp", Count::Things), of("tst", Count::Tests)),
        format!("dynamic: {} {}", of("hit", Count::Hits), of("rnd", Count::Shown)),
        format!("queue: {} {}", of("st", Count::LevelPackets), of("dyn", Count::ThingPackets)),
        format!("dedup: {} {}", of("seen", Count::Found), of("skip", Count::Again)),
    ]
}

/// Gives the lines, if they are to be shown.
///
/// # Safety
/// `line` can be called with `to`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_stats(to: *mut c_void, line: unsafe extern "C-unwind" fn(*mut c_void, *const c_char)) {
    if enabled() {
        let all = lines(&counted());
        for text in all {
            line(to, std::ffi::CString::new(text).unwrap_or_default().as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text() {
        let mut c = Counts { frame: 7, ..Default::default() };
        c.all[Count::Shown as usize] = [3, 2, 1];
        c.all[Count::Small as usize] = [9, 9, 0];
        c.most = [5, 5, 4];
        let lines = lines(&c);
        assert_eq!(lines[0], " **** Portal Traverse (7) **** ");
        assert_eq!(lines[2], "frustum: push[0] o[0] n[0] max[5] o[5] n[4]");
        assert_eq!(lines[5], "rej: sph[0] sec[0] ssa[9] clip[0] hom[0]");
        assert_eq!(lines[9], "dynamic: hit[0] o[0] n[0] rnd[3] o[2] n[1]");
    }
}
