//! The game's console commands that do more than setting a value: saving and loading, demos, time, physics, scripts. The other commands and all values are in
//! [`crate::game_settings`], those for keys in [`crate::key_bindings`]. The list of saved games and scripts that is suggested, and the name of the game
//! that was saved or loaded last, are kept here.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::alife::simulator::{self, xr_rs_alife_jump, xr_rs_alife_set_process_time};
use crate::alife::world::user;
use crate::core_math::start::is_given;
use crate::persistent;
use crate::physics::ode::making::dWorldSetQuickStepNumIterations;
use crate::physics::world::xr_rs_ph_world_set_gravity;
use crate::physics::{numbers, the_world};
use crate::player::Player;
use crate::sound::engine::game::SPEED;
use crate::{the_game, the_level};
use core::ptr::null_mut;
use crate::camera_lists::{self, CameraWork, DEMO};
use crate::demo_record::{self, Recorder};
use crate::paths::Play;
use crate::view_effects::CameraEffect;
use crate::engine_commands::path;
use crate::game_settings::{self, flags::*, *};
use crate::configs::{xr_rs_configs_stats, Config};
use crate::engine_core::say::flush;
use crate::engine_core::{memory, texts};
use crate::engine_device;
use crate::file_system::index::ROOT_ONLY;
use crate::file_system::game::files;
use crate::graphics::particle_library::xr_rs_particle_library_names;
use crate::graphics::settings::psDeviceFlags2;
use crate::graphics::texture_upkeep::xr_rs_textures_memory;
use crate::interface::native::face::xr_rs_window_say;
use crate::interface::page::translated;
use crate::interface::{game_windows, main_menu};
use crate::area::{self, target};
use crate::math::{Matrix, Vec3};
use crate::reactions::shown;
use crate::scripts::engine::engine;
use crate::scripts::saved_games::{xr_rs_saved_game_exists, xr_rs_saved_game_fits};
use crate::scripts::threads::ToStart;
use crate::math::scalar::clamp;
use crate::num::{atof, atoi, scan_ints, strtof};
use crate::text_and_console::console;
use crate::text_and_console::numbers::fixed;
use crate::text_and_console::settings::{self, Command, Takes, Tips, execute, say};
use crate::text_and_console::{console_ffi, settings::Setting};
use std::cell::UnsafeCell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering::{AcqRel, Acquire, Release}};
use std::sync::Mutex;

static ARE_THERE: AtomicBool = AtomicBool::new(false);

/// The commands of the game: `CCC_RegisterCommands`
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_game_settings() {
    let is_new = !ARE_THERE.swap(true, AcqRel);
    let is_for_developers = is_given("dbgdev");
    let is_for_tests = is_for_developers || ["dbg", "dbgact", "dbgbullet"].into_iter().any(is_given);
    console_ffi::add(game_settings::COMMANDS.iter().chain(MORE).chain(CROSSHAIRS.iter().copied().flatten()).chain(COMMANDS));
    if is_new {
        let of_host = |command| -> &'static Command { Box::leak(Box::new(command)) };
        console_ffi::add([of_host(Command::new(c"viewport_near", unsafe { &raw mut (*engine_device::data()).numbers.near }.cast(), Takes::Float([0.0], [1.0])))]);
        if is_for_tests {
            console_ffi::add(DEBUG_COMMANDS);
            console_ffi::add([of_host(Command::new(c"log_missing_ini", files().flags().cast_mut().cast(), Takes::Switch(TELLS_MISSING)))]);
        }
    }
    if is_for_developers {
        console_ffi::add(DEVELOPER_COMMANDS);
    }
}

static DEVELOPER_COMMANDS: &[Command] = &[streff.float(c"g_streff", -10.0, 10.0)];

