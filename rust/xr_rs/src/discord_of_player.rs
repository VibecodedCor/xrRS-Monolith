//! What friends see in Discord of the game that is played: who the player is, where, and how it goes. Port of `CActor::UpdateDiscord` and
//! `RPC_Update...` of `src/xrGame/Actor.cpp`, and of `CGameTaskManager::RPC_UpdateTaskName`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::app_shell::{put, to_utf8, Info};
use crate::engine_cpp::the;
use crate::game_settings::{flags::*, psActorFlags};
use crate::graphics::settings::psDeviceFlags2;
use crate::interface::pda_ffi::xr_rs_hours_and_minutes;
use crate::quests;
use crate::scripts::bind::offer::Argument;
use crate::scripts::calls::{Function, Given};
use crate::text_and_console::string_table::translated;
use core::ffi::{c_char, CStr};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// The other side only remembers where these are, so they stay until the next ones are told.
struct Lasting {
    time: [u8; 32],
    level: CString,
    faction: CString,
}
static LASTING: LazyLock<Mutex<Lasting>> = LazyLock::new(|| Mutex::new(Lasting { time: [0; 32], level: CString::default(), faction: CString::default() }));

/// What a script says, if there is one
unsafe fn ask<R: Argument>(name: &[u8], given: impl Given) -> Option<R> {
    Function::find_for::<R>(name).map(|f| f.ask(given))
}

fn show(to: &mut [u8; 128], name: &[u8]) {
    let name = CString::new(name).unwrap_or_default();
    put(to, &[to_utf8(translated(&name).to_bytes(), 127).as_bytes()]);
}

/// Who asks which kind of game it is, and what it is called
const MODES: [(&[u8], &[u8]); 4] = [
    (b"_g.IsStoryMode", b"st_cap_check_story"),
    (b"_g.IsWarfare", b"st_cap_check_warfare"),
    (b"_g.IsAzazelMode", b"st_cap_check_azazel_mode"),
    (b"_g.IsSurvivalMode", b"st_cap_check_survival"),
];
const AZAZEL: usize = 2;

/// SAFETY of all here: there is a level with a player, and this is the thread of the game.
pub(crate) unsafe fn info() -> &'static mut Info {
    &mut *the().discord
}

unsafe fn update(health: f32, level: &CStr) {
    info().god_mode = psActorFlags.get() & AF_GODMODE != 0;
    if !info().god_mode {
        info().health = ((health * 100.0).round() as i32).max(0);
    }
    {
        let mut lasting = LASTING.lock().unwrap_or_else(|e| e.into_inner());
        xr_rs_hours_and_minutes(crate::alife::game::time_or_that_of_the_level(), &mut lasting.time);
        info().time = lasting.time.as_ptr().cast();
    }
    // Once after a loading screen
    if info().load_screen || !info().ex_update {
        return;
    }
    if let Some(is) = ask(b"_g.IsHardcoreMode", ()) {
        info().iron_man = is;
    }
    if info().iron_man {
        if let Some(left) = ask(b"ironman_manager.get_lives_left", ()) {
            info().lives_left = left;
        }
    }
    if !level.is_empty() {
        show(&mut info().level_name, level.to_bytes());
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
        info().level_icon = (seconds % 3) as i32 + 1;
        let mut lasting = LASTING.lock().unwrap_or_else(|e| e.into_inner());
        lasting.level = level.to_owned();
        info().level = lasting.level.as_ptr();
    }
    let mode = MODES.iter().position(|(is, _)| ask(is, ()) == Some(true));
    show(&mut info().mode, mode.map_or(&b"st_cap_check_freeplay"[..], |i| MODES[i].1));
    if mode == Some(AZAZEL) {
        if let Some(lives) = ask(b"azazel_mode.get_possessed_lives", ()) {
            info().possessed_lives = lives;
        }
    }
    (0..4).for_each(|what| tell(what));
    info().ex_update = false;
}

pub const TASK: u32 = 0;

/// `XrRsDiscordOf`: 0 the task, 1 the faction, 2 the rank, 3 the reputation
pub unsafe fn tell(what: u32) {
    let text = |name: &[u8]| Function::find(name).and_then(|f| f.text(()));
    match what {
        TASK => {
            if let Some(task) = quests::active() {
                show(&mut info().task, (*task).title.get().as_bytes());
            }
        }
        1 => {
            let Some(name) = text(b"_g.get_actor_true_community") else { return };
            show(&mut info().faction_name, &[b"st_faction_", &name[..]].concat());
            let mut lasting = LASTING.lock().unwrap_or_else(|e| e.into_inner());
            lasting.faction = CString::new(name).unwrap_or_default();
            info().faction = lasting.faction.as_ptr();
        }
        2 => {
            if let Some(rank) = text(b"ranks.get_player_rank_name") {
                show(&mut info().rank, &[b"st_rank_", &rank[..]].concat());
            }
        }
        _ => {
            let Some(value) = ask::<i32>(b"ranks.get_player_reputation", ()) else { return };
            if let Some(name) = Function::find(b"alun_utils.get_reputation_name").and_then(|f| f.text((f64::from(value),))) {
                show(&mut info().reputation, &name);
            }
        }
    }
}

/// In another language now
pub(crate) unsafe fn renew() {
    if is_wanted() {
        [1, 2, 3, TASK].into_iter().for_each(|what| tell(what));
    }
}

fn is_wanted() -> bool {
    psDeviceFlags2.get() & rsDiscord != 0
}

// ---- for C++: `src/xrGame/xr_rs_player.h` ----

/// In each frame of the player
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_player_discord(health: f32, level: *const c_char) {
    if is_wanted() {
        update(health, if level.is_null() { c"" } else { CStr::from_ptr(level) });
    }
}

/// Something of it has changed.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_player_discord_of(what: u32) {
    tell(what);
}
