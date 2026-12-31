//! What the game around the level is told to do from outside a frame: to load a game that was saved on the level it is on
//! (`Game:QuickLoad`), and with `-demomode` to play one flight after another over the levels of a list (`GAME:demo`).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_core::memory;
use crate::engine_cpp::{self as cpp, say, the, Told, Which};
use crate::engine_device as device;
use crate::events::{self, Event, OnEvent};
use crate::file_system::game::files;
use crate::conversations::xr_rs_conversations_end;
use crate::interface::map_marks::xr_rs_map_marks_close_file;
use crate::interface::textures::xr_rs_textures_clear;
use crate::interface::{game_windows, layout, page};
use crate::interface::tutorial_run::xr_rs_tutorials_stop;
use crate::mutants::beast::living::xr_rs_pack_end;
use crate::num::atoi;
use crate::text_and_console::console_ffi::execute;
use crate::interface::overlay::xr_rs_overlay_make_anew;
use crate::text_and_console::string_table::{xr_rs_texts_end, xr_rs_texts_language};
use crate::{configs, game_around, shader_bus_ffi, the_level};
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `Game:QuickLoad` with the name of a game, `GAME:demo` with the name of a flight and its seconds, and what a script wants of the main
/// thread
static EVENTS: [AtomicPtr<Event>; 4] = [const { AtomicPtr::new(null_mut()) }; 4];
const RELOAD_HUD: &core::ffi::CStr = c"Game:ReloadHud";
const RELOAD_LANGUAGE: &core::ffi::CStr = c"Game:ReloadLanguage";
static RECEIVER: Told<OnEvent> = Told::new(&(on_event as OnEvent));

// ---- one flight after another ----

/// One of the list: `server,client,flight,seconds`
#[derive(Debug, PartialEq)]
struct Demo {
    server: Vec<u8>,
    client: Vec<u8>,
    flight: Vec<u8>,
    seconds: u32,
}

impl Demo {
    fn read(line: &[u8]) -> Option<Demo> {
        let mut parts = line.splitn(4, |&c| c == b',').map(|part| part.trim_ascii().to_vec());
        let [server, client, flight] = [parts.next()?, parts.next()?, parts.next()?];
        Some(Demo { server, client, flight, seconds: atoi(&parts.next()?) as u32 })
    }
}

/// The file with the list
struct Demos {
    all: Vec<Demo>,
    next: usize,
    /// In milliseconds. None: the next one is about to begin.
    ends_at: Option<u32>,
}

impl Demos {
    fn read(file: &[u8]) -> Option<Demos> {
        let all: Vec<_> = file.split(|c| matches!(c, b'\r' | b'\n')).filter_map(Demo::read).collect();
        (!all.is_empty()).then_some(Demos { all, next: 0, ends_at: Some(0) })
    }
    /// The one that begins now, if any
    fn step(&mut self, now: u32) -> Option<&Demo> {
        if self.ends_at.is_none_or(|end| now <= end) {
            return None;
        }
        self.ends_at = None;
        let at = self.next;
        self.next = (at + 1) % self.all.len();
        Some(&self.all[at])
    }
}

static DEMOS: Mutex<Option<Demos>> = Mutex::new(None);
fn demos() -> MutexGuard<'static, Option<Demos>> {
    DEMOS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file that the command line names
fn list_of(line: &[u8]) -> Option<&[u8]> {
    const OPTION: &[u8] = b"-demomode";
    let at = line.windows(OPTION.len()).position(|part| part == OPTION)?;
    let rest = line[at + OPTION.len()..].trim_ascii_start();
    Some(rest.split(u8::is_ascii_whitespace).next().unwrap_or_default())
}

/// An event that comes with texts. Whoever hears it frees them.
fn defer(name: &core::ffi::CStr, a: &[u8], b: &[u8]) {
    events::defer(name, memory::text(a) as u64, memory::text(b) as u64);
}

/// The level goes, and one starts with these options of the server and the client.
pub fn start_anew(server: &[u8], client: &[u8]) {
    events::defer(c"KERNEL:disconnect", 0, 0);
    defer(c"KERNEL:start", server, client);
}

/// A game that was saved on this level is loaded in the next frame.
pub fn load_here(name: &[u8]) {
    events::defer(c"Game:QuickLoad", memory::text(name) as u64, 0);
}

/// The windows over the game are made anew. The main thread may be drawing the old ones, so another one leaves it to that.
pub(crate) unsafe fn make_windows_anew() {
    if !device::is_main_thread() {
        events::defer(RELOAD_HUD, 0, 0);
    } else if game_windows::now().is_some() {
        xr_rs_overlay_make_anew();
    }
}
/// All texts are read again, in the language of now. The same goes for them.
pub(crate) unsafe fn read_texts_again() {
    if device::is_main_thread() {
        xr_rs_texts_language();
    } else {
        events::defer(RELOAD_LANGUAGE, 0, 0);
    }
}

