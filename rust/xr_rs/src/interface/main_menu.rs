//! The main menu (`CMainMenu`) without its windows, which scripts make: how it takes over from the game and gives back, what of the
//! picture is drawn in what order, the picture for a saved game, and the boxes that say why a level could not be loaded.

#![allow(clippy::missing_safety_doc)]

use super::game_host;
use crate::graphics::showing;
use crate::the_level;
use super::hints::{xr_rs_hints_free, xr_rs_hints_make};
use super::menu_wheel::HAS_MAGNIFIER;
use super::native;
use super::open_dialogs::Dialogs;
use super::message_box::Asking;
use super::page::{Control, Kind, Owned};
use super::screen::{self, table, xr_rs_cursor_is_shown, xr_rs_cursor_show, xr_rs_screen_draw_texts, xr_rs_screen_layer, Told};
use super::shared::RefCell;
use super::window_tree::Face;
use crate::scripts::class_makers::start_dialog;
use crate::engine_device::{self as device, List};
use crate::gear::icon_windows::xr_rs_icons_draw_all;
use crate::input::receivers::{Own, Receiver, Table};
use crate::input::owner;
use crate::text_and_console::console_ffi::execute;
use crate::text_and_console::console_window as console;
use crate::camera_lists::show_no_effect;
use crate::editor;
use crate::engine_cpp;
use crate::key_bindings::action_of;
use core::cell::Cell;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;

type Name = *const c_char;

/// `EGameActions`, which xr_rs_interface.cpp compares
mod action {
    pub const SCREENSHOT: u32 = 44;
    pub const CONSOLE: u32 = 46;
    pub const EDITOR: u32 = 95;
}

/// Why there is no level
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Error {
    WrongPassword,
    NoHost,
    Full,
    Ended,
    None,
}

fn control(w: Face) -> Control {
    Control::of(Kind::Dialog, w)
}

impl Error {
    fn template(self) -> &'static CStr {
        match self {
            Error::WrongPassword => c"message_box_invalid_pass",
            Error::NoHost => c"message_box_invalid_host",
            Error::Full => c"message_box_session_full",
            Error::Ended | Error::None => c"msg_box_kicked_by_server",
        }
    }
}

/// No picture was taken yet
const NEVER: u32 = u32::MAX;

/// What was there before the menu
#[derive(Clone, Copy, Default)]
struct Before {
    console: bool,
    pause: bool,
    pause_text: bool,
    cursor: bool,
}

/// `CMainMenu`
pub struct Menu {
    start: Cell<Face>,
    is_active: Cell<bool>,
    /// The keys go to the menu or back in the next frame.
    changes_input: Cell<bool>,
    before: Cell<Before>,
    /// The device was reset while a level was behind the menu
    needs_restart: Cell<bool>,
    /// The frame in which the menu closed
    closed_at: Cell<u32>,
    was_wide: Cell<bool>,

    /// The picture for a saved game is without the menu, so this waits for a frame.
    picture: RefCell<Option<CString>>,
    picture_at: Cell<u32>,

    /// Those that are drawn over the finished picture
    above: RefCell<Vec<Face>>,

    error: Cell<Error>,
    error_at: Cell<u32>,
    boxes: RefCell<[Option<Owned>; Error::None as usize]>,
    /// The last to go: the windows above ask for it when they are deleted.
    dialogs: Dialogs,
}

static MENU: AtomicPtr<Menu> = AtomicPtr::new(null_mut());
/// None before the engine has made its first windows, and when the game has ended
pub fn now() -> Option<&'static Menu> {
    // SAFETY: it stays until the end of the game.
    unsafe { MENU.load(Ordering::Relaxed).as_ref() }
}
/// A window is drawn over the finished picture, or no more.
pub(super) fn draw_above(window: Face, on: bool) {
    let Some(menu) = now() else { return };
    let mut all = menu.above.borrow_mut();
    all.retain(|w| *w != window);
    if on {
        all.push(window);
    }
}

fn frame() -> u32 {
    // SAFETY: the engine keeps it.
    unsafe { (*device::data()).frame }
}
/// Whether the picture is wide enough for the layouts of wide screens
fn is_wide() -> bool {
    // SAFETY: as above
    let [width, height] = unsafe { (*device::data()).size };
    super::controls::is_wide(width, height)
}

// ---- how the engine reaches it ----

static TOLD: [Told; 3] = [Told::new(table!(update)), Told::new(table!(draw)), Told::new(table!(reset))];
/// Drawn after the console, the cursor and the tutorial
const DRAWN: i32 = 4;