/// With -dbg
static DEBUG_COMMANDS: &[Command] = &[
    psActorFlags.switch(c"g_god", AF_GODMODE),
    psActorFlags.switch(c"g_unlimitedammo", AF_UNLIMITEDAMMO),
    g_end_modif.float(c"g_end_modif", 0.0, 10.0),
    Command::does(c"jump_to_level", |_, args| jump_to_level(args)).not_alone().tips(|_| {
        if !has_simulator() {
            say(NO_SIMULATOR);
            return Tips(vec![], false);
        }
        Tips(levels(), false)
    }),
    Command::does(c"run_script", |_, args| run_script(args))
        .not_alone()
        .tips(|_| Tips(scripts(), false))
        .text(|| b"<script_name> (Specify script name!)".into())
        .not_saved(),
    Command::does(c"run_string", |_, args| run_line(args))
        .not_alone()
        .tips(|two_spaces| if two_spaces { Tips(scripts(), false) } else { Tips(vec![], true) })
        .text(|| b"<script_name.function()> (Specify script and function name!)".into())
        .not_saved(),
    Command::does(c"ph_gravity", |_, args| {
        if let Some(world) = unsafe { the_world::now() } {
            unsafe { xr_rs_ph_world_set_gravity(world, atof(args) as f32) };
        }
    })
    .not_alone()
    .text(|| {
        gravity_text(unsafe { the_world::now().map_or(USUAL_GRAVITY, |world| (*world).gravity) }).into()
    }),
];
/// `default_world_gravity`
const USUAL_GRAVITY: f32 = 2.0 * 9.81;
const NO_SIMULATOR: &str = "! ALife simulator is needed to perform specified command!";

const FREE: [f32; 3] = [f32::MAX; 3];
const FREE_BELOW: [f32; 3] = [-f32::MAX; 3];

