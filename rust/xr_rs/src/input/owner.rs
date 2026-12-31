//! `CInput` (`src/xrEngine/xr_input.h`): owns the devices, the state and the stack of receivers, of which the topmost is told
//! everything.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! A receiver may capture and release the input, take the devices away or make Windows send messages that do so, all while it is
//! told something. So nothing is borrowed and no lock is held while the game is called. What a receiver throws goes through here.

use super::devices::{self, Device, DirectInput, Held, Wanted};
use super::receivers::{self, table, Own, Receiver, Table};
use super::{find_receiver, receiver_below, Event, Kind, State};
use crate::callback_lists::{xr_rs_callbacks_add, xr_rs_callbacks_remove};
use crate::engine_cpp::{self as cpp, the, List, OnIt, Told, Which};
use crate::engine_device::data;
use crate::engine_settings::g_screenmode;
use crate::game_settings::{KEYBOARDBUFFERSIZE, MOUSEBUFFERSIZE};
use crate::windows_api::SendMessageA;
use crate::{configs, events, stats};
use core::cell::{Cell, OnceCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{
    AtomicPtr,
    Ordering::{Acquire, Release},
};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// An axis that has not moved for so many milliseconds has stopped.
const STOP_AFTER: u32 = 25;
/// `REG_PRIORITY_HIGH`, `REG_PRIORITY_NORMAL`
const HIGH: i32 = 0x3333_3333;
const NORMAL: i32 = 0x2222_2222;

/// Other threads may only ask what is held, and who is on top. The rest is for the main thread.
pub struct Input {
    // In the order in which they are let go
    mouse: OnceCell<Device>,
    keyboard: OnceCell<Device>,
    direct_input: OnceCell<DirectInput>,
    state: State,
    receivers: Mutex<Vec<usize>>,
    now: Cell<u32>,
    /// Alt+F4 was pressed: the keyboard is not read any more
    quitting: Cell<bool>,
    /// Kept from frame to frame
    key_events: Cell<Vec<Event>>,
    mouse_events: Cell<Vec<Event>>,
}

/// `pInput`: null before the first and after the last use
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static pInput: AtomicPtr<Input> = AtomicPtr::new(null_mut());

fn the_input() -> Option<&'static Input> {
    // SAFETY: it is freed at the end of the program, when nobody types.
    unsafe { pInput.load(Acquire).as_ref() }
}

/// The receiver that is always there
static NOBODY: Own = Own::new(&Table::USUAL);

static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));
static COMES: Told<OnIt> = Told::new(&(on_comes as OnIt));
static GOES: Told<OnIt> = Told::new(&(on_goes as OnIt));
unsafe extern "C-unwind" fn on_frame(_: *mut c_void) {
    let counted = stats::begin(|s| &mut s.input);
    if let Some(input) = the_input() {
        input.frame(cpp::time(Which::Real).wrapping_add((*the().data).ahead));
    }
    counted.end();
}
unsafe extern "C-unwind" fn on_comes(_: *mut c_void) {
    comes();
}
unsafe extern "C-unwind" fn on_goes(_: *mut c_void) {
    goes(false);
}

/// The events that wait at a device. The list is all zeros where the device wrote nothing.
fn fetch(device: &Device, kept: &Cell<Vec<Event>>, size: i32) -> (Vec<Event>, Option<usize>) {
    let mut events = kept.take();
    events.clear();
    events.resize(size.max(0) as usize, Event::default());
    let count = device.events(&mut events);
    (events, count)
}

/// Alt+Tab, in full screen
fn minimize() {
    const WM_SYSCOMMAND: u32 = 0x112;
    const SC_MINIMIZE: usize = 0xf020;
    if g_screenmode.get() == 2 {
        // SAFETY: it is the window of the game.
        unsafe { SendMessageA(*the().window, WM_SYSCOMMAND, SC_MINIMIZE, 0) };
    }
}

impl Input {
    /// What failed, and why
    fn open(&self) -> Result<(), (i32, &'static str)> {
        // SAFETY: the window is there, and stays where its address is.
        let window = unsafe { *the().window };
        let main = DirectInput::new().map_err(|e| (e, "DirectInput"))?;
        let main = self.direct_input.get_or_init(|| main);
        let all = [(&self.keyboard, false, KEYBOARDBUFFERSIZE.get(), "the keyboard"), (&self.mouse, true, MOUSEBUFFERSIZE.get(), "the mouse")];
        for (to, is_mouse, buffer, name) in all {
            let (device, has_level) = main.open(&Wanted { is_mouse, buffer: buffer as u32, window, exclusive: false }).map_err(|e| (e, name))?;
            if !has_level {
                configs::log(b"! INPUT: Can't set coop level. Emulation???");
            }
            to.get_or_init(|| device);
        }
        Ok(())
    }

