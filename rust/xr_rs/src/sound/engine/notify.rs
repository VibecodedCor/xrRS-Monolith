//! Hears from Windows that a sound device came, went, or is the default one now (`IMMNotificationClient`)

use crate::windows_api::CoCreateInstance;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};

type Guid = [u8; 16];
type Id = *const u16;
type This = *const Listener;

const UNKNOWN: Guid = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const LISTENER: Guid = guid(0x7991EEC9, 0x7E89, 0x4D85, [0x83, 0x90, 0x6C, 0x70, 0x3C, 0xEC, 0x60, 0xC0]);
const DEVICES: Guid = guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
const DEVICES_FACE: Guid = guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}

#[repr(C)]
struct Table {
    query: unsafe extern "system" fn(This, *const Guid, *mut This) -> i32,
    add_ref: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    state_changed: unsafe extern "system" fn(This, Id, u32) -> i32,
    added: unsafe extern "system" fn(This, Id) -> i32,
    removed: unsafe extern "system" fn(This, Id) -> i32,
    default_changed: unsafe extern "system" fn(This, flow: u32, role: u32, Id) -> i32,
    /// The last one is a `PROPERTYKEY`, of which Windows hands over the address.
    property_changed: unsafe extern "system" fn(This, Id, *const c_void) -> i32,
}

#[repr(C)]
struct Listener(&'static Table);

/// It is there for good, so nobody counts who uses it.
static ME: Listener = Listener(&Table { query, add_ref: count, release: count, state_changed, added: nothing, removed, default_changed, property_changed });

unsafe extern "system" fn query(this: This, face: *const Guid, to: *mut This) -> i32 {
    const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
    // SAFETY: Windows gives both.
    unsafe {
        let is_mine = matches!(*face, UNKNOWN | LISTENER);
        *to = if is_mine { this } else { null_mut() };
        if is_mine { 0 } else { NO_INTERFACE }
    }
}
unsafe extern "system" fn count(_: This) -> u32 {
    1
}
unsafe extern "system" fn nothing(_: This, _: Id) -> i32 {
    0
}

fn news(default_changed: bool) -> i32 {
    if let Some(engine) = super::game::engine() {
        let mark = if default_changed { &engine.default_device_changed } else { &engine.devices_changed };
        mark.store(true, Relaxed);
    }
    0
}
unsafe extern "system" fn state_changed(_: This, _: Id, _: u32) -> i32 {
    news(false)
}
unsafe extern "system" fn removed(_: This, _: Id) -> i32 {
    news(false)
}
unsafe extern "system" fn property_changed(_: This, _: Id, _: *const c_void) -> i32 {
    news(false)
}
/// Only what plays sound counts, and there what programs get that say nothing of what they play.
unsafe extern "system" fn default_changed(_: This, flow: u32, role: u32, _: Id) -> i32 {
    const PLAYS: u32 = 0;
    const USUAL: u32 = 0;
    if (flow, role) == (PLAYS, USUAL) { news(true) } else { 0 }
}

/// `IMMDeviceEnumerator`
#[repr(C)]
struct DevicesTable {
    query: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut Devices) -> u32,
    others: [usize; 3],
    listen: unsafe extern "system" fn(*mut Devices, This) -> i32,
    no_longer_listen: unsafe extern "system" fn(*mut Devices, This) -> i32,
}
#[repr(C)]
struct Devices(*const DevicesTable);

static FROM: AtomicPtr<Devices> = AtomicPtr::new(null_mut());
static HAS_COM: AtomicBool = AtomicBool::new(false);

#[link(name = "ole32")]
extern "system" {
    fn CoInitialize(reserved: *mut c_void) -> i32;
    fn CoUninitialize();
}

pub(super) fn begin() {
    const OTHER_MODE: i32 = 0x8001_0106_u32 as i32; // somebody has begun already, and that is fine
    const ANYWHERE: u32 = 1 | 2 | 4 | 16;
    // SAFETY: as Microsoft says. Each is ended in `end`, on the same thread.
    unsafe {
        let begun = CoInitialize(null_mut());
        if begun < 0 && begun != OTHER_MODE {
            return;
        }
        let mut devices = null_mut();
        if CoCreateInstance(&DEVICES, null_mut(), ANYWHERE, &DEVICES_FACE, &mut devices) >= 0 {
            let devices = devices.cast::<Devices>();
            ((*(*devices).0).listen)(devices, &ME);
            FROM.store(devices, Relaxed);
            HAS_COM.store(begun >= 0, Relaxed);
        } else if begun >= 0 {
            CoUninitialize();
        }
    }
}

pub(super) fn end() {
    let devices = FROM.swap(null_mut(), Relaxed);
    // SAFETY: as in `begin`
    unsafe {
        if !devices.is_null() {
            ((*(*devices).0).no_longer_listen)(devices, &ME);
            ((*(*devices).0).release)(devices);
        }
        if HAS_COM.swap(false, Relaxed) {
            CoUninitialize();
        }
    }
}