static COMMANDS: &[Command] = &[
    // What there is in memory, and the log
    Command::does(c"stat_memory", |_, _| say_memory(false)),
    Command::does(c"stat_memory_async", |_, _| say_memory(true)),
    Command::does(c"stat_shared_string_dump", |_, _| texts::say_all()),
    Command::does(c"flush", |_, _| {
        flush();
        say("* Log file has been saved successfully!");
    }),
    Command::does(c"clear_log", |_, _| {
        console_ffi::clear_log();
        flush();
        say("* Log file has been cleaned successfully!");
    }),
    // Saving and loading
    Command::does(c"save", |_, args| save_game(args)).tips(|_| Tips(saved_games(), false)),
    Command::does(c"load", |_, args| load_game(args)).tips(|_| Tips(saved_games(), false)),
    Command::does(c"load_last_save", |_, args| load_last(args)).saved(|| match last_save() {
        name if name.is_empty() => vec![],
        name => console::save_line(b"load_last_save", &name),
    }),
    Command::does(c"spawn_overlays_dump", |_, args| write_spawn(args)).not_alone(),
    // The simulator
    Command::does(c"al_process_time", |_, args| {
        if simulator_of_one() {
            match whole_number(args) {
                time if time < 1 => say(format!("Invalid process time! ({time})")),
                time => unsafe { xr_rs_alife_set_process_time(time) },
            }
        }
    })
    .not_alone(),
    Command::does(c"al_objects_per_update", |_, args| {
        if simulator_of_one() {
            unsafe { (*crate::alife::game::life()).settings.objects_per_update = whole_number(args) as u32 }
        }
    })
    .not_alone(),
    g_SingleGameDifficulty.choice(c"g_game_difficulty", &difficulty_type_token).about("game difficulty").runs(|c, args| {
        c.set(args);
        difficulty_changed();
    }),
    // Demos
    Command::does(c"demo_play", |_, args| {
        if !engine_device::has_level() {
            return say("! There are no level(s) started");
        }
        settings::hide();
        let (name, again) = demo_to_play(args);
        if let Some(cameras) = camera_lists::of_level() {
            let demo = Play::new(&path(SAVES, &demo_file(name)), again);
            cameras.add_camera(CameraWork::new(DEMO, DEMO_LASTS, CameraEffect::play(demo)));
        }
    }),
    Command::does(c"demo_record", |_, args| {
        settings::hide();
        record(args, false, None);
    })
    .not_alone(),
    Command::does(c"demo_record_blocked_input", |_, args| {
        settings::hide();
        record(args, true, None);
    })
    .not_alone(),
    Command::does(c"demo_record_return_ctrl_inputs", |_, args| {
        settings::hide();
        match demo_with_boundary(args) {
            Some((name, boundary)) => record(name, false, Some(boundary)),
            None => say("not enough parameters. e.g. demo_record_return_ctrl_inputs [filename] [boundary]"),
        }
    })
    .not_alone(),
    Command::does(c"demo_record_stop", |_, _| demo_record::stop_all()),
    demo_camera_position.three(c"demo_set_cam_position", FREE_BELOW, FREE).not_saved().runs(|c, args| camera(false, &demo_camera_position, c, args)),
    demo_camera_direction.three(c"demo_set_cam_direction", FREE_BELOW, FREE).not_saved().runs(|c, args| camera(true, &demo_camera_direction, c, args)),
    // Physics and time
    Command::does(c"ph_frequency", |_, args| unsafe { the_world::set_step(1.0 / clamp(atof(args) as f32, 50.0, 200.0)) })
        .not_alone()
        .text(|| fixed(1.0 / unsafe { numbers::NEXT_STEP }, 5).into()),
    phIterations.int(c"ph_iterations", 15, 50).runs(|c, args| {
        c.set(args);
        dWorldSetQuickStepNumIterations(null_mut(), phIterations.get());
    }),
    Command::does(c"time_factor", |_, args| unsafe { set_time_factor(clamp(atof(args) as f32, EPS, 1000.0), true) })
        .not_alone()
        .about("[0.001 - 1000.0]")
        .text(|| fixed(time_factor(), 6).into())
        .tips(|_| Tips(vec![time_tip(time_factor()).into()], true)),
    Command::does(c"freeze_time", |_, args| match console::read_switch(args) {
        Some(freeze) => unsafe { set_time_factor(if freeze { 0.0 } else { 1.0 }, false) },
        None => say("requires parameter [on,off]"),
    })
    .not_alone()
    .about("[on,off] or [1,0]"),
    // The rest
    Command::does(c"snd_music_next", |c, args| if args.is_empty() { unsafe { if the_level::is_there() { the_level::skip_track() } } } else { c.refuse() }),
    Command::does(c"main_menu", |_, args| {
        // on, off or, without a word, the other of the two. Any other word is on.
        show_menu(if args.is_empty() { !main_menu::is_active() } else { console::read_switch(args) != Some(false) })
    }),
    // The server that knew of new versions is gone.
    Command::does(c"check_for_updates", |_, _| {}),
    psDeviceFlags2.switch(c"discord_status", rsDiscord).runs(|c, args| {
        c.set(args);
        if let Some(on) = console::read_switch(args) {
            if on {
                unsafe { (*crate::engine_cpp::the().discord).ex_update = true };
            } else {
                crate::discord::clear();
            }
        }
    }),
    death_direction.three(c"first_person_death_direction_offset", FREE_BELOW, FREE).runs(|c, args| {
        c.set(args);
        let [h, p, b] = death_direction.get();
        offsetH.set(h);
        offsetP.set(p);
        offsetB.set(b);
    }),
    death_position.three(c"first_person_death_position_offset", FREE_BELOW, FREE).runs(|c, args| {
        c.set(args);
        let [x, y, z] = death_position.get();
        offsetX.set(x);
        offsetY.set(y);
        offsetZ.set(z);
    }),
    dltx_use_cache.int(c"dltx_use_cache", 0, 1).runs(|c, args| {
        c.set(args);
        dltx_use_cache.set((atoi(args) != 0) as i32);
        if dltx_use_cache.get() == 0 {
            Config::forget_all()
        }
    }),
    movement_manager_move_along_path_query_pos_threshold.float(c"movement_manager_move_along_path_query_pos_threshold", 0.0, 2.0).runs(|c, args| {
        c.set(args);
        let threshold = atof(args) as f32;
        movement_manager_move_along_path_query_pos_threshold.set(threshold);
        movement_manager_move_along_path_query_pos_threshold_sqr.set(threshold * threshold);
    }),
    Command::does(c"g_ps_test", |_, args| {
        if !engine_device::has_level() {
            return;
        }
        let Some(player) = crate::things::controlled() else { return };
        let forward = player.direction();
        let camera = unsafe { &(*engine_device::data()).numbers };
        if let Some(seen) = area::pick(camera.position, camera.direction, 1000.0, target::STATIC | target::OBJECT, &[player.address()]) {
            let (name, count) = particles(args);
            let place = particles_place(forward, camera.position, camera.direction, seen.range);
            let name = CString::new(name).unwrap_or_default();
            (0..count).for_each(|_| shown::burst(&name, &place, false, false));
        }
    })
    .tips(|_| Tips(texts(|to| unsafe { xr_rs_particle_library_names(to, take) }), false)),
];