fn told(which: usize) -> *const core::ffi::c_void {
    core::ptr::from_ref(&TOLD[which]).cast()
}
unsafe extern "C-unwind" fn update(_: *mut Told) {
    now().expect("it is on the list").update();
}
unsafe extern "C-unwind" fn draw(_: *mut Told) {
    now().expect("it is on the list").draw();
}
unsafe extern "C-unwind" fn reset(_: *mut Told) {
    let menu = now().expect("it is on the list");
    if menu.is_active.get() && device::has_level() {
        menu.needs_restart.set(true);
    }
}

/// The key that stands for a button of the mouse, `MOUSE_1`
const FIRST_BUTTON: i32 = 0xed + 100;
static INPUT: Table = Table { button_press, button_release, button_hold, wheel, moves, key_press, key_release, key_hold, ..Table::USUAL };
static RECEIVER: Own = Own::new(&INPUT);

fn active() -> Option<&'static Menu> {
    now().filter(|menu| menu.is_active())
}
unsafe extern "C-unwind" fn key_press(_: Receiver, key: i32) {
    if let Some(menu) = active() {
        menu.press(key);
    }
}
unsafe extern "C-unwind" fn key_release(_: Receiver, key: i32) {
    if let Some(menu) = active() {
        menu.dialogs().release(key);
    }
}
unsafe extern "C-unwind" fn key_hold(_: Receiver, key: i32) {
    if let Some(menu) = active() {
        menu.dialogs().hold(key);
    }
}
unsafe extern "C-unwind" fn button_press(me: Receiver, button: i32) {
    key_press(me, FIRST_BUTTON + button);
}
unsafe extern "C-unwind" fn button_release(me: Receiver, button: i32) {
    key_release(me, FIRST_BUTTON + button);
}
unsafe extern "C-unwind" fn button_hold(me: Receiver, button: i32) {
    key_hold(me, FIRST_BUTTON + button);
}
unsafe extern "C-unwind" fn moves(_: Receiver, x: i32, y: i32) {
    if let Some(menu) = active() {
        menu.dialogs().mouse_move(x, y);
    }
}
unsafe extern "C-unwind" fn wheel(_: Receiver, direction: i32) {
    if let Some(menu) = active() {
        menu.dialogs().wheel(direction);
    }
}

impl Menu {
    pub(super) fn dialogs(&self) -> &Dialogs {
        &self.dialogs
    }
    pub(super) fn is_active(&self) -> bool {
        self.is_active.get()
    }
    fn change_before(&self, change: impl FnOnce(&mut Before)) {
        let mut before = self.before.get();
        change(&mut before);
        self.before.set(before);
    }
    fn waits_for_picture(&self) -> bool {
        self.picture.borrow().is_some()
    }
    fn is_seen(&self) -> bool {
        self.is_active.get() && !self.waits_for_picture()
    }
    fn is_magnified(&self) -> bool {
        self.is_seen() && HAS_MAGNIFIER.load(Ordering::Relaxed)
    }

    unsafe fn activate(&self, active: bool) {
        let picture_is_new = frame().wrapping_sub(1) == self.picture_at.get();
        if self.is_active.get() == active || self.waits_for_picture() || picture_is_new {
            return;
        }
        let is_single = game_host::is_single();
        tell_friends(active);
        if active {
            self.open(is_single);
        } else {
            self.close(is_single, device::has_level());
        }
    }

    unsafe fn open(&self, is_single: bool) {
        HAS_MAGNIFIER.store(true, Ordering::Relaxed);
        crate::engine_device::pause_now(true, false, true);
        self.is_active.set(true);
        self.changes_input.set(true);
        let cursor = xr_rs_cursor_is_shown();
        self.change_before(|b| b.cursor = cursor);

        if !self.reload() {
            return;
        }

        let console = console::is_open();
        self.change_before(|b| b.console = console);
        if is_single {
            let pause = device::is_paused();
            self.change_before(|b| b.pause = pause);
        }
        console::hide();
        if is_single {
            let text = device::shows_pause_text();
            self.change_before(|b| b.pause_text = text);
            device::show_pause_text(false);
            if !self.before.get().pause {
                crate::engine_device::pause_now(true, true, false);
            }
        }

        if device::has_level() {
            if is_single {
                the_level::in_frames(false);
            }
            the_level::in_pictures(false);
            show_no_effect();
        } else {
            execute(b"stat_memory");
        }
        device::tell_too(List::Render, told(1), DRAWN);
    }

