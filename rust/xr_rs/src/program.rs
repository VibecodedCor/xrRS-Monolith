//! What the program does with Windows before the game starts and after it has ended: resolution of
//! monitors, heap, a second instance, the picture at the start, keys for the disabled, the command line,
//! another program that follows. Port of parts of `src/xrEngine/x_ray.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::windows_api::*;
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};

// ---- the command line ----

/// What follows an option, up to the next space. The name ends with a space itself.
pub fn word_after<'a>(line: &'a [u8], option: &[u8]) -> Option<&'a [u8]> {
    let rest = after(line, option)?;
    rest.split(|&c| c == b' ').next().filter(|word| !word.is_empty())
}

fn after<'a>(line: &'a [u8], option: &[u8]) -> Option<&'a [u8]> {
    line.windows(option.len()).position(|w| w == option).map(|at| &line[at + option.len()..])
}

#[derive(Debug, PartialEq)]
pub enum Monitor<'a> {
    NotAsked,
    Named(&'a [u8]),
    TooLongOrEmpty,
    NoName,
}

/// `-vid_monitor <name>`, or `"<name with spaces>"`
pub fn monitor_name(line: &[u8]) -> Monitor<'_> {
    let Some(rest) = after(line, b"-vid_monitor ") else { return Monitor::NotAsked };
    let rest = &rest[rest.iter().take_while(|&&c| c == b' ').count()..];
    let (rest, end) = match rest {
        [] => return Monitor::NoName,
        [b'"', rest @ ..] => (rest, b'"'),
        _ => (rest, b' '),
    };
    match rest.split(|&c| c == end).next() {
        Some(name) if !name.is_empty() && name.len() < 256 => Monitor::Named(name),
        _ => Monitor::TooLongOrEmpty,
    }
}

const MONTHS: [(&str, i32); 12] = [
    ("Jan", 31), ("Feb", 28), ("Mar", 31), ("Apr", 30), ("May", 31), ("Jun", 30),
    ("Jul", 31), ("Aug", 31), ("Sep", 30), ("Oct", 31), ("Nov", 30), ("Dec", 31),
];

/// As the compiler writes a date: `Dec 24 2026`, or `Dec  4 2026`. `days`: since 1970
pub fn date_of(days: u32) -> String {
    let (mut left, mut year) = (days as i32, 1970);
    let leap = |year: i32| (year % 4 == 0 && year % 100 != 0 || year % 400 == 0) as i32;
    while left >= 365 + leap(year) {
        left -= 365 + leap(year);
        year += 1;
    }
    let mut month = 0;
    let days_of = |month: usize| MONTHS[month].1 + if month == 1 { leap(year) } else { 0 };
    while left >= days_of(month) {
        left -= days_of(month);
        month += 1;
    }
    format!("{} {:2} {year}", MONTHS[month].0, left + 1)
}

/// `compute_build_id`: days since 31 January 1999, of such a date. Every year has 365.
pub fn build_id(date: &str) -> u32 {
    let mut parts = date.split_ascii_whitespace();
    let month = parts.next().unwrap_or("");
    let mut number = || parts.next().and_then(|n| n.parse::<i32>().ok()).unwrap_or(0);
    let (day, year) = (number(), number());
    let before: i32 = MONTHS.iter().position(|(name, _)| name.eq_ignore_ascii_case(month)).map_or(0, |m| MONTHS[..m].iter().map(|(_, days)| days).sum());
    ((year - 1999) * 365 + day - 31 + before) as u32
}

// ---- Windows ----

