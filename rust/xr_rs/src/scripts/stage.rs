//! What scripts ask of the game itself (module `game`): its time, tutorials, the language, motions and poses of the player's hands, news and
//! models that are loaded ahead. And some of `hud_adjust` and of what every script sees (`command_line`, `IsGameTypeSingle`).

use super::bind::offer::{free, offer_in, offer_to_all, Answer, New, Nothing, Pointer, Text};
use super::configs::Config;
use super::lua::State;
use super::on_level::NO_PLAYER;
use super::owners::Try;
use super::times::Time;
use super::windows::Plain as Window;
use crate::interface::window_tree::Face;
use crate::interface::{messages, tutorial_run};
use crate::graphics::{hands as models, models_of_hands};
use crate::items::both_hands::{LEFT, RIGHT};
use crate::items::hand_calls::Hand;
use crate::player::Player;
use crate::items::hands_game::has_layers;
use crate::items::motions::{self, Act};
use crate::items::on_screen::Hands;
use crate::items::hands_play;
use crate::math::Matrix;
use crate::alife::{game::time_or_that_of_the_level, simulator::xr_rs_alife};
use crate::archive::read_chunk;
use crate::engine_core::{configs, memory};
use crate::file_system::game::files;
use crate::game_settings::{flags::{AF_DYNAMIC_MUSIC, AF_IMPORTANT_SAVE}, psActorFlags};
use crate::graphics::model_pool::{xr_rs_pool_exists, xr_rs_pool_prefetch};
use crate::interface::{game_windows, overlay::xr_rs_overlay_make_anew};
use crate::items::gun::{doors::LOWER_WEAPON, Arm};
use crate::text_and_console::string_table::{xr_rs_texts_language, xr_rs_translated};
use crate::{persistent, the_level};
use crate::level_input::{g_actor_allow_ladder, g_block_all_except_movement};
use core::ffi::CStr;
use core::ptr::null_mut;
use core::sync::atomic::Ordering::Relaxed;
use std::sync::OnceLock;

fn hands() -> Try<Hands> {
    Hands::now().ok_or("the player has no hands yet")
}
fn cstr<'a>(text: Text) -> &'a CStr {
    // SAFETY: a text of a script, which stays during the call
    if text.0.is_null() { c"" } else { unsafe { CStr::from_ptr(text.0) } }
}

const DONE: Try<Nothing> = Ok(Nothing);

/// Is this on in the options?
fn is_on(flag: u32) -> bool {
    psActorFlags.get() & flag != 0
}

/// The milliseconds of the game
unsafe fn now() -> Try<u64> {
    if !xr_rs_alife().is_null() || the_level::is_there() { Ok(time_or_that_of_the_level()) } else { Err("no game runs now") }
}

/// Opens a page in the player's browser, without a console window of its own.
fn open_page(address: &str) {
    let mut start = std::process::Command::new("cmd.exe");
    start.args(["/C", "start", address]);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut start, CREATE_NO_WINDOW);
    }
    if let Err(why) = start.spawn() {
        crate::engine_cpp::say(format!("! cannot open {address}: {why}"));
    }
}

/// Where one can still buy the original games
const ORIGINALS: &str = "https://www.stalker-game.com/en/available-on";
/// This engine. Scripts cannot choose the address, so that no mod can open any page it likes this way.
const PROJECT: &str = "https://github.com/VibecodedCor/xrRS-Monolith";

/// `GetVisualUserdata`: what a file of a model has to say besides, null for nothing. The script gets it for good.
unsafe fn model_config(model: Text) -> *mut Config {
    /// `OGF_S_USERDATA`
    const USER_DATA: u32 = 17;
    let mut name = cstr(model).to_bytes().to_ascii_lowercase();
    if let Some(dot) = name.iter().rposition(|&c| c == b'.') {
        name.truncate(dot);
    }
    name.extend(b".ogf");
    let files = files();
    let path = if files.exists(None, &name) { Some(name.clone()) } else { files.find(&[c"$level$", c"$game_meshes$"], &name) };
    let Some(path) = path else {
        crate::engine_cpp::say([b"!Can't find model file '", &name[..], b"'."].concat());
        return null_mut();
    };
    let Some(file) = files.open(&path) else { return null_mut() };
    match read_chunk(&mut std::io::Cursor::new(&file[..]), USER_DATA) {
        Ok(Some(lines)) => memory::new(configs::ini_of_text(&lines, &files.path_in(c"$game_config$", b""))),
        _ => null_mut(),
    }
}

/// `game.start_tutorial`, which the engine does too when the player dies
///
/// # Safety
/// The game is offered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_script_start_tutorial(name: Text) {
    tutorial_run::start(crate::interface::page::said(name.0))
}

