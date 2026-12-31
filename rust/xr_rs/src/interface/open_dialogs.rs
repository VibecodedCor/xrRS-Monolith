//! Who holds the dialogs that are open (`CDialogHolder`): what is drawn over the game or the main menu and in what order, which dialog
//! gets the keys and the mouse, what still reaches the player below, and what the display looked like before.
//!
//! While dialogs are drawn or updated, new ones wait and closed ones leave a gap, because scripts open and close dialogs from inside.

#![allow(clippy::missing_safety_doc)]

use crate::items::on_screen::Hands;
use super::things;
use super::game_host;
use super::native;
use super::own::{key, mouse};
use super::page::{cursor, Control, Kind};
use super::screen::{xr_rs_cursor_is_shown, xr_rs_cursor_move, xr_rs_cursor_place, xr_rs_cursor_show};
use super::screens::{click, is_for_player};
use super::shared::RefCell;
use super::window_tree::Face;
use super::{game_windows, main_menu};
use crate::game_settings::flags::HUD_CROSSHAIR_RT;
use crate::game_settings::psHUD_Flags;
use crate::key_bindings::action_of;
use crate::math::Vec2;
use core::cell::Cell;

const MIDDLE: Vec2 = Vec2::new(512.0, 384.0);

/// `XrRsDialogInput`: what still reaches the player
#[repr(u32)]
pub enum Input {
    /// Only whether there is somebody
    Press,
    Release,
    Hold,
    MouseMove,
}

/// One who gets keys, and what the display showed when it was opened
#[derive(Clone, Copy)]
struct Receiver {
    dialog: Face,
    crosshair: bool,
    indicators: bool,
}

/// A `Face` is a dialog, or a window that is only drawn.
fn window(w: Face) -> Control {
    Control::of(Kind::Window, w)
}
fn show_crosshair(shown: bool) {
    let all = psHUD_Flags.get();
    psHUD_Flags.set(if shown { all | HUD_CROSSHAIR_RT } else { all & !HUD_CROSSHAIR_RT });
}
fn show_indicators(shown: bool) {
    if let Some(windows) = game_windows::now() {
        windows.show_display(shown);
    }
}

/// `CDialogHolder`. It stays where it is as long as it lives, because its dialogs know the place.
pub struct Dialogs {
    /// Those over the game hide the crosshair and the indicators. The main menu has none, and does not mind a pause.
    is_over_game: bool,
    /// The last one gets the keys.
    receivers: RefCell<Vec<Receiver>>,
    /// Those that are drawn. `None` was closed while they were drawn or updated.
    shown: RefCell<Vec<Option<Face>>>,
    new: RefCell<Vec<Option<Face>>>,
    is_updating: Cell<bool>,
    is_drawing: Cell<bool>,
}

impl Dialogs {
    pub(super) fn new(is_over_game: bool) -> Dialogs {
        Dialogs {
            is_over_game,
            receivers: RefCell::default(),
            shown: RefCell::default(),
            new: RefCell::default(),
            is_updating: Cell::new(false),
            is_drawing: Cell::new(false),
        }
    }
    pub(super) fn ignores_pause(&self) -> bool {
        !self.is_over_game
    }
    pub(super) fn top(&self) -> Face {
        self.receivers.borrow().last().map_or(Face::NONE, |r| r.dialog)
    }
    /// The one on top lets the player stand still.
    pub(crate) unsafe fn stops_player(&self) -> bool {
        let top = self.top();
        !top.is_none() && native::stops_player(top)
    }
    fn is_busy(&self) -> bool {
        self.is_updating.get() || self.is_drawing.get()
    }
    /// The one at this place of those that are drawn. `None`: there are not so many.
    fn at(&self, place: usize) -> Option<Option<Face>> {
        self.shown.borrow().get(place).copied()
    }