/// Sizes of monitors in real pixels, also where Windows enlarges everything
pub unsafe fn see_real_pixels() {
    const EACH_MONITOR_V2: isize = -4;
    const EACH_MONITOR: i32 = 2;
    unsafe {
        let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast());
        // Windows 10
        if let Some(set) = function(user32, c"SetProcessDpiAwarenessContext") {
            let set: unsafe extern "system" fn(isize) -> i32 = core::mem::transmute(set);
            if set(EACH_MONITOR_V2) != 0 {
                return;
            }
        }
        // Windows 8.1
        let shcore = LoadLibraryA(c"Shcore.dll".as_ptr().cast());
        if !shcore.is_null() {
            if let Some(set) = function(shcore, c"SetProcessDpiAwareness") {
                let set: unsafe extern "system" fn(i32) -> i32 = core::mem::transmute(set);
                set(EACH_MONITOR);
            }
            FreeLibrary(shcore);
        }
    }
}

unsafe fn function(module: Handle, name: &CStr) -> Option<*mut c_void> {
    let found = if module.is_null() { null_mut() } else { unsafe { GetProcAddress(module, name.as_ptr().cast()) } };
    (!found.is_null()).then_some(found)
}

/// Windows is to keep small blocks of memory together.
pub unsafe fn heap_for_small_blocks() {
    const COMPATIBILITY: i32 = 0;
    let low_fragmentation = 2u32;
    unsafe {
        if IsDebuggerPresent() == 0 {
            HeapSetInformation(GetProcessHeap(), COMPATIBILITY, (&raw const low_fragmentation).cast(), size_of::<u32>());
        }
    }
}

/// Whether the game already runs from the same folder. The mutex is ours otherwise, until it is closed.
pub unsafe fn only_instance() -> Result<Handle, i32> {
    const ALREADY_THERE: u32 = 183;
    let mut path = [0u8; 260];
    if unsafe { GetModuleFileNameA(null_mut(), path.as_mut_ptr(), 260) } == 0 {
        return Err(2);
    }
    let path = &path[..path.iter().position(|&c| c == 0).unwrap_or(259)];
    let folder = path.iter().rposition(|&c| c == b'\\').map_or(path, |at| &path[..at]);
    let name = format!("Local\\STALKER-COP_{:08x}\0", crate::crc::path_crc32(&folder.to_ascii_lowercase()));
    unsafe {
        let mutex = CreateMutexA(null_mut(), 1, name.as_ptr());
        if mutex.is_null() {
            Err(2)
        } else if GetLastError() == ALREADY_THERE {
            CloseHandle(mutex);
            Err(1)
        } else {
            Ok(mutex)
        }
    }
}

/// The picture at the start is closed like any other dialog.
unsafe extern "system-unwind" fn picture_procedure(window: Handle, what: u32, w: usize, _: isize) -> isize {
    const DESTROY: u32 = 0x2;
    const CLOSE: u32 = 0x10;
    const COMMAND: u32 = 0x111;
    const CANCEL: usize = 2;
    match what {
        DESTROY => {}
        COMMAND if w & 0xffff != CANCEL => {}
        CLOSE | COMMAND => {
            unsafe { DestroyWindow(window) };
        }
        _ => return 0,
    }
    1
}

/// Shows the picture in the middle of the `screen`. `dialog` and `picture` are their numbers in the program.
pub unsafe fn show_picture(screen: &Rect, dialog: usize, picture: i32) -> Handle {
    const SHOW: u32 = 0x40;
    unsafe {
        let window = CreateDialogParamA(GetModuleHandleA(null()), dialog as *const u8, null_mut(), picture_procedure, 0);
        let mut r = Rect::default();
        GetWindowRect(GetDlgItem(window, picture), &mut r);
        let mut size = [r.right - r.left, r.bottom - r.top];
        // As numbers without a sign, as in the C++
        let middle = |from: i32, to: i32, size: i32| (from as u32).wrapping_add((to.wrapping_sub(from) as u32).wrapping_sub(size as u32) / 2) as i32;
        let (x, y) = (middle(screen.left, screen.right, size[0]), middle(screen.top, screen.bottom, size[1]));
        if after(CStr::from_ptr(GetCommandLineA().cast()).to_bytes(), b"-nosplashwindow").is_some() {
            size = [0, 0];
        }
        SetWindowPos(window, null_mut(), x, y, size[0], size[1], SHOW);
        UpdateWindow(window);
        window
    }
}

