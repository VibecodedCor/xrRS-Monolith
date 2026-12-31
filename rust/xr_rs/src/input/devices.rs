//! DirectInput 8: its two interfaces as far as the engine uses them, written down by hand, and what keys type.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::Event;
use crate::windows_api::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};

/// `HRESULT`. Below 0: it failed
pub type Answer = i32;
pub const OK: Answer = 0;
const INPUT_LOST: Answer = 0x8007_001e_u32 as i32;
const NOT_ACQUIRED: Answer = 0x8007_000c_u32 as i32;
const NOT_THERE: Answer = 0x8000_4001_u32 as i32;
const VERSION: u32 = 0x0800;

const EXCLUSIVE: u32 = 1;
const NOT_EXCLUSIVE: u32 = 2;
const FOREGROUND: u32 = 4;
const NO_WINDOWS_KEY: u32 = 16;

/// Properties have small numbers in place of the address of a GUID.
const BUFFER_SIZE: usize = 1;
const KEY_NAME: usize = 20;
const OF_DEVICE: u32 = 0;
const BY_OFFSET: u32 = 1;

type Object<T> = *mut *const T;
type Skipped<const N: usize> = [usize; N];

#[repr(C)]
struct MainTable {
    _query: usize,
    add_ref: unsafe extern "system" fn(Object<MainTable>) -> u32,
    release: unsafe extern "system" fn(Object<MainTable>) -> u32,
    create_device: unsafe extern "system" fn(Object<MainTable>, *const c_void, *mut Object<DeviceTable>, *mut c_void) -> Answer,
}

#[repr(C)]
struct DeviceTable {
    _query_and_add_ref: Skipped<2>,
    release: unsafe extern "system" fn(Object<DeviceTable>) -> u32,
    _capabilities_and_objects: Skipped<2>,
    get_property: unsafe extern "system" fn(Object<DeviceTable>, usize, *mut Property) -> Answer,
    set_property: unsafe extern "system" fn(Object<DeviceTable>, usize, *const Property) -> Answer,
    acquire: unsafe extern "system" fn(Object<DeviceTable>) -> Answer,
    unacquire: unsafe extern "system" fn(Object<DeviceTable>) -> Answer,
    _state: usize,
    get_data: unsafe extern "system" fn(Object<DeviceTable>, u32, *mut Event, *mut u32, u32) -> Answer,
    set_format: unsafe extern "system" fn(Object<DeviceTable>, *const c_void) -> Answer,
    _notification: usize,
    set_level: unsafe extern "system" fn(Object<DeviceTable>, *mut c_void, u32) -> Answer,
}

/// `DIPROPHEADER`
#[repr(C)]
struct Property {
    size: u32,
    header_size: u32,
    object: u32,
    how: u32,
}

impl Property {
    fn new<T>(object: u32, how: u32) -> Self {
        Self { size: size_of::<T>() as u32, header_size: size_of::<Property>() as u32, object, how }
    }
}

/// `DIPROPDWORD`
#[repr(C)]
struct NumberProperty {
    header: Property,
    number: u32,
}

/// `DIPROPSTRING`
#[repr(C)]
struct TextProperty {
    header: Property,
    text: [u16; 260],
}

/// `IID_IDirectInput8A`, `GUID_SysKeyboard` and `GUID_SysMouse`
const INTERFACE: [u8; 16] = [0x30, 0x80, 0x79, 0xbf, 0x3a, 0x48, 0xa2, 0x4d, 0xaa, 0x99, 0x5d, 0x64, 0xed, 0x36, 0x97, 0x00];
const KEYBOARD: [u8; 16] = [0x61, 0x2b, 0x1d, 0x6f, 0xa0, 0xd5, 0xcf, 0x11, 0xbf, 0xc7, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00];
const MOUSE: [u8; 16] = [0x60, 0x2b, 0x1d, 0x6f, 0xa0, 0xd5, 0xcf, 0x11, 0xbf, 0xc7, 0x44, 0x45, 0x53, 0x54, 0x00, 0x00];

