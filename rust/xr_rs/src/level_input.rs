//! Who gets a key and the mouse in a level: scripts first, then the level itself, the windows, the commands that keys are
//! bound to, and at last whom the player controls. `src/xrGame/Level.cpp` has the few steps that need C++.
//!
//! Scripts run in many of them, so nothing here is borrowed or locked
//! meanwhile, and an error goes through with the whole stack.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::creatures;
use crate::scripts::listeners::Event;
use crate::engine_device as device;
use crate::input::owner;
use crate::input::receivers::{Own, Receiver, Table};
use crate::interface::game_windows::{self, GameWindows};
use crate::key_bindings::{action_of, console_command, FIRST_BUTTON};
use crate::player::Player;
use crate::rules::{questions, Game};
use crate::{the_game, things};
use crate::scripts::calls::Function;
use crate::editor;
use crate::text_and_console::{console_ffi::execute, console_window};
use crate::windows_api as api;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The actions that have rules here: `EGameActions`, which `Level.cpp` compares
mod action {
    pub const LEFT: i32 = 0;
    pub const RIGHT: i32 = 1;
    pub const UP: i32 = 2;
    pub const DOWN: i32 = 3;
    pub const CROUCH: i32 = 5;
    pub const ACCEL: i32 = 6;
    pub const FORWARD: i32 = 8;
    pub const RIGHT_LOOKOUT: i32 = 13;
    pub const CAMERA_1: i32 = 14;
    pub const FIRE: i32 = 30;
    pub const PAUSE: i32 = 38;
    pub const DROP: i32 = 39;
    pub const SCREENSHOT: i32 = 44;
    pub const QUIT: i32 = 45;
    pub const CONSOLE: i32 = 46;
    pub const QUICK_SAVE: i32 = 65;
    pub const QUICK_LOAD: i32 = 66;
    pub const EDITOR: i32 = 95;
}

/// Keys of the keyboard, all the engine knows
const KEYS: u32 = 256;

/// What happens to a key or the mouse: `XrRsLevelInput` of `Level.h`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    Press,
    Release,
    Hold,
    Wheel,
    Move,
}

questions! {
    /// What the level is asked, see [`Now::answer`]
    pub enum Ask {
        // ---- for every key and the mouse ----
        /// A script can keep it from everybody else
        ScriptTakes,
        /// A script has turned all keys and the mouse off
        IsOff,
        TellScriptsOfPlayer,
        /// Without windows none does
        WindowTakes,
        IsPaused,
        GiveToPlayer,
        /// Back to the middle of the window
        CentreMouse,

        // ---- for a key that is pressed ----
        IsLoading,
        IsReady,
        HasWindows,
        IsEditorShown,
        HasEditorKeys,
        ShowEditor,
        GiveEditorKeys,
        HideEditor,
        /// A script lets the player only move
        OnlyMoves,
        IsPauseBlocked,
        /// Ends or begins the pause
        Pause,
        /// The inventory is open, and numbers choose its tabs
        HasTabs,
        OpenTab,
        /// The PDA is on top and shown, but does not get keys as others do
        SleepingPdaTakes,
        HasWindowOnTop,
        Screenshot,
        ShowConsole,
        EndPause,
        CloseWindow,
        OpenMenu,
        /// A command of the console is bound to the key
        CommandTakes,

        // ---- when the level gets the keys ----
        IsDown,
        ActionOf,
        PressAgain,
    }
}

type Level<'a> = Game<'a, Ask>;

/// Whether a key does anything while a script lets the player only move
fn while_only_moving(a: i32) -> bool {
    use action::*;
    a < CAMERA_1 || matches!(a, FIRE | PAUSE | DROP | SCREENSHOT | QUIT | CONSOLE | QUICK_LOAD | QUICK_SAVE)
}

/// Whether a key that is already down counts as pressed when the level gets the keys
fn goes_on(a: i32) -> bool {
    use action::*;
    matches!(a, LEFT | RIGHT | UP | DOWN | CROUCH | ACCEL | FORWARD..=RIGHT_LOOKOUT | FIRE)
}

/// Which tab of the inventory a key from 1 to 0 opens
fn tab(key: i32) -> Option<u32> {
    const KEY_1: i32 = 2;
    (KEY_1..KEY_1 + 10).contains(&key).then(|| (key - KEY_1) as u32)
}