/// The settings that help with keys but disturb a game: Shift pressed five times and the like. And the
/// screen saver. Off while the game runs.
#[derive(Default)]
pub struct Helpers {
    screen_saver: i32,
    /// Sticky, filter and toggle keys as they were found
    keys: [KeyHelp; 3],
    /// Their flags, 0 for one that was left alone
    flags: [u32; 3],
}

/// `STICKYKEYS`, `FILTERKEYS` or `TOGGLEKEYS`; only the second has the times
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyHelp {
    size: u32,
    flags: u32,
    times: [u32; 4],
}

/// How to ask for each of them, how to set it, and its size
const KEY_HELPS: [(u32, u32, u32); 3] = [(58, 59, 8), (50, 51, 24), (52, 53, 8)];
const GET_SCREEN_SAVER: u32 = 16;
const SET_SCREEN_SAVER: u32 = 17;
const AVAILABLE: u32 = 2;

impl Helpers {
    pub unsafe fn off() -> Self {
        let mut found = Self::default();
        unsafe {
            SystemParametersInfoA(GET_SCREEN_SAVER, 0, (&raw mut found.screen_saver).cast(), 0);
            if found.screen_saver != 0 {
                SystemParametersInfoA(SET_SCREEN_SAVER, 0, null_mut(), 0);
            }
            for (keys, (get, _, size)) in found.keys.iter_mut().zip(KEY_HELPS) {
                keys.size = size;
                SystemParametersInfoA(get, size, (keys as *mut KeyHelp).cast(), 0);
            }
            for i in 0..3 {
                if found.keys[i].flags & AVAILABLE != 0 {
                    found.flags[i] = found.keys[i].flags;
                    found.set(i, 0);
                }
            }
        }
        found
    }

    unsafe fn set(&mut self, i: usize, flags: u32) {
        let (_, set, size) = KEY_HELPS[i];
        self.keys[i].flags = flags;
        unsafe { SystemParametersInfoA(set, size, (&raw mut self.keys[i]).cast(), 0) };
    }

    pub unsafe fn back(&mut self) {
        if self.screen_saver != 0 {
            unsafe { SystemParametersInfoA(SET_SCREEN_SAVER, 1, null_mut(), 0) };
        }
        for i in 0..3 {
            if self.flags[i] != 0 {
                unsafe { self.set(i, self.flags[i]) };
            }
        }
    }
}

// ---- C interface --------------------------------------------------------------------------------




#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        assert_eq!(word_after(b"-x -fsltx my.ltx -y", b"-fsltx "), Some(&b"my.ltx"[..]));
        assert_eq!(word_after(b"-fsltx  my.ltx", b"-fsltx "), None);
        assert_eq!(word_after(b"-fsltx", b"-fsltx "), None);
        assert_eq!(monitor_name(b"-vid_monitor   \"DELL U2 (DP-1)\" -x"), Monitor::Named(b"DELL U2 (DP-1)"));
        assert_eq!(monitor_name(b"-vid_monitor DELL -x"), Monitor::Named(b"DELL"));
        assert_eq!(monitor_name(b"-vid_monitor \"\""), Monitor::TooLongOrEmpty);
        assert_eq!(monitor_name(b"-vid_monitor  "), Monitor::NoName);
        assert_eq!(monitor_name(b"-vid_mode"), Monitor::NotAsked);
    }

    #[test]
    fn days() {
        assert_eq!(build_id("Jan 31 1999"), 0);
        assert_eq!(build_id("Mar  1 2000"), 365 + 31 + 28 + 1 - 31);
    }

    #[test]
    fn date_of_a_day() {
        assert_eq!(date_of(0), "Jan  1 1970");
        assert_eq!(date_of(789), "Feb 29 1972");
        assert_eq!(date_of(20818), "Dec 31 2026");
    }
}