/// What the events of a device are: tables of Microsoft
mod formats {
    use core::ffi::c_void;
    #[cfg(windows)]
    // In dinput8.lib itself, not in its DLL: so without `#[link]`, which would make them imports
    extern "C" {
        static c_dfDIKeyboard: [u8; 32];
        static c_dfDIMouse2: [u8; 32];
    }
    pub fn of(is_mouse: bool) -> *const c_void {
        #[cfg(windows)]
        // SAFETY: only their addresses
        return if is_mouse { &raw const c_dfDIMouse2 } else { &raw const c_dfDIKeyboard }.cast();
        #[cfg(not(windows))]
        return is_mouse as usize as *const c_void;
    }
}

/// The keyboard or the mouse
pub struct Device(Object<DeviceTable>);

/// Which device to open
pub struct Wanted {
    pub is_mouse: bool,
    /// How many events it keeps for us
    pub buffer: u32,
    pub window: *mut c_void,
    pub exclusive: bool,
}

impl Device {
    fn call<T>(&self, call: impl FnOnce(&DeviceTable, Object<DeviceTable>) -> T) -> T {
        call(unsafe { &**self.0 }, self.0)
    }

    pub fn acquire(&self) -> Answer {
        self.call(|t, d| unsafe { (t.acquire)(d) })
    }

    pub fn unacquire(&self) {
        self.call(|t, d| unsafe { (t.unacquire)(d) });
    }

    /// Whether we have it alone, and only while our window is in front
    pub fn set_level(&self, window: *mut c_void, exclusive: bool, flags: u32) -> Answer {
        let alone = if exclusive { EXCLUSIVE } else { NOT_EXCLUSIVE };
        self.call(|t, d| unsafe { (t.set_level)(d, window, alone | FOREGROUND | flags) })
    }

    /// Fetches the events that are waiting and says how many there are. A lost device is taken back
    /// first; `None` if that fails. After any other failure the C++ goes on with the whole list, and so
    /// do we.
    pub fn events(&self, list: &mut [Event]) -> Option<usize> {
        let mut count = list.len() as u32;
        let mut fetch = || self.call(|t, d| unsafe { (t.get_data)(d, size_of::<Event>() as u32, list.as_mut_ptr(), &mut count, 0) });
        let answer = fetch();
        if (answer == INPUT_LOST || answer == NOT_ACQUIRED) && (self.acquire() != OK || fetch() != OK) {
            return None;
        }
        Some((count as usize).min(list.len()))
    }

    /// What the keyboard's driver calls a key, up to the first zero
    pub fn key_name<T>(&self, key: u32, with: impl FnOnce(&[u16]) -> T) -> Option<T> {
        let mut name = TextProperty { header: Property::new::<TextProperty>(key, BY_OFFSET), text: [0; 260] };
        if self.call(|t, d| unsafe { (t.get_property)(d, KEY_NAME, (&raw mut name).cast()) }) < 0 {
            return None;
        }
        let end = name.text.iter().position(|&c| c == 0).filter(|&n| n > 0)?;
        Some(with(&name.text[..=end]))
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.unacquire();
        self.call(|t, d| unsafe { (t.release)(d) });
    }
}

/// `IDirectInput8`
pub struct DirectInput(Object<MainTable>);

impl DirectInput {
    pub fn new() -> Result<Self, Answer> {
        let mut made = null_mut();
        let answer = unsafe { DirectInput8Create(GetModuleHandleA(null()), VERSION, &INTERFACE, &mut made, null_mut()) };
        if answer < 0 || made.is_null() { Err(answer) } else { Ok(Self(made.cast())) }
    }

    /// Opens a device. The second is false if it does not know what it means to have it alone.
    pub fn open(&self, w: &Wanted) -> Result<(Device, bool), Answer> {
        let mut made = null_mut();
        let answer = unsafe { ((**self.0).create_device)(self.0, core::ptr::from_ref(if w.is_mouse { &MOUSE } else { &KEYBOARD }).cast(), &mut made, null_mut()) };
        if answer < 0 || made.is_null() {
            return Err(answer);
        }
        let device = Device(made);
        device.call(|t, d| unsafe { (t.set_format)(d, formats::of(w.is_mouse)) });
        let level = device.set_level(w.window, w.exclusive, if w.is_mouse { NO_WINDOWS_KEY } else { 0 });
        if level < 0 && level != NOT_THERE {
            return Err(level);
        }
        let size = NumberProperty { header: Property::new::<NumberProperty>(0, OF_DEVICE), number: w.buffer };
        device.call(|t, d| unsafe { (t.set_property)(d, BUFFER_SIZE, (&raw const size).cast()) });
        Ok((device, level >= 0))
    }

