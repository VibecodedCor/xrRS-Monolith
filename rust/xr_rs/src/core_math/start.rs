//! What the game was started with: the command line, with `commandline.txt` behind it, and the options in it that C++ asks
//! for. And how fast the clocks of the processor go. From `xrCore.cpp`, `xrParams.cpp` and `CPU::Detect`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::windows_api as api;
use core::ffi::CStr;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::ffi::CString;

/// The options of the command line. The number of one is its bit. Some have two names.
const OPTIONS: [&[&str]; 58] = [
    &["auto_load_arch"],
    &["overlaypath"],
    &["nolog"],
    &["build"],
    &["ebuild"],
    &["perfhud_hack"],
    &["nes_texture_storing"],
    &["noprefetch"],
    &["demomode"],
    &["nosound"],
    &["r2"],
    &["debug_ge"],
    &["renderdoc"],
    &["rdoc_refall"],
    &["rdoc_cmdlists"],
    &["no_dialog_header"],
    &["r4_dev"],
    &["no_bump_mode1"],
    &["no_bump_mode2"],
    &["dbg"],
    &["dbgdev"],
    &["ltx"],
    &["r2a"],
    &["dbgact"],
    &["dbgbullet"],
    &["skiplogo"],
    &["designer"],
    &["netsim"],
    &["dump_traffic"],
    &["nojit"],
    &["_g"],
    &["prefetch_sounds"],
    &["keep_lua"],
    &["60hz", "_60hz"],
    &["-dxgi-old", "dxgi_old"],
    &["-dxgi-dbg", "dxgi_dbg"],
    &["start"],
    &["load"],
    &["ignore_save_incompatibility"],
    &["sound_constant_speed"],
    &["cpu_affinity"],
    &["r4_texture_budget"],
    &["r4_stream_sky"],
    &["volumetric1"],
    &["volumetric2"],
    &["volumetric4"],
    &["smap1536"],
    &["smap2048"],
    &["smap2560"],
    &["smap3072"],
    &["smap4096"],
    &["noshadows"],
    &["tsh"],
    &["sjitter"],
    &["nodistort"],
    &["disasm"],
    &["skinw"],
    &["noramtex"],
];

/// `LoadParams`: one bit for each option. Only spaces part them.
fn options(line: &[u8]) -> u64 {
    line.split(|&c| c == b' ')
        .filter_map(|word| word.strip_prefix(b"-"))
        .filter_map(|word| OPTIONS.iter().position(|names| names.iter().any(|name| name.as_bytes() == word)))
        .fold(0, |all, which| all | 1 << which)
}

/// The bits of those that the game was started with
static GIVEN: AtomicU64 = AtomicU64::new(0);

/// Whether the game was started with this option, one of [`OPTIONS`] without the `-`
pub fn is_given(option: &str) -> bool {
    GIVEN.load(Relaxed) & bit(option) != 0
}
fn bit(option: &str) -> u64 {
    1 << OPTIONS.iter().position(|names| names.contains(&option)).expect("an option of the list")
}
/// The rigs say what the game was started with.
/// # Safety
/// `option` is a text.
#[cfg(any(not(windows), feature = "rigs"))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_rig_option(option: *const core::ffi::c_char, given: bool) {
    let bit = bit(CStr::from_ptr(option).to_str().unwrap());
    if given { GIVEN.fetch_or(bit, Relaxed) } else { GIVEN.fetch_and(!bit, Relaxed) };
}

/// The command line in small letters, and after it each line of the file as it is
fn whole(line: &[u8], file: Option<&[u8]>) -> Vec<u8> {
    let mut all = line.to_ascii_lowercase();
    if let Some(file) = file {
        all.push(b' ');
        // Windows puts these in front of a text to say that it is UTF-8.
        let text = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file);
        // The last line may end or not.
        let text = text.strip_suffix(b"\n").unwrap_or(text);
        for line in text.split(|&c| c == b'\n').filter(|_| !file.is_empty()) {
            all.extend(line.strip_suffix(b"\r").unwrap_or(line).iter().filter(|&&c| c != 0));
            all.push(b' ');
        }
    }
    all
}

