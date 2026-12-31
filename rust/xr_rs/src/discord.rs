//! What Discord is told of the game, through the C interface of Discord's library. Port of the parts about Discord
//! of `src/xrEngine/x_ray.cpp` and `device.cpp`. Which texts it gets is in [`crate::app_shell`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::app_shell::Presence;
use crate::application;
use crate::engine_cpp::{during, imports, say, the, During};
use crate::game_settings::{discord_update_rate, flags::rsDiscord};
use crate::graphics::settings::psDeviceFlags2;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::time::Duration;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: i32 = 2;
const CLIENT: i64 = 477_910_171_964_801_060;
/// The game also runs without Discord.
const NOT_REQUIRED: u64 = 1;
const ERRORS: i32 = 1;

/// `DiscordActivity`
#[repr(C)]
struct Activity {
    kind: i32,
    application: i64,
    name: [u8; 128],
    state: [u8; 128],
    details: [u8; 128],
    start: i64,
    end: i64,
    large_image: [u8; 128],
    large_text: [u8; 128],
    small_image: [u8; 128],
    small_text: [u8; 128],
    party: [u8; 128],
    party_size: [i32; 2],
    secrets: [[u8; 128]; 3],
    is_instance: bool,
}
const _: () = assert!(size_of::<Activity>() == 1456);

/// An object of the library begins with its functions, of which these are used.
type Object<T> = *mut T;
#[repr(C)]
struct Core {
    _destroy: *const c_void,
    run_callbacks: unsafe extern "C" fn(Object<Core>) -> i32,
    set_log_hook: unsafe extern "C" fn(Object<Core>, i32, *mut c_void, unsafe extern "C" fn(*mut c_void, i32, *const c_char)),
    _application_user_image: [*const c_void; 3],
    activities: unsafe extern "C" fn(Object<Core>) -> Object<Activities>,
}
#[repr(C)]
struct Activities {
    _register: [*const c_void; 2],
    update: unsafe extern "C" fn(Object<Activities>, *mut Activity, *mut c_void, unsafe extern "C" fn(*mut c_void, i32)),
    clear: unsafe extern "C" fn(Object<Activities>, *mut c_void, unsafe extern "C" fn(*mut c_void, i32)),
}

/// `DiscordCreateParams`: the game wants to hear of nothing, so all lists of events are null.
#[repr(C)]
struct Wish {
    client: i64,
    flags: u64,
    events: *mut c_void,
    to: *mut c_void,
    lists: [List; 12],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct List {
    events: *mut c_void,
    version: i32,
}
const _: () = assert!(size_of::<Wish>() == 224);

imports! { "";
    fn DiscordCreate(version: i32, wish: *mut Wish, core: *mut *mut Core) -> i32;
}

struct Discord {
    core: *mut Core,
    activity: Box<Activity>,
    texts: Box<Presence>,
}
// SAFETY: only used under the lock.
unsafe impl Send for Discord {}

/// None: there is no Discord.
static DISCORD: Mutex<Option<Discord>> = Mutex::new(None);
fn discord() -> MutexGuard<'static, Option<Discord>> {
    DISCORD.lock().unwrap_or_else(PoisonError::into_inner)
}

unsafe extern "C" fn log(_: *mut c_void, _: i32, text: *const c_char) {
    say([b"[Discord RPC]: ", CStr::from_ptr(text).to_bytes()].concat());
}
unsafe extern "C" fn done(_: *mut c_void, _: i32) {}

fn put(to: &mut [u8; 128], text: &[u8]) {
    let n = text.len().min(127);
    to[..n].copy_from_slice(&text[..n]);
    to[n..].fill(0);
}

impl Discord {
    unsafe fn show(&mut self) {
        let activities = ((*self.core).activities)(self.core);
        ((*activities).update)(activities, &mut *self.activity, null_mut(), done);
    }
    unsafe fn update(&mut self) {
        let p = the();
        self.texts.fill(&mut *p.discord, &*p.discord_texts);
        let (a, t) = (&mut *self.activity, &*self.texts);
        a.state = t.state;
        let places = [&mut a.details, &mut a.large_image, &mut a.large_text, &mut a.small_image, &mut a.small_text];
        for (to, text) in places.into_iter().zip(t.wanted()) {
            if let Some(text) = text {
                *to = *text;
            }
        }
        self.show();
    }
}

/// `Init_Discord`
pub(crate) unsafe fn begin() {
    let mut wish = Wish { client: CLIENT, flags: NOT_REQUIRED, events: null_mut(), to: null_mut(), lists: [List { events: null_mut(), version: 1 }; 12] };
    wish.lists[7].version = 2; // the one for the overlay
    let mut core = null_mut();
    if DiscordCreate(VERSION, &mut wish, &mut core) != 0 || core.is_null() {
        return say("[Discord RPC] Failed to create Discord RPC");
    }
    ((*core).set_log_hook)(core, ERRORS, null_mut(), log);
    say("[Discord RPC] Created successfully!");

    // SAFETY: numbers and bytes
    let mut activity: Box<Activity> = Box::new(core::mem::zeroed());
    activity.start = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64);
    put(&mut activity.large_image, b"gamelogo");
    let mut new = Discord { core, activity, texts: Box::default() };
    new.show();
    *discord() = Some(new);
}

/// Discord shows nothing more of the game.
pub(crate) fn clear() {
    if let Some(d) = &*discord() {
        unsafe {
            let activities = ((*d.core).activities)(d.core);
            ((*activities).clear)(activities, null_mut(), done);
        }
    }
}

/// Tells it from time to time, on a thread of its own, until the application ends.
pub(crate) fn watch() {
    let work = || {
        while application::is_there() {
            if psDeviceFlags2.get() & rsDiscord != 0 && discord().is_some() {
                during(During::Discord, || {
                    if let Some(d) = &mut *discord() {
                        unsafe {
                            ((*d.core).run_callbacks)(d.core);
                            d.update();
                        }
                    }
                });
                std::thread::sleep(Duration::from_secs_f32(discord_update_rate.get()));
            } else {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        say("[Discord] pApp destroyed, killing thread");
    };
    // Without it the game goes on as well.
    let _ = std::thread::Builder::new().name("X-RAY Discord thread".into()).spawn(work);
}