    /// How many hold on to it
    pub fn references(&self) -> u32 {
        unsafe {
            ((**self.0).add_ref)(self.0);
            ((**self.0).release)(self.0)
        }
    }
}

impl Drop for DirectInput {
    fn drop(&mut self) {
        unsafe { ((**self.0).release)(self.0) };
    }
}

const SWAPPED_BUTTONS: i32 = 23;
const SCAN_TO_KEY: u32 = 3;
const SHIFT: usize = 0x10;
const CONTROL: usize = 0x11;
const ALT: usize = 0x12;
const CAPITALS: usize = 0x14;
const DOWN: u8 = 0x80;
const ON: u8 = 1;
/// The page of the game's texts
const CYRILLIC: u32 = 1251;
const NO_LOOKALIKES: u32 = 0x400;

/// What is held while a key is typed
#[derive(Clone, Copy)]
pub struct Held {
    pub shift: bool,
    pub capitals: bool,
    pub control: bool,
    pub alt: bool,
    pub alt_gr: bool,
}

/// Left-handed: the buttons of the mouse are swapped.
pub fn swapped() -> bool {
    unsafe { GetSystemMetrics(SWAPPED_BUTTONS) != 0 }
}

/// Text in the page of this computer, with its zero
/// `None` if it does not fit, or false if the page has not all of its letters.
pub fn to_page(text: &[u16], to: *mut u8, size: i32) -> Option<bool> {
    let mut is_poorer = 0;
    let count = unsafe { WideCharToMultiByte(0, NO_LOOKALIKES, text.as_ptr(), -1, to, size, null(), &mut is_poorer) };
    (count != 0).then_some(is_poorer == 0)
}

/// What is on a key of a keyboard for the United States
pub fn letter_of(key: u32) -> Option<u8> {
    const ROWS: [(u32, &[u8]); 3] = [(0x10, b"QWERTYUIOP[]"), (0x1E, b"ASDFGHJKL;'`"), (0x2B, b"\\ZXCVBNM,./")];
    ROWS.iter().find_map(|(first, row)| row.get(key.checked_sub(*first)? as usize).copied())
}

/// `dik_to_text`: what a key types with the present layout, in the page of the game's texts. False if
/// nothing, or something the game cannot show. `to` ends with a zero either way.
pub fn type_key(key: u32, held: Held, to: &mut [u8]) -> bool {
    if to.len() <= 1 {
        return false;
    }
    to[0] = 0;
    let layout = unsafe { GetKeyboardLayout(0) };
    let virtual_key = unsafe { MapVirtualKeyExA(key, SCAN_TO_KEY, layout) };
    if virtual_key == 0 {
        return false;
    }
    let mut keys = [0u8; 256];
    let down = |yes| if yes { DOWN } else { 0 };
    keys[SHIFT] = down(held.shift);
    // The right Alt is Ctrl and Alt together
    keys[CONTROL] = down(held.control || held.alt_gr);
    keys[ALT] = down(held.alt || held.alt_gr);
    keys[CAPITALS] = if held.capitals { ON } else { 0 };
    let mut text = [0u16; 8];
    let mut translate = |keys: &[u8; 256]| unsafe { ToUnicodeEx(virtual_key, key, keys.as_ptr(), text.as_mut_ptr(), 8, 0, layout) };
    let count = translate(&keys);
    if count <= 0 {
        if count == -1 {
            translate(&[0; 256]); // an accent that waits for its letter: Windows is to forget it
        }
        return false;
    }
    if text[0] < 0x20 {
        return false;
    }
    let mut unknown = 0;
    let size = unsafe { WideCharToMultiByte(CYRILLIC, NO_LOOKALIKES, text.as_ptr(), count, to.as_mut_ptr(), to.len() as i32 - 1, c"?".as_ptr().cast(), &mut unknown) };
    if size <= 0 {
        return false;
    }
    to[size as usize] = 0;
    unknown == 0
}
