//! What stays from the start of the program to its end, whatever level is played: which game it is, the weather, and what shaders
//! are told of the player. `IGame_Persistent` in `src/xrEngine/IGame_Persistent.h` is how C++ sees it. What a frame does is in
//! `game_around.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_cpp::{told, Hears, List};
use crate::engine_device as device;
use crate::environment::{self, Environment};
use crate::ai_space::xr_rs_ai_end;
use crate::entities::cast::{xr_rs_cast_close, xr_rs_cast_open};
use crate::game_around::{self, Around};
use crate::game_sound::voices::xr_rs_talkers_forget_samples;
use crate::rules::relations::xr_rs_people_start;
use crate::scripts::class_makers::xr_rs_object_classes_forget;
use crate::game_start::game_type;
use crate::graphics::model_pool::xr_rs_pool_clear;
use crate::graphics::settings::ps_r2_dof;
use crate::graphics::values::{Actor, Scripts};
use crate::graphics::texture::xr_rs_textures_describe;
use crate::interface::screen::{HIGH, NORMAL};
use crate::interface::{main_menu, overlay, screen};
use crate::math::Vec3;
use crate::reactions::shown::clear_shown;
use crate::rules::ffi::exports;
use crate::stalkers::animations::ffi::xr_rs_stalker_animations_forget_models;
use crate::{core_math::start, game_orders, game_sound, key_bindings, loading_screen, ltx, materials, object_pool, shader_bus_ffi};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::{addr_of_mut, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::Mutex;

/// One word of the options that a game is started with
type Word = [u8; 256];

/// `IGame_Persistent::params`: which game it is, as `level or saved game/single/alife/new or load`
#[repr(C)]
pub(crate) struct Options {
    start: Word,
    kind_name: Word,
    alife: Word,
    new_or_load: Word,
    kind: u32,
}

pub(crate) const NO_GAME: u32 = 0;
pub(crate) const SINGLE: u32 = 1;

fn text(word: &Word) -> &CStr {
    CStr::from_bytes_until_nul(word).unwrap_or_default()
}

impl Options {
    /// `parse_cmd_line`. The kind stays until the game has begun.
    fn read(line: &[u8]) -> [Word; 4] {
        core::array::from_fn(|i| {
            let mut word = [0; 256];
            if i < ltx::get_item_count(line, b'/') {
                let item = ltx::get_item(line, i, b'/', word.len()).unwrap_or_default();
                word[..item.len()].copy_from_slice(&item.to_ascii_lowercase());
            }
            word
        })
    }
}

/// All of it
#[repr(C)]
pub struct Persistent {
    pub(crate) options: Options,
    pub(crate) weather: *mut Environment,
    shaders: *mut Scripts,
    /// `act_dat`
    player: Actor,
    /// How bright the screen of the PDA is, and how disturbed
    pda: [f32; 3],
    night_vision: f32,

    // From here on C++ knows nothing of it.
    pub(crate) around: Around,
}
const _: () = assert!(
    size_of::<Options>() == 1028
        && offset_of!(Persistent, weather) == 1032
        && offset_of!(Persistent, player) == 1048
        && offset_of!(Persistent, night_vision) == 1076
);

/// Null before the game begins and after its end. The main thread makes and frees it, while no other one runs.
#[no_mangle]
pub static g_pGamePersistent: AtomicPtr<Persistent> = AtomicPtr::new(null_mut());

pub(crate) fn it() -> *mut Persistent {
    g_pGamePersistent.load(Relaxed)
}
/// How bright night vision shows the world
pub(crate) fn set_night_vision_light(light: f32) {
    // SAFETY: only the main thread asks, which also makes and frees it.
    if let Some(all) = unsafe { it().as_mut() } {
        all.night_vision = light;
    }
}
/// Null while there is no game. The main thread changes them.
pub(crate) fn options() -> *mut Options {
    let game = it();
    if game.is_null() { null_mut() } else { unsafe { addr_of_mut!((*game).options) } }
}
pub(crate) fn is_there() -> bool {
    !it().is_null()
}
/// It stays where it is. The main thread changes it, and others read it meanwhile.
pub(crate) fn weather() -> Option<&'static mut Environment> {
    // SAFETY: as above
    unsafe { it().as_ref().and_then(|game| game.weather.as_mut()) }
}
/// What pictures need of the game: the weather, what scripts tell, the player, the screen of the PDA, and night vision
#[allow(clippy::type_complexity)]
pub(crate) fn for_pictures() -> Option<(*const Environment, *const *mut Scripts, *const Actor, *const [f32; 3], *const f32)> {
    let game = it();
    // SAFETY: only the addresses
    (!game.is_null()).then(|| unsafe {
        ((*game).weather.cast_const(), &raw const (*game).shaders, &raw const (*game).player, &raw const (*game).pda, &raw const (*game).night_vision)
    })
}
/// `actor_data`: health, stamina and bleeding of the player. The main thread changes it.
pub(crate) fn player_feels(state: [f32; 3]) {
    if let Some(game) = unsafe { it().as_mut() } {
        game.player.state = state;
    }
}
/// `pda_shader_data`: how much of the screen of the PDA is to be seen, the interference and how bright it is. Only for the main thread
pub(crate) fn pda_screen<'a>() -> &'a mut [f32; 3] {
    let game = it();
    assert!(!game.is_null(), "no game runs");
    // SAFETY: it stays as long as the game, and is changed for a moment only.
    unsafe { &mut (*game).pda }
}
/// What scripts tell the shaders. The main thread changes it.
pub(crate) fn for_shaders() -> Option<&'static mut Scripts> {
    // SAFETY: it stays as long as the game.
    unsafe { it().as_ref().and_then(|game| game.shaders.as_mut()) }
}
/// That of the game which runs, 0 for none
pub(crate) fn kind() -> u32 {
    if is_there() { unsafe { (*it()).options.kind } } else { NO_GAME }
}
/// An option that the game was started with
pub(crate) fn has_alife() -> bool {
    is_there() && unsafe { text(&(*it()).options.alife) } == c"alife"
}
/// `IsGameTypeSingle`
pub(crate) fn is_single() -> bool {
    is_there() && unsafe { (*it()).options.kind } == game_type(b"single")
}
pub(crate) fn is_single_wanted() -> bool {
    is_there() && unsafe { text(&(*it()).options.kind_name) } == c"single"
}
pub(crate) fn has_start() -> bool {
    is_there() && unsafe { (*it()).options.start[0] != 0 }
}
pub(crate) fn is_new() -> bool {
    is_there() && unsafe { text(&(*it()).options.new_or_load) } == c"new"
}