    /// `goes_on`: the level runs and is drawn again.
    unsafe fn close(&self, is_single: bool, goes_on: bool) {
        self.closed_at.set(frame());
        self.is_active.set(false);
        self.changes_input.set(true);
        device::tell_no_more(List::Render, told(1));

        // The console gets the keys back from the menu only when it is opened again.
        let has_console = console::is_open();
        if has_console {
            console::hide();
        }
        owner::release(RECEIVER.address());
        if has_console {
            console::show();
        }

        let start = self.start.get();
        if !start.is_none() && start.is_shown() {
            control(start).close_dialog();
        }
        self.dialogs().clean();

        if goes_on {
            if is_single {
                the_level::in_frames(true);
            }
            the_level::in_pictures(true);
        }
        let before = self.before.get();
        if before.console {
            console::show();
        }
        if is_single {
            if !before.pause {
                crate::engine_device::pause_now(false, true, false);
            }
            device::show_pause_text(self.before.get().pause_text);
        }
        if self.before.get().cursor {
            xr_rs_cursor_show(true);
        }
        crate::engine_device::pause_now(false, true, true);
        if self.needs_restart.replace(false) {
            execute(b"vid_restart");
        }
    }

    /// A new first dialog. Returns whether there is one.
    unsafe fn reload(&self) -> bool {
        let old = self.start.get();
        if !old.is_none() {
            if old.is_shown() {
                control(old).close_dialog();
            }
            self.dialogs().clean();
        }
        let new = start_dialog();
        if new.is_none() {
            self.is_active.set(false);
            self.changes_input.set(false);
            return false;
        }
        self.delete_start();
        self.start.set(new);
        native::dialog_of(new).works_in_pause = true;
        control(new).open_dialog(true);
        self.was_wide.set(is_wide());
        true
    }

    unsafe fn delete_start(&self) {
        let start = self.start.get();
        if !start.is_none() {
            drop(Owned(control(start)));
            self.start.set(Face::NONE);
        }
    }

    unsafe fn press(&self, key: i32) {
        match action_of(key) {
            action::CONSOLE => console::show(),
            action::SCREENSHOT => showing::keep_picture(None),
            action::EDITOR if !editor::is_shown() => editor::show(true),
            action::EDITOR if !editor::has_input() => editor::take_input(true),
            action::EDITOR => editor::show(false),
            _ => {
                self.dialogs().press(key);
            }
        }
    }

    unsafe fn update(&self) {
        if self.changes_input.replace(false) {
            if self.is_active.get() { owner::capture(RECEIVER.address()) } else { owner::release(RECEIVER.address()) }
        }
        self.dialogs().update();

        // After a frame for a sight, the screen's own picture is that.
        if self.waits_for_picture() && frame() > self.picture_at.get() && !device::was_for_scope() {
            let file = self.picture.take().unwrap_or_default();
            showing::keep_picture(Some(&file));
            if device::has_level() && self.is_active.get() {
                the_level::in_frames(false);
                the_level::in_pictures(false);
            }
            if self.before.get().console {
                console::show();
            }
        }

        if self.is_active.get() {
            self.tell_error();
            if is_wide() != self.was_wide.get() {
                self.reload();
                /// Of `EUIMessages`
                const RELOADED: i32 = 87;
                let start = control(self.start.get());
                start.tell(start, RELOADED, null_mut());
            }
        }
    }

    unsafe fn tell_error(&self) {
        let error = self.error.get();
        if error != Error::None {
            self.message(error).open_dialog(false);
            self.error.set(Error::None);
        }
    }

    unsafe fn message(&self, error: Error) -> Control {
        let made = self.boxes.borrow()[error as usize].as_ref().map(|b| b.0);
        if let Some(window) = made {
            return window;
        }
        let new = Asking::window(error.template(), None);
        let window = new.0;
        self.boxes.borrow_mut()[error as usize] = Some(new);
        window
    }

    /// The menu gives way for a frame, so that the picture shows the level.
    unsafe fn save_picture(&self, file: &CStr) {
        *self.picture.borrow_mut() = Some(file.to_owned());
        if device::has_level() && self.is_active.get() {
            the_level::in_frames(true);
            the_level::in_pictures(true);
        }
        // A frame for a sight is not shown, so the picture before it stays for one more.
        self.picture_at.set(frame().wrapping_add(if device::shows_second_picture() { 2 } else { 1 }));
        let console = console::is_open();
        self.change_before(|b| b.console = console);
        console::hide();
    }

    /// A dialog that gets the keys in place of the first one, or none
    fn over_start(&self) -> Face {
        let top = self.dialogs().top();
        if top == self.start.get() {
            Face::NONE
        } else {
            top
        }
    }

    unsafe fn draw(&self) {
        if self.waits_for_picture() {
            return;
        }
        game_host::prepare_world();
        let is_magnified = self.is_magnified();
        if is_magnified {
            xr_rs_icons_draw_all();
        }
        showing::draw_seen();
        if is_magnified {
            // The others were drawn into the picture, and this one belongs above the magnifier.
            let modal = self.over_start();
            if !modal.is_none() && modal.is_shown() {
                control(modal).draw();
            }
        } else {
            xr_rs_icons_draw_all();
            self.dialogs().draw(Face::NONE);
        }
        xr_rs_screen_draw_texts();
    }