    fn receivers(&self) -> MutexGuard<'_, Vec<usize>> {
        self.receivers.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn top(&self) -> Option<Receiver> {
        self.receivers().last().map(|&r| r as Receiver)
    }

    fn tell(&self, kind: Kind, a: i32, b: i32) {
        if let Some(top) = self.top() {
            // SAFETY: a receiver leaves the stack before it goes.
            unsafe { receivers::tell(top, kind, a, b) };
        }
    }

    /// While a level loads nobody is told.
    fn is_loading(&self) -> bool {
        // SAFETY: as `data` promises
        unsafe { (&raw const (*data()).hidden_left).read_volatile() != 0 }
    }

    /// `KeyUpdate`
    fn update_keys(&self) {
        let Some(device) = self.keyboard.get().filter(|_| !self.quitting.get()) else { return };
        let (mut events, count) = fetch(device, &self.key_events, KEYBOARDBUFFERSIZE.get());
        if let Some(count) = count {
            self.keys(&mut events[..count]);
        }
        self.key_events.set(events);
    }

    fn keys(&self, events: &mut [Event]) {
        if self.state.note_keys(events) {
            self.quitting.set(true);
            events::defer(c"KERNEL:disconnect", 0, 0);
            return events::defer(c"KERNEL:quit", 0, 0);
        }
        if !self.is_loading() && self.state.tell_keys(events, |kind, a, b| self.tell(kind, a, b)) {
            minimize();
        }
    }

    /// `MouseUpdate`
    fn update_mouse(&self) {
        let Some(device) = self.mouse.get() else { return };
        let (events, count) = fetch(device, &self.mouse_events, MOUSEBUFFERSIZE.get());
        if let Some(count) = count.filter(|_| !self.is_loading()) {
            self.state.mouse(&events[..count], devices::swapped(), self.now.get(), STOP_AFTER, |kind, a, b| self.tell(kind, a, b));
        }
        self.mouse_events.set(events);
    }

    fn frame(&self, now: u32) {
        self.now.set(now);
        self.update_keys();
        self.update_mouse();
    }

    /// `iCapture`: the one before it is told what happened until now.
    fn capture(&self, receiver: usize) {
        self.update_mouse();
        self.update_keys();
        self.tell(Kind::Deactivate, 0, 0);
        self.receivers().push(receiver);
        self.tell(Kind::Activate, 0, 0);
        self.state.forget_moves();
    }

    /// `iRelease`
    fn release(&self, receiver: usize) {
        if self.top() == Some(receiver as Receiver) {
            self.tell(Kind::Deactivate, 0, 0);
            // Whoever is on top by now: it may have captured or released in between
            self.receivers().pop();
            return self.tell(Kind::Activate, 0, 0);
        }
        let above = {
            let mut receivers = self.receivers();
            let at = find_receiver(&receivers, receiver);
            at.and_then(|at| {
                receivers.remove(at);
                receivers.get(at).copied()
            })
        };
        if let Some(above) = above {
            let above = above as Receiver;
            // SAFETY: as in `tell`
            unsafe { (table(above).released_below)(above, receiver as Receiver) };
        }
    }

    fn devices(&self) -> impl Iterator<Item = &Device> {
        self.mouse.get().into_iter().chain(self.keyboard.get())
    }
}

/// The keyboard and the mouse are there from now on.
pub(crate) fn begin() {
    configs::log(b"Starting INPUT device...");
    let input = Input {
        mouse: OnceCell::new(),
        keyboard: OnceCell::new(),
        direct_input: OnceCell::new(),
        state: State::default(),
        receivers: Mutex::new(vec![NOBODY.address() as usize]),
        now: Cell::new(0),
        quitting: Cell::new(false),
        key_events: Cell::default(),
        mouse_events: Cell::default(),
    };
    if let Err((answer, what)) = input.open() {
        configs::stop(format!("Can't open {what}: error {answer:08x}").as_bytes());
    }
    pInput.store(Box::into_raw(Box::new(input)), Release);
    // SAFETY: the lists and these three stay.
    unsafe {
        xr_rs_callbacks_add(&mut *the().list(List::Activate), COMES.object(), NORMAL, 0);
        xr_rs_callbacks_add(&mut *the().list(List::Deactivate), GOES.object(), HIGH, 0);
        xr_rs_callbacks_add(&mut *the().list(List::Frame), FRAME.object(), HIGH, 0);
    }
}
/// `~CInput`
pub(crate) fn end() {
    let input = pInput.swap(null_mut(), Acquire);
    if input.is_null() {
        return;
    }
    // SAFETY: as in `begin`, which made it
    let mut input = unsafe {
        xr_rs_callbacks_remove(&mut *the().list(List::Frame), FRAME.object());
        xr_rs_callbacks_remove(&mut *the().list(List::Deactivate), GOES.object());
        xr_rs_callbacks_remove(&mut *the().list(List::Activate), COMES.object());
        Box::from_raw(input)
    };
    drop(input.mouse.take());
    drop(input.keyboard.take());
    let left = input.direct_input.get().map_or(0, DirectInput::references);
    configs::log(format!("Input: {left}").as_bytes());
}

