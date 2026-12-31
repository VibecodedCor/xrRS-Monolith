//! `-batch_benchmark <file>`: the game is started once for each line of `[benchmark]` in that file, which has a name and the command
//! line for it.

use crate::configs::Config;
use crate::engine_core::{memory, program::CORE};
use crate::file_system::game;
use core::ffi::CStr;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

static IS_ON: AtomicBool = AtomicBool::new(false);
static NAME: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// `g_bBenchmark`
pub(crate) fn is_on() -> bool {
    IS_ON.load(Relaxed)
}
/// The one that runs. Empty: it has none
pub(crate) fn name() -> Vec<u8> {
    NAME.lock().unwrap_or_else(PoisonError::into_inner).clone()
}
/// The game takes the command line of this one. False: there are no more.
///
/// # Safety
/// The main thread, while no other one reads the command line
pub(crate) unsafe fn take(file: &CStr, number: usize) -> bool {
    IS_ON.store(true, Relaxed);
    let file = Config::of_file(&game::files().path_in(c"$app_data_root$", file.to_bytes()));
    let Some(line) = file.section(b"benchmark").and_then(|all| all.lines().get(number)) else { return false };
    *NAME.lock().unwrap_or_else(PoisonError::into_inner) = line.first.text().to_vec();
    let command = line.second.text();
    let command = command.strip_suffix(b"\"").unwrap_or(command);
    let command = command.strip_prefix(b"\"").unwrap_or(command).to_ascii_lowercase();
    let old = core::mem::replace(&mut *&raw mut CORE.line, memory::text(&command));
    memory::free(old.cast());
    true
}