fn press(level: Level, key: i32, a: i32) {
    if level.is(Ask::IsLoading) {
        return;
    }
    let windows = level.is(Ask::HasWindows);
    if a == action::EDITOR {
        let todo = match level.is(Ask::IsEditorShown) {
            false => Ask::ShowEditor,
            true if level.is(Ask::HasEditorKeys) => Ask::HideEditor,
            true => Ask::GiveEditorKeys,
        };
        return level.act(todo, 0);
    }
    if level.is(Ask::ScriptTakes) || level.is(Ask::OnlyMoves) && !while_only_moving(a) {
        return;
    }
    if !level.is(Ask::IsOff) {
        level.act(Ask::TellScriptsOfPlayer, 0);
    }
    if a == action::PAUSE {
        if !level.is(Ask::IsPauseBlocked) {
            level.act(Ask::Pause, 0);
        }
        return;
    }
    if let Some(tab) = tab(key).filter(|_| windows && level.is(Ask::HasTabs)) {
        return level.act(Ask::OpenTab, tab);
    }
    if windows && !level.is(Ask::IsOff) && level.is(Ask::SleepingPdaTakes) {
        return;
    }
    // What the level does itself
    match a {
        action::SCREENSHOT => return level.act(Ask::Screenshot, 0),
        action::CONSOLE => return level.act(Ask::ShowConsole, 0),
        action::QUIT => {
            if !(windows && level.is(Ask::HasWindowOnTop)) {
                level.act(Ask::OpenMenu, 0)
            } else if level.is(Ask::IsPaused) {
                level.act(Ask::EndPause, 0)
            } else if !level.is(Ask::WindowTakes) {
                level.act(Ask::CloseWindow, 0)
            }
            return;
        }
        _ => {}
    }
    if !windows || level.is(Ask::IsOff) || !level.is(Ask::IsReady) || level.is(Ask::WindowTakes) || level.is(Ask::IsPaused) {
        return;
    }
    if !level.is(Ask::CommandTakes) {
        level.act(Ask::GiveToPlayer, 0);
    }
}

/// Everything but a key that is pressed
fn other(level: Level, what: Input) {
    if what == Input::Release && !level.is(Ask::IsReady) || what == Input::Wheel && level.is(Ask::IsOff) {
        return;
    }
    if level.is(Ask::ScriptTakes) || what != Input::Wheel && level.is(Ask::IsOff) {
        return;
    }
    level.act(Ask::TellScriptsOfPlayer, 0);
    if level.is(Ask::WindowTakes) || level.is(Ask::IsPaused) {
        return;
    }
    level.act(Ask::GiveToPlayer, 0);
    if what == Input::Move {
        level.act(Ask::CentreMouse, 0);
    }
}

fn begins(level: Level) {
    for key in 0..KEYS {
        if level.of(Ask::IsDown, key) && goes_on(level.number_of(Ask::ActionOf, key) as i32) {
            level.act(Ask::PressAgain, key);
        }
    }
}

// ---- what a step does ----

/// To whom the player controls, if there is somebody
unsafe fn give_to_player(what: Input, a: i32, b: i32) {
    let Some(player) = things::controlled().filter(|_| the_game::has_begun()).and_then(Player::of) else { return };
    let is_key = matches!(what, Input::Press | Input::Release | Input::Hold);
    player.gets_input(what, if is_key { action_of(a) as i32 } else { a }, b);
}

/// Scripts turn all keys and the mouse off, or let the player only move.
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static g_bDisableAllInput: AtomicBool = AtomicBool::new(false);
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static g_block_all_except_movement: AtomicBool = AtomicBool::new(false);
/// The player may use ladders.
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static g_actor_allow_ladder: AtomicBool = AtomicBool::new(true);

/// A key, how the wheel turns, or how far the mouse goes
struct Now {
    what: Input,
    a: i32,
    b: i32,
}

impl Now {
    fn is_off(&self) -> bool {
        g_bDisableAllInput.load(Relaxed)
    }

    fn script_takes(&self) -> bool {
        if self.what == Input::Wheel && unsafe { Player::current() }.is_none() {
            return false;
        }
        let name: &[u8] = match self.what {
            Input::Press => b"level_input.on_key_press",
            Input::Release => b"level_input.on_key_release",
            Input::Hold => b"level_input.on_key_hold",
            Input::Wheel => b"_G.COnMouseWheel",
            Input::Move => b"level_input.on_mouse_move",
        };
        let number = f64::from;
        // SAFETY: scripts are open while there is a level.
        unsafe {
            let Some(script) = Function::find_for::<bool>(name) else { return false };
            match self.what {
                Input::Wheel => !script.ask::<bool>((number(self.a),)),
                Input::Move => script.ask((number(self.a), number(self.b), self.is_off())),
                _ => script.ask((number(self.a), number(action_of(self.a) as i32), self.is_off())),
            }
        }
    }