    /// Into the picture that the magnifier looks at
    unsafe fn draw_below(&self) {
        if !self.is_seen() {
            return;
        }
        game_host::draw_effects();
        xr_rs_screen_layer(true);
        if self.is_magnified() {
            self.dialogs().draw(self.over_start());
            xr_rs_screen_draw_texts();
        }
        xr_rs_screen_layer(false);
    }

    /// The magnifier
    unsafe fn draw_above(&self) {
        if !self.is_seen() {
            return;
        }
        xr_rs_screen_layer(true);
        let mut place = 0;
        loop {
            let window = self.above.borrow().get(place).copied();
            let Some(window) = window else { break };
            control(window).draw();
            place += 1;
        }
        xr_rs_screen_layer(false);
    }
}

// ---- for C++, declared in src/xrEngine/xr_rs_main_menu.h ----

/// After `xr_rs_interface_start`
pub(crate) unsafe fn start() {
    let menu = Menu {
        start: Cell::new(Face::NONE),
        is_active: Cell::new(false),
        changes_input: Cell::new(false),
        before: Cell::default(),
        needs_restart: Cell::new(false),
        closed_at: Cell::new(0),
        was_wide: Cell::new(false),
        picture: RefCell::default(),
        picture_at: Cell::new(NEVER),
        above: RefCell::default(),
        error: Cell::new(Error::None),
        error_at: Cell::new(0),
        boxes: RefCell::default(),
        dialogs: Dialogs::new(false),
    };
    MENU.store(Box::into_raw(Box::new(menu)), Ordering::Relaxed);
    if (*device::data()).is_ready != 0 {
        crate::game_window::confine(device::window());
    }
    super::textures::read_all();
    super::layout::need_colors();
    xr_rs_hints_make();
    device::tell_too(List::Reset, told(2), screen::NORMAL);
    device::tell_too(List::Frame, told(0), screen::LOW - 1000);
}
/// Deletes the windows too, which may still ask the menu for something.
pub(crate) unsafe fn end() {
    let Some(menu) = now() else { return };
    menu.activate(false);
    device::tell_no_more(List::Frame, told(0));
    device::tell_no_more(List::Reset, told(2));
    xr_rs_hints_free();
    menu.delete_start();
    let boxes = menu.boxes.take();
    drop(boxes);
    drop(Box::from_raw(MENU.load(Ordering::Relaxed)));
    MENU.store(null_mut(), Ordering::Relaxed);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_main_menu_activate(active: bool) {
    if let Some(menu) = now() {
        menu.activate(active);
    }
}
pub fn is_active() -> bool {
    now().is_some_and(Menu::is_active)
}
#[no_mangle]
pub(crate) extern "C" fn xr_rs_main_menu_is_active() -> bool {
    is_active()
}
/// Active, and not hidden for the picture of a saved game
#[no_mangle]
pub(crate) extern "C" fn xr_rs_main_menu_is_seen() -> bool {
    now().is_some_and(Menu::is_seen)
}
/// `SaveScreenshotPending`: the next picture is for a saved game.
pub(crate) fn takes_picture() -> bool {
    now().is_some_and(Menu::waits_for_picture)
}
/// Whether the menu is drawn into the picture of the world, for the magnifier
pub(crate) fn is_magnified() -> bool {
    now().is_some_and(Menu::is_magnified)
}
/// Friends on Discord see whether somebody plays.
unsafe fn tell_friends(is_menu: bool) {
    (*engine_cpp::the().discord).main_menu = is_menu;
}
/// Deletes the first dialog, unless it could be in use. `is_sure`: it is not.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_main_menu_delete_start(is_sure: bool) {
    let Some(menu) = now() else { return };
    // Scripts begin anew while the menu is open: a script opened it while a game was being loaded, as the one after the "Game over"
    // screen does. Without its first dialog the menu would lie over the game for good, so it closes.
    if is_sure && menu.is_active.get() {
        tell_friends(false);
        menu.close(game_host::is_single(), device::has_level() && device::is_level_ready());
    }
    if is_sure || menu.closed_at.get() < frame().wrapping_add(4) {
        menu.delete_start();
    }
}
/// Into the picture that the magnifier looks at
pub(crate) unsafe fn draw_magnified() {
    if let Some(menu) = now() {
        menu.draw_below();
    }
}
/// The magnifier
pub(crate) unsafe fn draw_magnifier() {
    if let Some(menu) = now() {
        menu.draw_above();
    }
}
/// For a saved game: in the next frame, without the menu
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_main_menu_save_picture(file: Name) {
    if let Some(menu) = now() {
        menu.save_picture(CStr::from_ptr(file));
    }
}
