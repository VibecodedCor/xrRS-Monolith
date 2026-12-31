//! Times of the graphics card for each scope (`PIX_EVENT`), its window, and the statistics of frames beside them: the commands
//! `gpu_timeline` and `r__gpu_timeline`.
//!
//! X-Ray Monolith had this in `dx10GpuTimeline.cpp`.
//! It follows `PerfHub.Analysis.cs`, `GpuTimeline.cs`, `HubOverviewTab.cs`, `HubDetailTabs.cs` and `HubPrimitives.cs` of s&box
//! (Facepunch/sbox-public):
//!
//! MIT License
//!
//! Copyright (c) 2025 Facepunch Studios Ltd
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.

mod numbers;
mod record;
mod report;
mod summary;
mod ui;
mod window;

use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{id, Adapter3, Any, MemoryInfo};
use core::ffi::{c_char, CStr};
use numbers::Numbers;
pub use numbers::NO_SCOPE;
use record::{release, Card, Recorder};
use std::ffi::CString;
use std::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{LazyLock, Mutex, MutexGuard};
pub use summary::Record;
use summary::Refresh;
use ui::Ui;
use window::Window;

/// `XrRsTimelineLook`: how things are now
#[repr(C)]
pub struct Look {
    pub(crate) device: Object,
    pub(crate) context: Object,
    pub(crate) adapter: Object,
    /// Of `now`
    pub(crate) ticks_per_second: u64,
    pub(crate) frame: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Drawn so far
    pub(crate) draws: u32,
    pub(crate) polys: u32,
    pub(crate) verts: u32,
    /// Frames a second at most, or 0
    pub(crate) cap: i32,
    /// `r__gpu_timeline`
    pub(crate) is_recording: bool,
    pub(crate) vsync: bool,
    /// In the pause and in the main menu
    pub(crate) menu_cap: bool,
    pub(crate) is_windowed: bool,
}
/// `XrRsTimelineRefresh`: seconds from one refresh to the next as the engine knows it, and refreshes a second of the monitor
/// with the window if that is asked for, 0 if unknown
#[repr(C)]
#[derive(Default)]
pub(crate) struct Monitor {
    pub(crate) period: f32,
    pub(crate) of_window: f32,
}
/// `XrRsTimelineEditor`
#[repr(u32)]
pub(crate) enum Editor {
    Hide,
    Show,
    ReleaseInput,
    TakeInput,
    /// Whether `xr_rs_timeline_draw` is called in each frame
    WindowOff,
    WindowOn,
}

/// `XrRsTimelineHost`
#[repr(C)]
pub struct Host {
    pub(crate) look: unsafe extern "C" fn(to: *mut Look),
    pub(crate) now: unsafe extern "C" fn() -> u64,
    pub(crate) thread: unsafe extern "C" fn() -> u32,
    pub(crate) log: unsafe extern "C" fn(line: *const c_char),
    pub(crate) record: unsafe extern "C" fn(is_on: bool),
    /// Whether the engine records its frames. Gives what it was before.
    pub(crate) record_frames: unsafe extern "C" fn(is_on: bool) -> bool,
    pub(crate) frame: unsafe extern "C" fn() -> *const Record,
    pub(crate) monitor: unsafe extern "C" fn(to: &mut Monitor),
    pub(crate) is_editor_shown: unsafe extern "C" fn() -> bool,
    pub(crate) has_editor_input: unsafe extern "C" fn() -> bool,
    pub(crate) editor: unsafe extern "C" fn(what: Editor),
}
impl Host {
    unsafe fn look(&self) -> Look {
        let mut look = core::mem::MaybeUninit::uninit();
        (self.look)(look.as_mut_ptr());
        look.assume_init()
    }
    unsafe fn say(&self, line: &str) {
        (self.log)(CString::new(line).unwrap_or_default().as_ptr());
    }
}
impl Look {
    fn card(&self) -> Card {
        Card { device: self.device, context: self.context }
    }
}

/// Of the graphics card itself, and what it may use of the computer's
#[derive(Clone, Copy, Default)]
pub struct CardMemory {
    local: MemoryInfo,
    shared: MemoryInfo,
}
unsafe fn card_memory(adapter: &mut Object, look: &Look) -> Option<CardMemory> {
    if adapter.is_null() && Any(look.adapter).QueryInterface(&id::ADAPTER3, adapter) < 0 {
        return None;
    }
    let mut m = CardMemory::default();
    let ask = |segment, to| Adapter3(*adapter).QueryVideoMemoryInfo(0, segment, to) >= 0;
    (ask(0, &mut m.local) && ask(1, &mut m.shared)).then_some(m)
}