    unsafe fn start(&self, dialog: Face, hides_display: bool) {
        if native::dialog_of(dialog).centers_cursor {
            xr_rs_cursor_place(&MIDDLE);
        }
        self.add(dialog);
        self.receive(dialog);
        if self.is_over_game && !self.receivers.borrow().is_empty() {
            let (crosshair, indicators) = (psHUD_Flags.get() & HUD_CROSSHAIR_RT != 0, game_windows::now().is_some_and(|w| w.shows_display()));
            if let Some(top) = self.receivers.borrow_mut().last_mut() {
                (top.crosshair, top.indicators) = (crosshair, indicators);
            }
            if hides_display {
                // By somebody who sets up how they hold things
                if !Hands::now().is_some_and(|hands| hands.seen().tool.on) {
                    show_crosshair(false);
                }
                show_indicators(false);
            }
        }
        native::dialog_of(dialog).holder = self;
        if native::dialog_of(dialog).has_cursor {
            xr_rs_cursor_show(true);
        }
        if things::player().is_some() {
            game_host::release_player(native::stops_player(dialog));
        }
    }

    unsafe fn stop(&self, dialog: Face) {
        if self.top() == dialog {
            let top = *self.receivers.borrow().last().expect("the dialog is the top one");
            if self.is_over_game {
                show_crosshair(top.crosshair);
                show_indicators(top.indicators);
            }
            self.receivers.borrow_mut().pop();
        } else {
            self.receive_no_more(dialog);
        }
        self.remove(dialog);
        native::dialog_of(dialog).holder = core::ptr::null();
        let top = self.top();
        if top.is_none() || !native::dialog_of(top).has_cursor {
            xr_rs_cursor_show(false);
        }
    }

    fn receive(&self, dialog: Face) {
        if self.top() != dialog {
            self.receivers.borrow_mut().push(Receiver { dialog, crosshair: false, indicators: false });
        }
    }

    /// The next one above gets what the display showed.
    pub(super) fn receive_no_more(&self, dialog: Face) {
        let mut all = self.receivers.borrow_mut();
        let Some(place) = all.iter().rposition(|r| r.dialog == dialog) else { return };
        let gone = all.remove(place);
        if let Some(next) = all.get_mut(place) {
            (next.crosshair, next.indicators) = (gone.crosshair, gone.indicators);
        }
    }

    pub unsafe fn add(&self, window: Face) {
        if [&self.new, &self.shown].iter().any(|list| list.borrow().contains(&Some(window))) {
            return;
        }
        let list = if self.is_busy() { &self.new } else { &self.shown };
        list.borrow_mut().push(Some(window));
        self::window(window).show(true);
    }

    pub unsafe fn remove(&self, window: Face) {
        if self.top() == window {
            self.receivers.borrow_mut().pop();
        }
        let holds = |list: &&RefCell<Vec<Option<Face>>>| list.borrow().contains(&Some(window));
        let Some(list) = [&self.shown, &self.new].into_iter().find(holds) else { return };
        self::window(window).show(false);
        self::window(window).enable(false);
        let mut list = list.borrow_mut();
        if let Some(place) = list.iter().position(|w| *w == Some(window)) {
            if self.is_busy() {
                list[place] = None;
            } else {
                list.remove(place);
            }
        }
    }

    /// Somebody else has hidden the display: it stays hidden when the dialogs close.
    pub(crate) fn display_hidden(&self) {
        for r in self.receivers.borrow_mut().iter_mut() {
            (r.crosshair, r.indicators) = (false, false);
        }
    }

    pub(super) unsafe fn draw(&self, except: Face) {
        self.is_drawing.set(true);
        let mut place = 0;
        while let Some(window) = self.at(place) {
            place += 1;
            if let Some(w) = window.filter(|w| w.is_shown() && *w != except) {
                self::window(w).draw();
            }
        }
        self.is_drawing.set(false);
    }

    pub(super) unsafe fn update(&self) {
        self.is_updating.set(true);
        let top = self.top();
        if !top.is_none() && top.is_enabled() {
            window(top).update();
        }
        let mut place = 0;
        while let Some(window) = self.at(place) {
            place += 1;
            if let Some(w) = window.filter(|w| w.is_enabled()) {
                self::window(w).update();
            }
        }
        self.is_updating.set(false);
        let mut shown = self.shown.borrow_mut();
        shown.append(&mut self.new.borrow_mut());
        shown.retain(Option::is_some);
    }