/// `game.get_resolutions`: `1920x1080,...`, as they were when it was asked first
struct Resolutions;

impl Answer for Resolutions {
    unsafe fn give(self, l: *mut State) -> core::ffi::c_int {
        static ALL: OnceLock<Vec<u8>> = OnceLock::new();
        let list = || {
            #[cfg(windows)]
            let modes = crate::graphics::game::sizes_of_the_monitor();
            #[cfg(not(windows))]
            let modes = [c"1920x1080"].into_iter();
            modes.map(|mode| mode.to_bytes().to_vec()).collect::<Vec<_>>().join(&b',')
        };
        let all = match ALL.get() {
            Some(all) => all,
            None => {
                let now = list();
                if now.is_empty() {
                    return b"".as_slice().give(l);
                }
                ALL.get_or_init(|| now)
            }
        };
        all.as_slice().give(l)
    }
}

/// `hud_adjust.remove_hud_model`: what is held is taken away and in the hand again, with a new model.
unsafe fn renew(section: Text) -> Try<Nothing> {
    let hands = hands()?;
    for place in [RIGHT, LEFT] {
        let Some(held) = hands.seen().items[place].as_ref() else { continue };
        let hand = Hand::new(held.owner);
        if hand.section().as_c_str() == cstr(section) {
            hands.let_go(place);
            hand.drop_on_screen();
            hands.take(hand.on_screen());
            motions::play(hand, Act::Idle);
        }
    }
    DONE
}

/// Where a bone of the hands is in the motion. Up to 20 it is one of the left hand's bones.
unsafe fn bone(bone: u16) -> New<Matrix> {
    const ALL_CHANNELS: u8 = u8::MAX;
    let model: models::Moves = Hands::now().map_or(null_mut(), |hands| hands.seen().models[if bone > 20 { RIGHT } else { LEFT }].cast());
    let mut place = Matrix::IDENTITY;
    if !model.is_null() {
        let bones = models::body(model);
        if bone < models::bone_count(bones) {
            models::alone(bones, bone, ALL_CHANNELS, true, &mut place);
        }
    }
    New(place)
}

fn is_lowered() -> Try<bool> {
    Player::current().map(Player::is_lowered).ok_or(NO_PLAYER)
}

/// If the weapon in the hands can be
unsafe fn lower(on: bool) {
    let Some(player) = Player::current() else { return };
    if Arm::in_hands_of(player.me()).is_some_and(Arm::is_told_to_lower) {
        player.lowers(on);
    }
}