// ---- from the start of the program to its end ----

told!(STARTS, app_starts());
told!(ENDS, app_ends());
told!(FRAME, game_around::frame());
told!(IN_FRONT, game_around::front(true));
told!(BEHIND, game_around::front(false));

fn lists() -> [(List, &'static Hears, i32); 5] {
    [
        (List::Start, &STARTS, NORMAL),
        (List::End, &ENDS, NORMAL),
        (List::Frame, &FRAME, HIGH + 1),
        (List::Activate, &IN_FRONT, NORMAL),
        (List::Deactivate, &BEHIND, NORMAL),
    ]
}

/// # Safety
/// For the main thread, once the game has given its [`game_around::Host`] and there is a renderer
pub(crate) unsafe fn begin() {
    for (list, who, priority) in lists() {
        device::tell_too(list, who.object() as *const c_void, priority);
    }
    shader_bus_ffi::game(); // the weather has lanes there
    let weather = environment::xr_rs_environment_new(None);
    // SAFETY: zeros are good for all that C++ sees, and the rest is written before anybody reads it.
    let new = Box::into_raw(Box::<Persistent>::new_zeroed());
    let new = new.cast::<Persistent>();
    addr_of_mut!((*new).shaders).write(Box::into_raw(Box::new(core::mem::zeroed())));
    addr_of_mut!((*new).weather).write(weather);
    addr_of_mut!((*new).around).write(Around::new());
    g_pGamePersistent.store(new, Relaxed);
    game_orders::begin();
    crate::interface::native::connect();
    let [near, middle, far] = ps_r2_dof.get();
    game_around::focus_usual(&Vec3::new(near, middle, far));
}

/// # Safety
/// For the main thread, after [`begin`] and [`app_ends`]
pub(crate) unsafe fn end() {
    game_orders::end();
    (*it()).around.leave();
    for (list, who, _) in lists() {
        device::tell_no_more(list, who.object() as *const c_void);
    }
    let old = Box::from_raw(it());
    environment::xr_rs_environment_free(old.weather);
    g_pGamePersistent.store(null_mut(), Relaxed);
    drop(Box::from_raw(old.shaders));
}

/// `OnAppStart`
unsafe fn app_starts() {
    materials::load();
    crate::conversations::start();
    xr_rs_cast_open();
    xr_rs_people_start();
    environment::xr_rs_environment_load((*it()).weather);
    screen::start();
    main_menu::start();
}

/// `OnAppEnd`
unsafe fn app_ends() {
    main_menu::end();
    screen::end();
    crate::scripts::marks::forget_all();
    environment::xr_rs_environment_unload((*it()).weather);
    end_kind();
    overlay::free();
    xr_rs_ai_end();
    xr_rs_object_classes_forget();
    xr_rs_cast_close();
    crate::alive::traces::forget();
    xr_rs_talkers_forget_samples();
    game_orders::forget_all();
    materials::unload();
}

// ---- one game after another: `game_turns.rs` ----

/// Is this another kind of game than the one before? If `becomes`, the game is what these options say from now on.
pub(crate) unsafe fn is_other_kind(options: &[u8], becomes: bool) -> bool {
    let next = Options::read(options);
    let now = &mut (*it()).options;
    let is_other = text(&now.kind_name) != text(&next[1]);
    if becomes {
        [now.start, now.kind_name, now.alife, now.new_or_load] = next;
    }
    is_other
}
pub(crate) unsafe fn has_kind() -> bool {
    (*it()).options.kind_name[0] != 0
}
/// `UpdateGameType`
pub(crate) unsafe fn update_kind() {
    let options = &mut (*it()).options;
    options.kind = game_type(text(&options.kind_name).to_bytes());
    key_bindings::play_alone(options.kind == SINGLE);
}
/// `OnGameStart`
pub(crate) unsafe fn start_kind() {
    show_loading();
    if !start::is_given("noprefetch") {
        object_pool::prefetch(text(&(*it()).options.kind_name).to_bytes());
    }
    update_kind();
}
/// `OnGameEnd`
pub(crate) unsafe fn end_kind() {
    object_pool::clear();
    xr_rs_pool_clear(true);
    xr_rs_stalker_animations_forget_models();
}
/// `Disconnect`: the level has gone
pub(crate) unsafe fn leave() {
    (*it()).around.leave();
    clear_shown(true);
    overlay::free();
    game_sound::calls::stop_all();
    (*it()).options.kind = NO_GAME;
}

/// The loading screen is one step further: `LoadTitle`
pub(crate) unsafe fn show_loading() {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock();
    let options = &(*it()).options;
    loading_screen::next_stage(options.kind as i32, text(&options.alife).to_bytes());
}

/// `OnAssetsChanged`: files have come or gone
pub(crate) fn files_changed() {
    xr_rs_textures_describe();
    // SAFETY: the main thread
    unsafe { crate::text_and_console::string_table::load() };
}

exports! {
    /// The loading screen is one step further. With a name, scripts say what it shows of that level.
    fn xr_rs_loading_shows(level: *const c_char) {
        show_loading();
        if !level.is_null() {
            game_around::show_tip(level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let read = |line: &[u8]| Options::read(line).map(|word| text(&word).to_str().unwrap().to_owned());
        assert_eq!(read(b"All/Single/ALIFE/new"), ["all", "single", "alife", "new"]);
        assert_eq!(read(b"my save/single/alife/load/more"), ["my save", "single", "alife", "load"]);
        assert_eq!(read(b""), ["", "", "", ""]);
        assert_eq!(read(b"zaton"), ["zaton", "", "", ""]);
    }
}