    /// Forgets all.
    pub(super) unsafe fn clean(&self) {
        self.receivers.borrow_mut().clear();
        self.shown.borrow_mut().clear();
        xr_rs_cursor_show(false);
    }

    /// Who gets a key or the mouse now
    unsafe fn listener(&self) -> Option<Face> {
        let top = self.top();
        (!top.is_none() && native::takes_keys(top)).then_some(top)
    }

    /// A key that is also a button of the mouse. Returns whether the dialog wanted it.
    unsafe fn click(&self, dialog: Face, pressed: i32, actions: [i32; 3]) -> bool {
        let button = click(pressed) as usize;
        button != 0 && native::mouse(dialog, cursor(), actions[button - 1])
    }

    pub(super) unsafe fn press(&self, pressed: i32) -> bool {
        let Some(top) = self.listener() else { return false };
        if self.click(top, pressed, [mouse::LEFT_DOWN, mouse::RIGHT_DOWN, mouse::MIDDLE_DOWN]) || native::key(top, pressed, key::PRESSED) {
            return true;
        }
        if !native::stops_player(top) {
            let action = action_of(pressed) as i32;
            if is_for_player(action) {
                game_host::player_input(Input::Press, action, 0);
            }
        }
        true
    }

    pub(super) unsafe fn release(&self, released: i32) -> bool {
        let Some(top) = self.listener() else { return false };
        if self.click(top, released, [mouse::LEFT_UP, mouse::RIGHT_UP, mouse::MIDDLE_UP]) || native::key(top, released, key::RELEASED) {
            return true;
        }
        !self.reaches_player(top, Input::Release, action_of(released) as i32, 0)
    }

    pub(super) unsafe fn hold(&self, held: i32) -> bool {
        let Some(top) = self.listener() else { return false };
        native::held_key(top, held) || !self.reaches_player(top, Input::Hold, action_of(held) as i32, 0)
    }

    pub(super) unsafe fn wheel(&self, by: i32) -> bool {
        let Some(top) = self.listener() else { return false };
        native::mouse(top, cursor(), if by > 0 { mouse::WHEEL_UP } else { mouse::WHEEL_DOWN });
        true
    }

    pub(super) unsafe fn mouse_move(&self, dx: i32, dy: i32) -> bool {
        let Some(top) = self.listener() else { return false };
        if xr_rs_cursor_is_shown() || !native::dialog_of(top).has_cursor {
            xr_rs_cursor_move(dx, dy);
            native::mouse(top, cursor(), mouse::MOVE);
            return true;
        }
        !self.reaches_player(top, Input::MouseMove, dx, dy)
    }

    unsafe fn reaches_player(&self, top: Face, what: Input, a: i32, b: i32) -> bool {
        !native::stops_player(top) && game_host::player_input(what, a, b)
    }
}

/// Who holds dialogs that open now: the main menu, or the game (`CurrentDialogHolder`)
fn current() -> &'static Dialogs {
    match main_menu::now().filter(|menu| menu.is_active()) {
        Some(menu) => menu.dialogs(),
        None => game_windows::now().expect("a dialog opens without a game").dialogs(),
    }
}
/// `ShowDialog`
pub unsafe fn open(dialog: Face, hides_display: bool) {
    if !dialog.is_shown() {
        current().start(dialog, hides_display);
    }
}
/// `HideDialog`
pub unsafe fn close(dialog: Face) {
    let holder = native::dialog_of(dialog).holder;
    if dialog.is_shown() && !holder.is_null() {
        (*holder).stop(dialog);
    }
}

// ---- for C++, declared in src/xrGame/xr_rs_interface.h ----

/// Whether another dialog lies over this one
pub(super) unsafe fn is_covered(dialog: Face) -> bool {
    let holder = native::dialog_of(dialog).holder;
    !holder.is_null() && !(*holder).top().is_none() && (*holder).top() != dialog
}