/// `flPrintLTX` of the flags of files
const TELLS_MISSING: u32 = 1 << 10;
/// `eScriptProcessorLevel`
const OF_LEVEL: usize = 0;
/// `EPS`
const EPS: f32 = 0.0000100;
/// A name that is typed is cut to this many bytes.
const NAME_MAX: usize = 259;
/// How long the list of files is good, in milliseconds
const LIST_LIFETIME: u32 = 10_000;
const SAVES: &CStr = c"$game_saves$";

/// Hands over a text that ends with a zero.
fn with<R>(text: &[u8], to: impl FnOnce(*const c_char) -> R) -> R {
    to(CString::new(text).unwrap_or_default().as_ptr())
}
/// All that C++ hands over
fn texts(ask: impl FnOnce(*mut c_void)) -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = vec![];
    ask((&raw mut all).cast());
    all
}
unsafe extern "C" fn take(to: *mut c_void, name: *const c_char) {
    unsafe { (*to.cast::<Vec<Vec<u8>>>()).push(text(name).to_vec()) }
}

fn whole_number(args: &[u8]) -> i32 {
    let mut v = [0];
    scan_ints(args, &mut v);
    v[0]
}

fn gravity_text(gravity: f32) -> String {
    fixed(gravity, 5).trim_end_matches('0').into()
}
fn time_tip(factor: f32) -> String {
    fixed(factor, 3) + "  (current)  [0.001 - 1000.0]"
}
pub(crate) fn time_factor() -> f32 {
    unsafe { (*engine_device::device::device()).clocks.frame.speed() }
}
/// `with_sound`: it gets as slow
fn set_time_factor(factor: f32, with_sound: bool) {
    unsafe { engine_device::set_speed(factor) };
    if with_sound && !is_given("sound_constant_speed") {
        unsafe { SPEED = factor };
    }
}

fn has_simulator() -> bool {
    !crate::alife::game::life().is_null()
}
fn run_script(name: &[u8]) {
    files().look_again(c"$game_scripts$");
    unsafe { engine() }.add_script(OF_LEVEL, ToStart { text: name.into(), is_line: false, reload: true });
}
fn run_line(line: &[u8]) {
    // SAFETY: commands run on the thread of scripts.
    unsafe {
        let engine = engine();
        if engine.has_process(OF_LEVEL) {
            engine.add_script(OF_LEVEL, ToStart { text: line.into(), is_line: true, reload: true });
        } else {
            engine.run_line(line);
        }
    }
}
fn show_menu(on: bool) {
    // SAFETY: commands run on the main thread.
    unsafe {
        if on && engine_device::is_paused() {
            engine_device::pause_now(false, true, true);
        }
        main_menu::xr_rs_main_menu_activate(on);
    }
}

/// The player on the level gets what this difficulty says.
pub(crate) fn difficulty_changed() {
    if the_level::is_there() && the_game::has_begun() {
        unsafe { Player::current().expect("a level is played by somebody").fits_difficulty() }
    }
}

fn simulator_of_one() -> bool {
    let is_there = has_simulator();
    if !is_there {
        say("!Not a single player game!");
    }
    is_there
}

fn levels() -> Vec<Vec<u8>> {
    crate::navigation::here::map().map_or(vec![], |map| map.levels().iter().map(|level| level.name.to_bytes().to_vec()).collect())
}
fn jump_to_level(level: &[u8]) {
    if !has_simulator() {
        say(NO_SIMULATOR);
    } else if levels().iter().any(|name| name == level) {
        with(level, |level| unsafe { xr_rs_alife_jump(level) });
    } else {
        say([b"! There is no level \"", level, b"\" in the game graph!"].concat());
    }
}