fn noun(count: u32, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}
fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// The first one that recorded something, 0 if none. Only its scopes are recorded.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Scopes of others
static FOREIGN: AtomicU32 = AtomicU32::new(0);
static LOG_WANTED: AtomicBool = AtomicBool::new(false);
static FROZEN: AtomicBool = AtomicBool::new(false);

unsafe fn is_render_thread(host: &Host) -> bool {
    let thread = (host.thread)();
    THREAD.compare_exchange(0, thread, Relaxed, Relaxed).is_ok() || THREAD.load(Relaxed) == thread
}

#[derive(Default)]
struct Timeline {
    recorder: Recorder,
    numbers: Numbers,
    window: Window,
    adapter: Object,

    is_open: bool,
    /// The editor is to be shown as soon as there is one.
    wants_editor: bool,
    // What the window turned on, and so turns off again
    turned_recording_on: bool,
    turned_editor_on: bool,
    turned_input_on: bool,
    /// The last frame of the engine: its number, when it began, and whether it was recorded from there on
    read_frame: u32,
    frame_start: u64,
    is_frame_recorded: bool,
}
// SAFETY: its objects are used only on the render thread, or while that is not in here.
unsafe impl Send for Timeline {}
static ALL: LazyLock<Mutex<Timeline>> = LazyLock::new(Mutex::default);

impl Timeline {
    unsafe fn begin_frame(&mut self, host: &Host, look: &Look) -> bool {
        let card = look.card();
        self.recorder.close(&card, look.frame);
        self.recorder.poll(&card, &mut self.numbers, look, || (host.now)());
        if LOG_WANTED.swap(false, Relaxed) {
            let memory = || card_memory(&mut self.adapter, look);
            self.window.memory = report::write(&mut self.numbers, look, || (host.now)(), memory, |line| host.say(line));
        }
        self.recorder.begin(&card, &mut self.numbers, look.frame)
    }

    /// The begin of this frame ends the one before. The threads that record have all ended.
    unsafe fn read_frame(&mut self, host: &Host, look: &Look) {
        let was_on = (host.record_frames)(look.is_recording);
        let record = &*(host.frame)();
        let frame = look.frame.wrapping_sub(1);
        if was_on && self.is_frame_recorded && self.read_frame == frame && record.frame == frame {
            self.numbers.frames.add(frame, record, self.frame_start, self.window.took as f32, look);
        }
        self.is_frame_recorded = was_on && look.is_recording;
        self.frame_start = record.start;
        self.read_frame = look.frame;
    }
}

unsafe fn show_editor(host: &Host) {
    let look = host.look();
    let mut monitor = Monitor::default();
    (host.monitor)(&mut monitor);
    let menu = if monitor.period > 0.0 { 1.0 / monitor.period } else { 60.0 };
    // In a window vsync keeps to the monitor.
    let display = if look.is_windowed && monitor.of_window > 0.0 { monitor.of_window } else { menu };

    let is_shown = (host.is_editor_shown)();
    let takes_input = is_shown && !(host.has_editor_input)();
    {
        let mut all = locked(&ALL);
        all.numbers.frames.refresh = Refresh { display, menu };
        all.wants_editor = false;
        all.turned_editor_on |= !is_shown;
        all.turned_input_on |= takes_input;
    }
    if !is_shown {
        (host.editor)(Editor::Show);
    } else if takes_input {
        (host.editor)(Editor::TakeInput);
    }
}
/// Undoes what opening it did.
unsafe fn close_window(host: &Host) {
    let (recording, editor, input) = {
        let mut all = locked(&ALL);
        (all.is_open, all.wants_editor, all.is_frame_recorded) = (false, false, false);
        use core::mem::take;
        let recording = take(&mut all.turned_recording_on);
        (recording, take(&mut all.turned_editor_on), take(&mut all.turned_input_on))
    };
    (host.record_frames)(false);
    (host.editor)(Editor::WindowOff);
    if recording {
        (host.record)(false);
    }
    if (host.is_editor_shown)() {
        if editor {
            (host.editor)(Editor::Hide);
        } else if input {
            (host.editor)(Editor::ReleaseInput);
        }
    }
    FROZEN.store(false, Relaxed);
}

// ---- C interface, only for rigs: xr_rs_timeline.h of oracle/common/last_layers.sh ----
//
// SAFETY of all: `host` must hold functions that do what they say there, and live objects of the engine.