/// The window has come to the front.
pub(crate) fn comes() {
    let Some(input) = the_input() else { return };
    input.tell(Kind::Activate, 0, 0);
    input.devices().for_each(|d| _ = d.acquire());
    input.state.forget();
}
/// The window has gone from the front, or the game wants all keys up (`soft`).
pub(crate) fn goes(soft: bool) {
    let Some(input) = the_input() else { return };
    input.tell(Kind::Deactivate, 0, 0);
    if !soft {
        input.devices().for_each(Device::unacquire);
    }
    input.state.forget();
}

/// On top of all others: from now on this one is told.
pub(crate) fn capture(receiver: Receiver) {
    if let Some(input) = the_input() {
        input.capture(receiver as usize);
    }
}
pub(crate) fn release(receiver: Receiver) {
    if let Some(input) = the_input() {
        input.release(receiver as usize);
    }
}
/// Any thread, as the next one. Buttons of the mouse are keys from [`super::FIRST_BUTTON`] on.
pub(crate) fn held(key: i32) -> bool {
    the_input().is_some_and(|input| input.state.held(key, key >= super::FIRST_BUTTON && devices::swapped()))
}
pub(crate) fn button_held(button: i32) -> bool {
    the_input().is_some_and(|input| input.state.button_held(button, (button == 0 || button == 1) && devices::swapped()))
}

// ---- for C++, declared in src/xrEngine/xr_input.h and IInputReceiver.h ----------------------------

#[no_mangle]
pub extern "C-unwind" fn xr_rs_input_capture(receiver: Receiver) {
    capture(receiver);
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_input_release(receiver: Receiver) {
    release(receiver);
}
/// All keys are up.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_input_let_all_go() {
    goes(true);
}
#[no_mangle]
pub extern "C" fn xr_rs_input_forget_buttons() {
    if let Some(input) = the_input() {
        input.state.forget_buttons();
    }
}
#[no_mangle]
pub extern "C" fn xr_rs_input_held(key: i32) -> bool {
    held(key)
}
/// The topmost receiver
#[no_mangle]
pub extern "C" fn xr_rs_input_top() -> Receiver {
    the_input().and_then(Input::top).unwrap_or(null_mut())
}
/// The one under a receiver, or null
#[no_mangle]
pub extern "C" fn xr_rs_input_below(receiver: Receiver) -> Receiver {
    the_input().and_then(|input| receiver_below(&input.receivers(), receiver as usize)).unwrap_or(0) as Receiver
}

/// `get_dik_name`. False if the key has no name. The keyboard gives it in the language of its layout. If the page of the computer does
/// not have the letters of that, it is what the key is called in the United States.
///
/// # Safety
/// `to` must have room for `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_input_key_name(key: i32, to: *mut u8, size: i32) -> bool {
    let keyboard = the_input().and_then(|input| input.keyboard.get());
    match keyboard.and_then(|k| k.key_name(key as u32, |name| devices::to_page(name, to, size))).flatten() {
        Some(true) => true,
        Some(false) => match devices::letter_of(key as u32) {
            Some(letter) if size > 1 => {
                to.cast::<[u8; 2]>().write([letter, 0]);
                true
            }
            _ => false,
        },
        None => false,
    }
}

/// `dik_to_text`: false if it types nothing. `held`: 1 Shift, 2 Caps Lock, 4 Ctrl, 8 Alt, 16 the right Alt
pub(crate) fn type_key(key: i32, held: u32, to: &mut [u8]) -> bool {
    let bit = |bit: u32| held & bit != 0;
    let held = Held { shift: bit(1), capitals: bit(2), control: bit(4), alt: bit(8), alt_gr: bit(16) };
    devices::type_key(key as u32, held, to)
}