/// # Safety
/// Lua is there.
pub(crate) unsafe fn offer_stage(l: *mut State) {
    offer_to_all(
        l,
        &[
            (c"command_line", free(|| Text(crate::engine_cpp::the().params().as_ptr()))),
            (c"IsGameTypeSingle", free(persistent::is_single)),
            (c"IsDynamicMusic", free(|| is_on(AF_DYNAMIC_MUSIC))),
            (c"IsImportantSave", free(|| is_on(AF_IMPORTANT_SAVE))),
            (c"render_get_dx_level", free(|| f64::from(0x000A_0001))),
        ],
    );
    offer_in(
        l,
        c"hud_adjust",
        &[
            (c"remove_hud_model", free(|section: Text| unsafe { renew(section) })),
            (c"hands_bone_anim_pos", free(|which: u16| unsafe { bone(which) })),
        ],
    );
    offer_in(
        l,
        c"game",
        &[
            (c"time", free(|| unsafe { now().map(|time| f64::from(time as u32)) })),
            (c"get_game_time", free(|| unsafe { now().map(|time| New(Time(time))) })),
            (
                c"open_originals_link",
                free(|| {
                    open_page(ORIGINALS);
                    Nothing
                }),
            ),
            (
                c"open_project_page",
                free(|| {
                    open_page(PROJECT);
                    Nothing
                }),
            ),
            (
                c"start_tutorial",
                free(|name: Text| {
                    unsafe { xr_rs_script_start_tutorial(name) };
                    Nothing
                }),
            ),
            (
                c"stop_tutorial",
                free(|| {
                    unsafe { tutorial_run::stop() };
                    Nothing
                }),
            ),
            (c"has_active_tutorial", free(|| tutorial_run::is_there())),
            (c"active_tutorial_name", free(|| tutorial_run::running().or_else(|| Some(c"invalid".to_owned())))),
            (c"translate_string", free(|text: Text| unsafe { Text(xr_rs_translated(text.0)) })),
            (
                c"reload_language",
                free(|| {
                    unsafe { crate::game_orders::read_texts_again() };
                    Nothing
                }),
            ),
            (c"get_resolutions", free(|| Resolutions)),
            // The right hand is 0, the left 1, both are 2.
            (
                c"set_hand_pose",
                free(|hand: u8, section: Text, motion: Text, rise: f32, fall: f32| unsafe {
                    hands()?.pose(hand.into(), cstr(section), cstr(motion), [rise, fall], true);
                    DONE
                }),
            ),
            (
                c"force_set_hand_pose",
                free(|hand: u8, section: Text, motion: Text| unsafe {
                    hands()?.pose(hand.into(), cstr(section), cstr(motion), [1.0; 2], false);
                    DONE
                }),
            ),
            (
                c"clear_hand_pose",
                free(|hand: u8, rise: f32, fall: f32| unsafe {
                    hands_play::release(hands()?.0, hand.into(), [rise, fall]);
                    DONE
                }),
            ),
            (
                c"set_part_cycle_time",
                free(|part: u8, time: f32, set: f32| unsafe {
                    hands()?.set_time(part.into(), time, set);
                    DONE
                }),
            ),
            (
                c"play_hud_motion",
                free(|hand: u8, section: Text, motion: Text, mix: bool, speed: f32| unsafe {
                    Try::Ok(f64::from(hands()?.play_script(hand, cstr(section), cstr(motion), mix, speed)))
                }),
            ),
            (
                c"stop_hud_motion",
                free(|| unsafe {
                    hands()?.stop_script(true);
                    DONE
                }),
            ),
            (
                c"get_motion_length",
                free(|section: Text, motion: Text, speed: f32| unsafe { Try::Ok(hands()?.length_for_script(cstr(section), cstr(motion), speed) as f32) }),
            ),
            (c"hud_motion_allowed", free(|| Try::Ok(hands()?.blocked() == 0))),
            (c"hud_motion_blocked_reason", free(|| f64::from(hands().map_or(0, Hands::blocked)))),
            (c"motion_exists", free(|model: Text, motion: Text| unsafe { models_of_hands::has_motion(cstr(model), cstr(motion)) })),
            (c"get_blend_move_anims", free(|| has_layers())),
            (
                c"only_allow_movekeys",
                free(|on: bool| {
                    g_block_all_except_movement.store(on, Relaxed);
                    Nothing
                }),
            ),
            (c"only_movekeys_allowed", free(|| g_block_all_except_movement.load(Relaxed))),
            (
                c"set_actor_allow_ladder",
                free(|on: bool| {
                    g_actor_allow_ladder.store(on, Relaxed);
                    Nothing
                }),
            ),
            (
                c"set_nv_lumfactor",
                free(|light: f32| {
                    persistent::set_night_vision_light(light);
                    Nothing
                }),
            ),
            (
                c"reload_ui_xml",
                free(|| {
                    unsafe { crate::game_orders::make_windows_anew() };
                    Nothing
                }),
            ),
            (c"top_input_receiver", free(|| game_windows::now().is_some_and(|windows| windows.has_dialog()))),
            (c"actor_weapon_lowered", free(is_lowered)),
            (
                c"actor_lower_weapon",
                free(|lowered: bool| unsafe {
                    if is_lowered()? != lowered {
                        lower(lowered);
                    }
                    DONE
                }),
            ),
            (c"get_actor_alcohol", free(|| {
                let player = crate::player::Player::current();
                player.map_or(0.0f32, |player| player.condition().player.as_ref().map_or(0.0, |own| own.actor.alcohol))
            })),
            (
                c"prefetch_texture",
                free(|name: Text| {
                    unsafe { crate::graphics::prefetch_texture(name.0.cast()) };
                    Nothing
                }),
            ),
            (
                c"prefetch_model",
                free(|name: Text| {
                    unsafe { xr_rs_pool_prefetch(name.0.cast(), false) };
                    Nothing
                }),
            ),
            (c"model_prefetched", free(|name: Text| unsafe { xr_rs_pool_exists(name.0.cast(), true) })),
            (c"get_visual_userdata", free(|model: Text| Pointer(unsafe { model_config(model) }))),
            (
                c"change_game_news_show_time",
                free(|news: Pointer<Window>, seconds: f32| {
                    if !news.0.is_null() {
                        unsafe { messages::stay(Face::at(news.0.cast()), seconds) };
                    }
                    Nothing
                }),
            ),
            (
                c"update_pda_news_from_uiwindow",
                free(|news: Pointer<Window>| {
                    if !news.0.is_null() {
                        unsafe { messages::to_news(Face::at(news.0.cast())) };
                    }
                    Nothing
                }),
            ),
        ],
    );
}