    fn answer(&self, what: Ask, n: u32) -> u32 {
        let windows = game_windows::now();
        // SAFETY: all this is of the main thread, on which keys come.
        unsafe {
            match what {
                Ask::ScriptTakes => self.script_takes().into(),
                Ask::IsOff => self.is_off().into(),
                Ask::TellScriptsOfPlayer => {
                    if let Some(player) = creatures::player() {
                        let a = f64::from(self.a);
                        match self.what {
                            Input::Press => player.tell(Event::KeyPress, (a,)),
                            Input::Release => player.tell(Event::KeyRelease, (a,)),
                            Input::Hold => player.tell(Event::KeyHold, (a,)),
                            Input::Wheel => player.tell(Event::MouseWheel, (a,)),
                            Input::Move => player.tell(Event::MouseMove, (a, f64::from(self.b))),
                        }
                    }
                    0
                }
                Ask::WindowTakes => windows.is_some_and(|w| w.input(self.what, self.a, self.b)).into(),
                Ask::IsPaused => device::is_paused().into(),
                Ask::GiveToPlayer => {
                    give_to_player(self.what, self.a, self.b);
                    0
                }
                Ask::CentreMouse => {
                    let [x, y] = (*device::data()).inside.map(|size| (size / 2) as i32);
                    let mut p = api::Point { x, y };
                    api::ClientToScreen(device::window(), &mut p);
                    api::SetCursorPos(p.x, p.y);
                    0
                }

                Ask::IsLoading => ((*device::data()).hidden_left != 0).into(),
                Ask::IsReady => device::is_level_ready().into(),
                Ask::HasWindows => windows.is_some().into(),
                Ask::IsEditorShown => editor::is_shown().into(),
                Ask::HasEditorKeys => editor::has_input().into(),
                Ask::ShowEditor => {
                    editor::show(true);
                    0
                }
                Ask::GiveEditorKeys => {
                    editor::take_input(true);
                    0
                }
                Ask::HideEditor => {
                    editor::show(false);
                    0
                }
                Ask::OnlyMoves => g_block_all_except_movement.load(Relaxed).into(),
                Ask::IsPauseBlocked => GameWindows::holds_game().into(),
                Ask::Pause => {
                    device::set_paused(!device::is_paused());
                    0
                }
                Ask::HasTabs => windows.is_some_and(|w| w.has_tabs()).into(),
                Ask::OpenTab => {
                    if let Some(windows) = windows {
                        windows.open_tab(n as usize);
                    }
                    0
                }
                Ask::SleepingPdaTakes => windows.is_some_and(|w| w.sleeping_pda_takes(self.a)).into(),
                Ask::HasWindowOnTop => windows.is_some_and(|w| w.has_dialog()).into(),
                Ask::Screenshot => {
                    device::card::screenshot_now();
                    0
                }
                Ask::ShowConsole => {
                    console_window::show();
                    0
                }
                Ask::EndPause => {
                    device::set_paused(false);
                    0
                }
                Ask::CloseWindow => {
                    if let Some(windows) = windows {
                        windows.close_top();
                    }
                    0
                }
                Ask::OpenMenu => {
                    execute("main_menu");
                    0
                }
                Ask::CommandTakes => {
                    let command = console_command(self.a);
                    if let Some(command) = &command {
                        execute(command.to_bytes());
                    }
                    command.is_some().into()
                }

                Ask::IsDown => owner::held(n as i32).into(),
                Ask::ActionOf => action_of(n as i32),
                Ask::PressAgain => {
                    xr_rs_level_input(Input::Press, n as i32, 0);
                    0
                }
            }
        }
    }
}

/// `a` is the key, how the wheel turns, or with `b` how far the mouse goes.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_level_input(what: Input, a: i32, b: i32) {
    let now = Now { what, a, b };
    let answer = |ask, n, _| now.answer(ask, n);
    match what {
        Input::Press => press(Game(&answer), a, action_of(a) as i32),
        _ => other(Game(&answer), what),
    }
}

// ---- the level among those who get the keys ----

unsafe extern "C-unwind" fn on_key<const WHAT: u32>(_: Receiver, key: i32) {
    xr_rs_level_input([Input::Press, Input::Release, Input::Hold, Input::Wheel][WHAT as usize], key, 0);
}
/// Buttons of the mouse are keys too.
unsafe extern "C-unwind" fn on_button<const WHAT: u32>(me: Receiver, button: i32) {
    on_key::<WHAT>(me, FIRST_BUTTON + button);
}
unsafe extern "C-unwind" fn on_move(_: Receiver, x: i32, y: i32) {
    xr_rs_level_input(Input::Move, x, y);
}
/// Some of the keys may be down already.
unsafe extern "C-unwind" fn activate(_: Receiver) {
    let now = Now { what: Input::Press, a: 0, b: 0 };
    begins(Game(&|ask, n, _| now.answer(ask, n)));
}
const PRESS: u32 = Input::Press as u32;
const RELEASE: u32 = Input::Release as u32;
const HOLD: u32 = Input::Hold as u32;
const WHEEL: u32 = Input::Wheel as u32;
static LEVEL: Own = Own::new(&Table {
    activate,
    button_press: on_button::<PRESS>,
    button_release: on_button::<RELEASE>,
    button_hold: on_button::<HOLD>,
    wheel: on_key::<WHEEL>,
    moves: on_move,
    key_press: on_key::<PRESS>,
    key_release: on_key::<RELEASE>,
    key_hold: on_key::<HOLD>,
    ..Table::USUAL
});
/// The level as one who gets the keys
pub(crate) fn receiver() -> Receiver {
    LEVEL.address()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert!(while_only_moving(action::FORWARD) && while_only_moving(action::QUIT));
        assert!(!while_only_moving(19)); // the torch
        assert!(goes_on(11) && !goes_on(4)); // to the right, but no jump
        assert_eq!((tab(2), tab(11), tab(12)), (Some(0), Some(9), None));
    }
}