/// `host` stays.
#[no_mangle]
pub extern "C" fn xr_rs_timeline_engine(host: &'static Host) {
    HOST.store(core::ptr::from_ref(host).cast_mut(), Release);
}
static HOST: AtomicPtr<Host> = AtomicPtr::new(core::ptr::null_mut());
fn host() -> Option<&'static Host> {
    // SAFETY: null, or one that stays
    unsafe { HOST.load(Acquire).as_ref() }
}
/// Before the first scope of a frame
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_frame_start() {
    let Some(host) = host() else { return };
    if !is_render_thread(host) {
        return;
    }
    let look = host.look();
    let mut all = locked(&ALL);
    if all.recorder.is_outside_scopes() && (all.recorder.is_at(look.frame) || all.begin_frame(host, &look)) {
        all.recorder.frame_started(&look.card(), || (host.now)());
    }
}
/// After the last one. is_presented: the picture was handed to Windows too
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_frame_end(is_presented: bool) {
    let Some(host) = host() else { return };
    if (host.thread)() != THREAD.load(Relaxed) {
        return;
    }
    let look = host.look();
    let recorder = &mut locked(&ALL).recorder;
    if !recorder.is_at(look.frame) || !recorder.is_outside_scopes() {
        return;
    }
    if is_presented {
        recorder.frame_presented(&look.card());
    } else {
        recorder.frame_ended(&look.card(), || (host.now)());
    }
}
/// Gives a number for the end, 0xFFFFFFFF if it is not recorded.
/// # Safety
/// See above. The name must stay where it is.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_scope_begin(name: *const u16) -> u32 {
    let Some(host) = host() else { return NO_SCOPE };
    if !is_render_thread(host) {
        FOREIGN.fetch_add(1, Relaxed);
        return NO_SCOPE;
    }
    let look = host.look();
    let all = &mut *locked(&ALL);
    if !all.recorder.is_at(look.frame) && all.recorder.is_outside_scopes() && !all.begin_frame(host, &look) {
        return NO_SCOPE;
    }
    all.recorder.scope_begin(&look.card(), &mut all.numbers, &look, name as usize, || (host.now)())
}
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_scope_end(scope: u32) {
    let Some(host) = host() else { return };
    let look = host.look();
    locked(&ALL).recorder.scope_end(&look.card(), &look, scope, (host.now)());
}

/// Opens the window. tab: "overview", "cpu", "gpu", or anything else for the one that was open last. is_ready: there is an
/// editor to show it in
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_open(tab: *const c_char, is_ready: bool) {
    let Some(host) = host() else { return };
    let was_open = {
        let mut all = locked(&ALL);
        let tab = CStr::from_ptr(tab);
        if let Some(tab) = [c"overview", c"cpu", c"gpu"].into_iter().position(|t| t == tab) {
            all.window.pick = Some(tab);
        }
        all.wants_editor = !is_ready;
        let was_open = core::mem::replace(&mut all.is_open, true);
        if !was_open {
            all.turned_recording_on = !host.look().is_recording;
            all.numbers.frames.tasks = 0;
        }
        was_open
    };
    if !was_open {
        (host.record)(true);
        (host.editor)(Editor::WindowOn);
    }
    if is_ready {
        show_editor(host);
    }
}
/// Holds what is shown, or goes on.
#[no_mangle]
pub extern "C" fn xr_rs_timeline_freeze() {
    FROZEN.fetch_xor(true, Relaxed);
}
/// With the next frame
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_log() {
    let Some(host) = host() else { return };
    if host.look().is_recording {
        LOG_WANTED.store(true, Relaxed);
    } else {
        host.say("* [gpu_timeline] recording is off, r__gpu_timeline 1 or gpu_timeline starts it");
    }
}
/// Once in each frame while the window is open
/// # Safety
/// See above. ImGui may be used now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_draw() {
    let Some(host) = host() else { return };
    if locked(&ALL).wants_editor {
        show_editor(host);
    }
    // It is there only while the editor is, like all its windows.
    if !(host.is_editor_shown)() {
        return close_window(host);
    }
    let has_input = (host.has_editor_input)();
    let look = host.look();
    let is_open = {
        let all = &mut *locked(&ALL);
        // Whoever gives the input back takes it again themselves.
        all.turned_input_on &= has_input;
        if all.read_frame != look.frame {
            all.read_frame(host, &look);
        }
        let adapter = &mut all.adapter;
        all.window.draw(Ui::new(), &mut all.numbers, &look, || (host.now)(), || card_memory(adapter, &look))
    };
    if !is_open {
        close_window(host);
    }
}
/// Gives up everything that belongs to the graphics card.
/// # Safety
/// Direct3D must still be there.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_timeline_forget() {
    let mut all = locked(&ALL);
    all.recorder.forget();
    release(&mut all.adapter);
    all.numbers.latest = numbers::Resolved::default();
    all.window.forget();
    THREAD.store(0, Relaxed);
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts() {
        use super::*;
        assert_eq!((size_of::<Look>(), size_of::<Host>(), size_of::<Record>()), (64, 88, 144));
        assert_eq!(size_of::<ui::UiLook>(), 52);
    }
}
