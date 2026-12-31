//! The offline world as a thing of the game: what the scheduler calls, how it begins and ends together with a game, and how the level
//! that is played loads beside it. From `CALifeSimulator` in `src/xrGame/alife_simulator.cpp`.
//!
//! Original code by Dmitriy Iassenev (GSC Game World), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::game::{self, life, with};
use super::{switching, world};
use crate::work_lists;
use crate::configs::{log, stop, SharedStr};
use crate::core_math::start::is_given;
use crate::engine_core::threads;
use crate::engine_cpp;
use crate::engine_device::data;
use crate::entities::calls::{tell, NoArguments};
use crate::entities::cast;
use crate::entities::fields::set_text;
use crate::file_system::game::files;
use crate::game_commands::xr_rs_last_save_set;
use crate::game_server;
use crate::game_settings::{flags::mtALife, g_mt_config};
use crate::interface::main_menu::xr_rs_main_menu_delete_start;
use crate::navigation::here;
use crate::num;
use crate::scheduler::{self, Planned, Table};
use crate::scripts::class_makers::xr_rs_object_classes_forget;
use crate::scripts::engine::engine;
use crate::{ai_space, loading_screen, the_level};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The section of the settings
const SECTION: &[u8] = b"alife";

/// What a game is started with: `IGame_Persistent::params`
#[repr(C)]
pub struct Start {
    game_or_spawn: [u8; 256],
    game_type: [u8; 256],
    alife: [u8; 256],
    new_or_load: [u8; 256],
}

fn text(of: &[u8; 256]) -> &[u8] {
    of.split(|&c| c == 0).next().unwrap_or_default()
}

fn write(to: &mut [u8; 256], text: &[u8]) {
    let size = text.len().min(255);
    to[..size].copy_from_slice(&text[..size]);
    to[size] = 0;
}

/// `CALifeSimulator`. Scripts hold its address as `alife()`.
#[repr(C)]
pub struct Simulator {
    planned: Planned,
    /// The first round is always the main thread's.
    has_updated: AtomicBool,
}

/// There from when the scripts have begun anew until all objects are gone. The world itself ([`life`]) begins before and ends after that.
static NOW: AtomicPtr<Simulator> = AtomicPtr::new(null_mut());
/// Milliseconds between two rounds of the scheduled objects
static RANGE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// The level that loads on another thread
static LOADING: Mutex<Option<Receiver<()>>> = Mutex::new(None);
/// Configs that objects have besides the lines of their sections, each read once. None: there is no such file.
static CONFIGS: Mutex<Option<HashMap<Vec<u8>, Option<CString>>>> = Mutex::new(None);

static TABLE: Table = Table::new(scale, scheduled, needed);

unsafe extern "C-unwind" fn scale(_: usize) -> f32 {
    if (*life()).settings.scheduled_microseconds != 0 {
        0.0
    } else {
        0.5
    }
}
unsafe extern "C-unwind" fn needed(_: usize) -> bool {
    true
}
unsafe extern "C-unwind" fn scheduled(me: usize, _: u32) {
    if game::clock().is_none() {
        return;
    }
    if (*(me as *const Simulator)).has_updated.swap(true, Relaxed) && g_mt_config.get() & mtALife != 0 {
        return work_lists::xr_rs_later(null_mut(), update_beside);
    }
    update();
}

unsafe extern "C-unwind" fn update_beside(_: *mut c_void) {
    update();
}

/// What is due now
unsafe fn update() {
    let [min, max] = [0, 1].map(|at| RANGE[at].load(Relaxed));
    with(|host| switching::update(life(), game_server::time_of_frame(), min, max, (*data()).hidden_left > 0, host));
}

/// Null while there is none
#[no_mangle]
pub extern "C" fn xr_rs_alife() -> *mut Simulator {
    NOW.load(Relaxed)
}

fn configs() -> MutexGuard<'static, Option<HashMap<Vec<u8>, Option<CString>>>> {
    CONFIGS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn line_of(key: &[u8]) -> &'static [u8] {
    game::line_in(SECTION, key).unwrap_or_else(|| {
        stop(&[b"Can't find variable ", key, b" in [alife]"].concat());
        b""
    })
}

/// Scripts begin anew, and with them all that has something of theirs.
unsafe fn restart_scripts() {
    if is_given("keep_lua") {
        return;
    }
    xr_rs_main_menu_delete_start(true);
    xr_rs_object_classes_forget();
    engine().start();
}