// ---- Saving and loading ----

/// Whether a saved game may be called this
fn name_is_good(name: &[u8]) -> bool {
    !name.iter().any(|c| b"/\\:*?\"<>|^()[]%".contains(c))
}

fn save_game(args: &[u8]) {
    // One that is refused must not leave what became of an older one.
    simulator::forget_save();
    if persistent::kind() != persistent::SINGLE {
        return say("for single-mode only");
    }
    if !unsafe { Player::current().is_some_and(|player| player.is_alive()) } {
        return say("cannot make saved game because actor is dead :(");
    }
    let name = if args.is_empty() { quick_save(user()) } else { cut(args).to_vec() };
    if !args.is_empty() && !name_is_good(&name) {
        return say([b"! Save failed: invalid file name - ", &name[..]].concat());
    }
    unsafe { save(&name, !args.is_empty()) };
    // so that it is suggested at once
    names_of_files(SAVES, c".scop", true);
}
/// `M_SAVE_GAME`, and what the player sees of it. `is_named`: not the quick save
unsafe fn save(name: &[u8], is_named: bool) {
    const SAVE: u16 = 16;
    send(SAVE, name, Some(is_named.into()));
    let is_saved = simulator::is_saved();
    show_saved(&[translated(if is_saved { c"st_game_saved" } else { c"st_save_failed" }).to_bytes(), b": ", name].concat());
    // The picture of the old save stays.
    if !is_saved {
        return;
    }
    with(&path(SAVES, &[name, b".dds"].concat()), |file| main_menu::xr_rs_main_menu_save_picture(file));
}
/// Where the player reads that his game was saved
pub(crate) fn show_saved(text: &[u8]) {
    let text = CString::new(text).unwrap_or_default();
    // SAFETY: the main thread, and the caption is only used here.
    unsafe {
        let windows = game_windows::now().expect("a game is saved without its windows");
        xr_rs_window_say((*windows.caption(c"game_saved", true)).window(), text.as_ptr());
    }
}
/// `M_LOAD_GAME`
unsafe fn send_load(name: &[u8]) {
    const LOAD: u16 = 14;
    if main_menu::is_active() {
        main_menu::xr_rs_main_menu_activate(false);
    }
    if engine_device::is_paused() {
        engine_device::pause_now(false, true, true);
    }
    send(LOAD, name, None);
}
unsafe fn send(what: u16, name: &[u8], more: Option<u8>) {
    let packet = [&what.to_le_bytes()[..], name, &[0], more.as_slice()].concat();
    the_level::send_bytes(&packet);
}
fn cut(name: &[u8]) -> &[u8] {
    &name[..name.len().min(NAME_MAX)]
}
fn quick_save(user: &[u8]) -> Vec<u8> {
    [user, b" - quicksave"].concat()
}

/// Why a saved game is not loaded
#[derive(Debug, PartialEq)]
enum Load {
    Good,
    NoSimulator,
    NoName,
    Missing,
    Broken,
    BadName,
}

fn load(simulator: bool, name: &[u8], exists: bool, valid: bool) -> Load {
    match () {
        _ if !simulator => Load::NoSimulator,
        _ if name.is_empty() => Load::NoName,
        _ if !exists => Load::Missing,
        _ if !valid => Load::Broken,
        _ if !name_is_good(name) => Load::BadName,
        _ => Load::Good,
    }
}

/// The command that loads the last saved game, in a game that runs or from the main menu
fn load_line(simulator: bool, name: &[u8]) -> Vec<u8> {
    if simulator { [b"load ", name].concat() } else { [b"start server(", name, b"/single/alife/load)"].concat() }
}