/// `commandline.txt`: from the folder above the program's, or else from the one that the game was started in
fn file() -> Option<Vec<u8>> {
    const NAME: &str = "commandline.txt";
    let above = std::env::current_exe().ok().and_then(|program| std::fs::read(program.parent()?.join("..").join(NAME)).ok());
    above.or_else(|| std::fs::read(NAME).ok())
}

/// What the game was started with: the whole line, the bits of its options, and whether there was a file
pub struct Started {
    pub line: CString,
    pub options: u64,
    pub has_file: bool,
}

pub fn read_command_line() -> Started {
    let file = file();
    // SAFETY: Windows keeps it.
    let line = whole(unsafe { CStr::from_ptr(api::GetCommandLineA().cast()) }.to_bytes(), file.as_deref());
    let options = options(&line);
    GIVEN.store(options, Relaxed);
    Started { line: CString::new(line).unwrap_or_default(), options, has_file: file.is_some() }
}

/// The clocks: Windows' one, and the processor's own counter of its steps
pub struct Clocks {
    /// How often a second Windows' clock ticks
    pub ticks: u64,
    /// How many ticks it takes to ask for the time
    pub ticks_to_ask: u64,
    /// How many steps the processor counts in a second
    pub steps: u64,
    /// How many steps it takes to ask for them
    pub steps_to_ask: u64,
}

const TRIES: u64 = 256;

impl Clocks {
    fn measure(ticks: u64, now: impl Fn() -> u64, step: impl Fn() -> u64) -> Self {
        // A hundredth of a second is enough for four digits. Only the log and the clock of scripts use it.
        let (began, first) = (now(), step());
        while now() - began < ticks / 100 {}
        let (passed, steps) = (now() - began, step().wrapping_sub(first));
        let to_ask = |clock: &dyn Fn() -> u64| {
            (0..TRIES).fold(0u64, |sum, _| {
                let before = clock();
                sum.wrapping_add(clock().wrapping_sub(before))
            }) / TRIES
        };
        Clocks {
            ticks,
            ticks_to_ask: to_ask(&now),
            steps: (steps as f64 / (passed as f64 / ticks as f64)) as u64,
            steps_to_ask: to_ask(&step),
        }
    }

    pub fn read() -> Self {
        let asked = |ask: unsafe fn(*mut u64) -> i32| {
            let mut to = 0;
            unsafe { ask(&mut to) };
            to
        };
        Clocks::measure(
            asked(|to| unsafe { api::QueryPerformanceFrequency(to) }),
            || asked(|to| unsafe { api::QueryPerformanceCounter(to) }),
            || unsafe { core::arch::x86_64::_rdtsc() },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn command_line_with_a_file() {
        assert_eq!(whole(b"\"C:\\100%s\\Game.EXE\" -DBG", None), b"\"c:\\100%s\\game.exe\" -dbg");
        assert_eq!(whole(b"a", Some(b"-smap4096\r\n-Load Me\r\n")), b"a -smap4096 -Load Me ");
        assert_eq!(whole(b"a", Some(b"\xef\xbb\xbf-dbg\n\n-x")), b"a -dbg  -x ");
        assert_eq!((whole(b"a", Some(b"")), whole(b"a", Some(b"\n"))), (b"a ".to_vec(), b"a  ".to_vec()));
    }

    #[test]
    fn options_of_a_line() {
        let bit = |name: &str| 1u64 << OPTIONS.iter().position(|o| o.contains(&name)).unwrap();
        assert_eq!(options(b"\"game.exe\" -dbg  --dxgi-old -60hz x-r2 -nologs -DBGDEV"), bit("dbg") | bit("dxgi_old") | bit("60hz"));
        assert_eq!((bit("auto_load_arch"), bit("cpu_affinity")), (1, 1 << 40));
    }

    #[test]
    fn clocks() {
        let time = Cell::new(0);
        let of = |cost: u64, speed: u64| {
            let time = &time;
            move || {
                time.set(time.get() + cost);
                time.get() * speed
            }
        };
        let c = Clocks::measure(100_000, of(2, 1), of(1, 30));
        assert_eq!((c.ticks_to_ask, c.steps_to_ask), (2, 30));
        assert!((c.steps as i64 - 3_000_000).abs() < 9_000, "{}", c.steps);
    }
}