/// In each frame
pub(crate) fn play_demos() {
    // SAFETY: the main thread, which is the one that changes it
    let now = unsafe { (*device::data()).time.global_ms };
    if let Some(demo) = demos().as_mut().and_then(|demos| demos.step(now)) {
        start_anew(&demo.server, &demo.client);
        events::defer(c"GAME:demo", memory::text(&demo.flight) as u64, demo.seconds.into());
    }
}

// ---- the events ----

/// A saved game takes the place of the one that runs. The level itself stays.
unsafe fn load_game(name: *const c_char) {
    if device::is_paused() {
        device::pause(false, true, true);
    }
    if let Some(windows) = game_windows::now() {
        windows.close_all();
        windows.reset_display();
    }
    xr_rs_tutorials_stop(true);
    the_level::remove_objects();
    game_around::restart_world(name);
    shader_bus_ffi::xr_rs_sb_level_loaded(shader_bus_ffi::game());
}

unsafe extern "C-unwind" fn on_event(_: *mut c_void, event: *mut Event, a: u64, b: u64) {
    let name = a as *mut c_char;
    match EVENTS.iter().position(|e| e.load(Relaxed) == event) {
        Some(0) => load_game(name),
        Some(1) => {
            let line = [b"demo_play ", core::ffi::CStr::from_ptr(name).to_bytes()].concat();
            execute(line);
            let ends_at = cpp::time(Which::Game).wrapping_add((b as u32).wrapping_mul(1000));
            if let Some(demos) = demos().as_mut() {
                demos.ends_at = Some(ends_at);
            }
        }
        Some(2) => return make_windows_anew(),
        Some(3) => return read_texts_again(),
        _ => return,
    }
    cpp::free(name);
}

/// # Safety
/// For the main thread, once there are files
pub(crate) unsafe fn begin() {
    let attach = |i: usize, name| EVENTS[i].store(events::attach(name, RECEIVER.object() as *mut c_void), Relaxed);
    if let Some(name) = list_of(the().params().to_bytes()) {
        if name.is_empty() {
            configs::stop(b"Missing filename for 'demomode'");
        }
        say([b"- playing in demo mode '", name, b"'"].concat());
        let list = files().open(name).and_then(|file| Demos::read(&file));
        if list.is_none() {
            say([b"! there is no flight in '", name, b"'"].concat());
        }
        *demos() = list;
        attach(1, c"GAME:demo");
    }
    attach(0, c"Game:QuickLoad");
    attach(2, RELOAD_HUD);
    attach(3, RELOAD_LANGUAGE);
}

/// # Safety
/// For the main thread, after [`begin`]
pub(crate) unsafe fn end() {
    demos().take();
    for event in &EVENTS {
        let event = event.swap(null_mut(), Relaxed);
        if !event.is_null() {
            events::detach(event, RECEIVER.object() as *mut c_void);
        }
    }
}

/// The program ends, and no game runs any more: what they share is given back.
///
/// # Safety
/// For the main thread, once the scripts have gone
pub(crate) unsafe fn forget_all() {
    xr_rs_pack_end();
    xr_rs_conversations_end();
    xr_rs_texts_end();
    layout::xr_rs_layout_forget_colors();
    xr_rs_map_marks_close_file();
    page::xr_rs_layout_forget(c"scopes.xml".as_ptr());
    xr_rs_textures_clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_names_a_list() {
        assert_eq!(list_of(b"-nolog -demomode  flights.txt -dbg"), Some(&b"flights.txt"[..]));
        assert_eq!((list_of(b"-demomode"), list_of(b"-nolog")), (Some(&b""[..]), None));
    }

    #[test]
    fn flights_come_one_after_another() {
        let mut demos = Demos::read(b"zaton/single , localhost,fly, 20\r\nnonsense\r\njupiter,localhost,other,5").unwrap();
        assert_eq!(demos.all[0], Demo { server: b"zaton/single".into(), client: b"localhost".into(), flight: b"fly".into(), seconds: 20 });
        assert!(demos.step(0).is_none());
        assert_eq!(demos.step(1).unwrap().flight, b"fly");
        assert!(demos.step(2).is_none()); // until it has begun
        demos.ends_at = Some(100);
        assert!(demos.step(100).is_none());
        assert_eq!(demos.step(101).unwrap().flight, b"other");
        demos.ends_at = Some(200);
        assert_eq!(demos.step(201).unwrap().flight, b"fly");
        assert!(Demos::read(b"\r\n").is_none());
    }
}