/// Can this saved game be loaded? If not, the log says why.
fn can_load(simulator: bool, name: &[u8], nameless: &str) -> bool {
    let exists = simulator && !name.is_empty() && with(name, |name| unsafe { xr_rs_saved_game_exists(name) });
    let valid = exists && with(name, |name| unsafe { xr_rs_saved_game_fits(name) });
    match load(simulator, name, exists, valid) {
        Load::Good => return true,
        Load::NoSimulator => say("! ALife simulator has not been started yet"),
        Load::NoName => say(nameless),
        Load::Missing => say([b"! Cannot find saved game ", name].concat()),
        Load::Broken => say([b"! Cannot load saved game ", name, b", version mismatch or saved game is corrupted"].concat()),
        Load::BadName => say([b"! Cannot load saved game ", name, b", invalid file name"].concat()),
    }
    false
}

fn load_game(args: &[u8]) {
    let name = cut(args);
    if can_load(has_simulator(), name, "! Specify file name!") {
        unsafe { send_load(name) };
    }
}

/// `load_last_save`: with a name, as in the file of settings, it only becomes the last one.
fn load_last(args: &[u8]) {
    if !args.is_empty() {
        return with(cut(args), |name| unsafe { xr_rs_last_save_set(name) });
    }
    let last = last_save();
    // (the menu can load as well)
    if can_load(true, &last, "! cannot load last saved game since it hasn't been specified") {
        execute(load_line(has_simulator(), &last));
    }
}

fn write_spawn(args: &[u8]) {
    if !has_simulator() {
        return say("! alife is not loaded");
    }
    let file = path(c"$app_data_root$", args);
    #[cfg(windows)]
    crate::engine_core::files::write_whole(&file, false, &crate::alife::templates::to_file());
    say([b"* spawn written to ", &file[..]].concat());
}

fn saved_games() -> Vec<Vec<u8>> {
    names_of_files(SAVES, c".scop", false)
}
fn scripts() -> Vec<Vec<u8>> {
    names_of_files(c"$game_scripts$", c".script", false)
}
/// The names of files without their ending. The list is kept for a while.
fn names_of_files(folder: &CStr, ending: &CStr, again: bool) -> Vec<Vec<u8>> {
    let now = unsafe { (*engine_device::data()).time.global_ms };
    if !FILES.lock().unwrap().is_fresh(folder.to_bytes(), ending.to_bytes(), again, now) {
        // Saved games in folders below were never on this list, and stay off it.
        let only_here = if folder == SAVES { ROOT_ONLY } else { 0 };
        let found = files().list_anew(folder, only_here, &[b"*", ending.to_bytes()].concat());
        let mut list = FILES.lock().unwrap();
        found.iter().for_each(|file| list.add(file));
    }
    FILES.lock().unwrap().names.clone()
}

/// The files that `save`, `load` and `run_script` suggest, without their ending
struct FileList {
    folder: Vec<u8>,
    ending: Vec<u8>,
    names: Vec<Vec<u8>>,
    made: u32,
}

static FILES: Mutex<FileList> = Mutex::new(FileList { folder: vec![], ending: vec![], names: vec![], made: 0 });

impl FileList {
    /// Whether the list still serves. If not, it is empty and waits for them.
    fn is_fresh(&mut self, folder: &[u8], ending: &[u8], forced: bool, now: u32) -> bool {
        let same = self.folder == folder && self.ending == ending;
        if !forced && same && now.checked_sub(self.made).is_some_and(|age| age < LIST_LIFETIME) {
            return true;
        }
        *self = FileList { folder: folder.into(), ending: ending.into(), names: vec![], made: now };
        false
    }
    fn add(&mut self, file: &[u8]) {
        let name = &file[..file.len().saturating_sub(self.ending.len())];
        self.names.push(cut(name).into());
    }
}

/// The name of the game that was saved or loaded last. C++ reads it in place, on the main thread as it is written.
struct LastSave(UnsafeCell<[u8; NAME_MAX + 1]>);
unsafe impl Sync for LastSave {}
static LAST_SAVE: LastSave = LastSave(UnsafeCell::new([0; NAME_MAX + 1]));

fn last_save() -> Vec<u8> {
    unsafe { text(xr_rs_last_save()) }.to_vec()
}

// ---- Memory ----