/// A game begins: the one that was chosen, new or saved.
///
/// # Safety
/// The main thread. There is a server, and no other world. That goes for all here.
pub(crate) unsafe fn begin() {
    let [min, max] = [&b"schedule_min"[..], b"schedule_max"].map(|key| num::atoi(line_of(key)) as u32);
    RANGE[0].store(min, Relaxed);
    RANGE[1].store(max, Relaxed);
    let me = Box::into_raw(Box::new(Simulator { planned: Planned::new(&TABLE, min, max), has_updated: AtomicBool::new(false) }));
    game::begin_world(me.cast(), engine_cpp::now() as u32);
    *configs() = Some(HashMap::new());
    scheduler::xr_rs_scheduler_register(me as usize, 0);
    restart_scripts();
    NOW.store(me, Relaxed);

    let start = &*crate::persistent::options().cast::<Start>();
    let name = text(&start.game_or_spawn).to_vec();
    if name.is_empty() || text(&start.alife) != b"alife" || text(&start.game_type) != b"single" {
        stop(b"Invalid server options!");
    }
    let kind = text(&start.new_or_load).to_vec();
    game_server::here().set_options(&[&name[..], b"/single/alife"].concat());
    if !tell(line_of(b"start_game_callback"), NoArguments) {
        stop(b"failed to get start game callback");
    }

    let name = CString::new(name).unwrap_or_default();
    with(|host| world::load(life(), name.to_bytes(), kind != b"load", kind == b"new", host));
    the_level::forget_lists();
    the_level::show_title();
    let loading = LOADING.lock().unwrap_or_else(PoisonError::into_inner).take();
    if loading.is_some_and(|level| level.recv().is_err()) {
        stop(b"The level has not been loaded");
    }

    // Who people can be is read here with the functions of scripts for it, and not when the first of them comes.
    cast::read_all();
}

/// It ends together with the game.
pub(crate) unsafe fn end() {
    with(|host| world::unload(life(), host));
    let me = NOW.swap(null_mut(), Relaxed);
    here::xr_rs_here_map(null_mut());

    xr_rs_last_save_set(c"".as_ptr());
    scheduler::xr_rs_scheduler_unregister(me as usize, 0);
    work_lists::xr_rs_not_later(null_mut(), update_beside);
    *configs() = None;
    game::end_world();
    scheduler::xr_rs_scheduler_destroyed(me as usize);
    drop(Box::from_raw(me));
}

/// `last_save_ok`: what became of the last save
pub(crate) fn is_saved() -> bool {
    // SAFETY: the main thread, and only a number is read.
    is_there() && unsafe { (*life()).world.is_saved }
}
/// `reset_last_save_ok`
pub(crate) fn forget_save() {
    if is_there() {
        // SAFETY: as above
        unsafe { (*life()).world.is_saved = false };
    }
}
fn is_there() -> bool {
    !NOW.load(Relaxed).is_null()
}

/// Another saved game, for the next start
pub(crate) unsafe fn choose_saved(name: &[u8]) {
    let start = &mut *crate::persistent::options().cast::<Start>();
    write(&mut start.game_or_spawn, name);
    write(&mut start.new_or_load, b"load");
}

/// The level where the player is loads on another thread, and [`begin`] waits for it. Its cells are there at once.
pub(super) unsafe fn start_level() {
    let actor = (*life()).actor.expect("a game has a player");
    let map = here::map().expect("A-Life has a map of all levels");
    let place = (*life()).object(actor).place();
    let level = map.graph().vertex(place.into()).level_id();
    let name = &map.level_of_id(level.into()).unwrap_or_else(|| panic!("there is no level {level}")).name;
    the_level::set_name(name);
    let number = loading_screen::level(name.to_bytes(), b"1.0", true).map_or(-1, |number| number as i32);
    let (done, loading) = channel();
    *LOADING.lock().unwrap_or_else(PoisonError::into_inner) = Some(loading);
    threads::spawn(c"X-Ray level load", 0, move || {
        // SAFETY: the main thread leaves the level alone until this is over.
        unsafe { the_level::xr_rs_level_load(number as u32) };
        let _ = done.send(());
    });

    (*life()).start_level(level); // with everybody who is there
    ai_space::xr_rs_ai_load(name.as_ptr());
}

/// The text of a config that the section of an object names as its own. False if there is no such file. While there is a world it is read
/// only once.
///
/// # Safety
/// `name` is a C string, and `to` is valid.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_alife_config(name: *const c_char, to: &mut SharedStr) {
    let name = CStr::from_ptr(name).to_bytes();
    let read = || {
        let files = files();
        let path = files.path_in(c"$game_config$", name);
        let file = files.exists(None, &path).then(|| files.open(&path)).flatten()?;
        // It ends where a zero is.
        CString::new(file.split(|&c| c == 0).next().unwrap_or_default()).ok()
    };
    let mut all = configs();
    let one;
    let found = match all.as_mut() {
        Some(all) => all.entry(name.to_vec()).or_insert_with(read),
        None => {
            one = read();
            &one
        }
    };
    match found {
        Some(found) => set_text(to, found.as_ptr()),
        None => log(&[b"! cannot open config file ", name].concat()),
    }
}

// ---- for C++, declared in src/xrGame/alife_simulator.h ----

/// The time of the game's world, or that of the level without A-Life
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_alife_time() -> u64 {
    game::time_or_that_of_the_level()
}
/// Microseconds for a round of the level
#[no_mangle]
pub unsafe extern "C" fn xr_rs_alife_set_process_time(microseconds: i32) {
    let factor = (*life()).settings.monster_factor;
    (*life()).set_process_time(microseconds, factor);
}
/// The player goes to another level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_alife_jump(level: *const c_char) {
    let name = CStr::from_ptr(level).to_bytes();
    let level = here::map().and_then(|map| map.level(name)).map(|level| level.id);
    match level {
        Some(level) => with(|host| world::jump(life(), level, name, host)),
        None => stop(&[b"There is no specified level in the game graph: ", name].concat()),
    }
}
