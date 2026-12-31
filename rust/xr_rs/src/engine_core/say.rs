//! The log for all of the engine: `Msg`, `Log` and `xrLogger`. How it works is in [`crate::core_code::log`].

use super::crt::OutputDebugStringA;
use crate::core_code::log::{Listener, Log};
use crate::game_settings::logTimestamps;
use crate::text_and_console::console_view::mark_color;
use crate::windows_api::{GetLocalTime, IsDebuggerPresent};
use core::ffi::{c_char, CStr};

pub(crate) static LOG: Log = Log::new();

/// Year, month, day of the week, day, hour, minute, second, millisecond
pub fn local_time() -> [u16; 8] {
    let mut now = [0; 8];
    // SAFETY: there is room.
    unsafe { GetLocalTime(&mut now) };
    now
}

/// A text of one or several lines. Any thread may say something at any time.
pub fn say(text: impl AsRef<[u8]>) {
    let text = text.as_ref();
    let text = text.split(|&c| c == 0).next().unwrap_or_default();
    // SAFETY: the texts end with a zero, and reading a setting is always possible.
    unsafe {
        if IsDebuggerPresent() != 0 {
            OutputDebugStringA([text, b"\n\0"].concat().as_ptr());
        }
        if logTimestamps.get() == 0 {
            return LOG.say(text, None, false);
        }
    }
    let [.., hour, minute, second, thousandth] = local_time();
    let time = format!("{hour:02}:{minute:02}:{second:02}.{thousandth:03}");
    let has_mark = text.first().is_some_and(|&first| mark_color(first).is_some());
    LOG.say(text, Some(time.as_bytes()), has_mark);
}

/// `xrLogger::FlushLog`: the file is to be on the disk soon.
pub fn flush() {
    LOG.flush();
}

/// Whoever says something prints it too, for the time after a crash.
pub fn print_at_once() {
    LOG.print_at_once(true);
}

for_cpp! {
    "?Log@@YAXPEBD@Z" fn log(text: *const c_char) {
        if !text.is_null() {
            say(CStr::from_ptr(text).to_bytes());
        }
    }
}


pub unsafe fn add_log_callback(f: Option<Listener>) {
    if let Some(f) = f {
        LOG.listen(f);
    }
}