/// `full_memory_stats`. `is_told`: the log says why the heap could not be looked at.
pub(crate) fn tell_memory(is_told: bool) {
    say("* [x-ray]: Full Memory Stats");
    let heap = memory::in_use_text(is_told);
    let (strings, bytes) = texts::economy();
    let textures = xr_rs_textures_memory();
    memory::say_space();
    say(format!("* [ D3D ]: textures[{} K]", textures.all() / 1024));
    say(format!("* [x-ray]: process heap[{heap}]"));
    say(format!("* [x-ray]: shared strings: memory[{} K], count[{strings}], unique[{strings}]", bytes / 1024));
    let (mut files, mut size, mut sections) = (0, 0, 0);
    unsafe { xr_rs_configs_stats(&mut files, &mut size, &mut sections) };
    say(format!("* [x-ray]: DLTX Cache: Files Cached: {files}, Sections Total {sections}, Usage: {:.2} MB", size as f64 / 1024.0 / 1024.0));
}
/// Whether the whole report can be given already
pub(crate) fn is_ready() -> bool {
    ARE_THERE.load(Acquire)
}
fn say_memory(in_a_thread: bool) {
    static RUNS: AtomicBool = AtomicBool::new(false);
    if if in_a_thread { RUNS.swap(true, AcqRel) } else { RUNS.load(Acquire) } {
        return say("* [x-ray]: stat_memory_async is already running");
    }
    if !in_a_thread {
        return tell_memory(true);
    }
    let tell = || {
        tell_memory(false);
        RUNS.store(false, Release);
    };
    // Without a thread there is no report.
    let _ = std::thread::Builder::new().name("stat_memory_async".into()).spawn(tell);
    say("* [x-ray]: stat_memory_async started");
}

// ---- Demos and particles ----

/// Seconds. A demo ends before.
const DEMO_LASTS: f32 = 60.0 * 60.0 * 1000.0;

fn record(name: &[u8], takes_keys: bool, boundary: Option<f32>) {
    if let Some(cameras) = camera_lists::of_level() {
        let recorder = Recorder::new(&path(SAVES, &demo_file(name)), takes_keys, boundary);
        cameras.add_camera(CameraWork::new(DEMO, DEMO_LASTS, CameraEffect::record(recorder)));
    }
}

fn camera(is_direction: bool, value: &Setting<[f32; 3]>, c: &'static Command, args: &[u8]) {
    value.set(demo_record::place_or_look(is_direction));
    c.set(args);
    demo_record::want(is_direction, value.get());
}

fn is_space(c: &u8) -> bool {
    *c == b' ' || (9..=13).contains(c)
}

/// `demo_play`: the file, and how often it is shown again
fn demo_to_play(args: &[u8]) -> (&[u8], u32) {
    match args.iter().position(|c| *c == b',') {
        Some(comma) => (&args[..comma], atoi(&args[comma + 1..]) as u32),
        None => (args, 0),
    }
}

/// `demo_record_return_ctrl_inputs`: the file, and how far the camera may go, 15 unless a number is typed
fn demo_with_boundary(args: &[u8]) -> Option<(&[u8], f32)> {
    let mut words = args.split(is_space).filter(|w| !w.is_empty());
    let name = words.next()?;
    Some((name, words.next().and_then(stream_number).unwrap_or(15.0)))
}

fn demo_file(name: &[u8]) -> Vec<u8> {
    [name, b".xrdemo"].concat()
}

/// What a C++ stream makes of a word: a number in front that is whole and not too large
fn stream_number(word: &[u8]) -> Option<f32> {
    let digits = |from: usize| word[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut end = word.first().is_some_and(|c| b"+-".contains(c)) as usize;
    end += digits(end);
    if word.get(end) == Some(&b'.') {
        end += 1 + digits(end + 1);
    }
    let is_number = word[..end].iter().any(u8::is_ascii_digit);
    if is_number && word.get(end).is_some_and(|c| b"eE".contains(c)) {
        end += 1;
        end += word.get(end).is_some_and(|c| b"+-".contains(c)) as usize;
        let exponent = digits(end);
        if exponent == 0 {
            return None;
        }
        end += exponent;
    }
    if !is_number {
        return None;
    }
    strtof(&word[..end]).map(|(v, _)| v).filter(|v| v.is_finite())
}

/// `g_ps_test`: the particles and how many of them. The name is cut to 255 bytes, and what is left of it then
/// stands where the number should be.
fn particles(args: &[u8]) -> (&[u8], i32) {
    let args = &args[args.iter().take_while(|c| is_space(c)).count()..];
    let (name, rest) = args.split_at(args.iter().take_while(|c| !is_space(c)).count().min(255));
    let mut count = [1];
    scan_ints(rest, &mut count);
    (name, count[0])
}

/// Where they are put: where the player looks, turned as the player is. Right, up, forward and the place
fn particles_place(forward: Vec3, camera: Vec3, look: Vec3, distance: f32) -> Matrix {
    let (forward, up, right) = forward.orthonormal_basis_normalized();
    let place = Vec3::new(camera.x + look.x * distance, camera.y + look.y * distance, camera.z + look.z * distance);
    Matrix { i: right, iw: 0.0, j: up, jw: 0.0, k: forward, kw: 0.0, c: place, cw: 1.0 }
}

// ---- for C++ ----

unsafe fn text<'a>(p: *const c_char) -> &'a [u8] {
    unsafe { CStr::from_ptr(p) }.to_bytes()
}

/// The game that was saved or loaded last, empty if there is none
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_last_save() -> *const c_char {
    LAST_SAVE.0.get() as *const c_char
}
/// # Safety
/// `name` ends with a zero. On the main thread only; it may be the present one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_last_save_set(name: *const c_char) {
    unsafe {
        let name = text(name).to_vec();
        let mut new = [0; NAME_MAX + 1];
        let name = cut(&name);
        new[..name.len()].copy_from_slice(name);
        *LAST_SAVE.0.get() = new;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_saved_games() {
        assert_eq!(quick_save(b"Marked One"), b"Marked One - quicksave");
        assert!(name_is_good(b"a b-1") && !name_is_good(b"a/b"));
        assert_eq!(cut(&[b'a'; 400]).len(), 259);
        assert_eq!(load(true, b"a%", true, true), Load::BadName);
        assert_eq!(load(true, b"a%", false, false), Load::Missing);
        assert_eq!(load_line(false, b"a"), b"start server(a/single/alife/load)");
    }

    #[test]
    fn numbers() {
        assert_eq!(whole_number(b"abc"), 0);
        assert_eq!(gravity_text(19.62), "19.62");
        assert_eq!(gravity_text(20.0), "20.");
        assert_eq!(time_tip(1.0), "1.000  (current)  [0.001 - 1000.0]");
    }

    #[test]
    fn lists_and_particles() {
        let mut list = FileList { folder: vec![], ending: vec![], names: vec![], made: 0 };
        assert!(!list.is_fresh(b"$game_saves$", b".scop", false, 6));
        list.add(b"a - quicksave.scop");
        assert!(list.is_fresh(b"$game_saves$", b".scop", false, 10_005));
        assert_eq!(list.names, [b"a - quicksave"]);
        assert!(!list.is_fresh(b"$game_saves$", b".scop", false, 5)); // a new game began to count anew
        assert!(!list.is_fresh(b"$game_scripts$", b".script", false, 5));
        assert_eq!(particles(b" fx\\smoke 3"), (&b"fx\\smoke"[..], 3));
        assert_eq!(particles(b"fx"), (&b"fx"[..], 1));
    }

    #[test]
    fn demos() {
        assert_eq!(demo_to_play(b"a b,3x"), (&b"a b"[..], 3));
        assert_eq!(demo_to_play(b"a"), (&b"a"[..], 0));
        assert_eq!(demo_with_boundary(b"  "), None);
        assert_eq!(demo_with_boundary(b" a  20.5m 3"), Some((&b"a"[..], 20.5)));
        for wrong in [&b"a"[..], b"a x", b"a 1e", b"a .", b"a 1e99", b"a inf", b"a -"] {
            assert_eq!(demo_with_boundary(wrong).unwrap().1, 15.0);
        }
    }
}
