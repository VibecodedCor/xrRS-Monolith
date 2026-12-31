//! The PDA as a whole: the frame with its caption, clock and battery, and which page is in it. The pages are windows of their own
//! ([`super::task_page`], the ranking, the news, and those of scripts); the row of tabs is a control of its own. `CUIPdaWnd` is
//! the name that C++ and scripts have for it.
//!
//! The layout is `pda.xml`, or another one that a script chooses.

#![allow(clippy::missing_safety_doc)]

use super::hints::{xr_rs_hint_hide, Whose};
use super::own::{self, Base, Held, Own, What};
use super::pda_ffi::time_of_day;
use super::page::{clock, joined, said, Control, Kind, Layout, Owned};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use super::game_host::tell_player;
use super::{game_windows, native, news_page, pda, ranking_page, screen, tab_button, tab_row, task_page};
use crate::game_settings::flags::AF_3D_PDA;
use crate::game_settings::psActorFlags;
use crate::items::pda::{in_hand, move_thumb};
use crate::key_bindings;
use crate::math::{Rect, Vec2, Vec3};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use std::ffi::CString;

type Name = *const c_char;

/// The file of the window, and those of the pages in their order
const LAYOUTS: [&CStr; 4] = [c"pda.xml", c"pda_tasks.xml", c"pda_ranking.xml", c"pda_logs.xml"];
/// What the tab of the tasks is called. It is open at first.
const TASKS: &CStr = c"eptTasks";
/// The names of the pages that are not a script's, in the order of `XrRsPdaPage`
const PAGES: [&CStr; 3] = [TASKS, c"eptRanking", c"eptLogs"];
/// The engine's buffer for the caption
const CAPTION: usize = 256;

/// Of `EUIMessages`
const TAB_CHANGED: i32 = 19;

/// Of `EGameActions`
mod action {
    pub const QUIT: u32 = 45;
    pub const INVENTORY: u32 = 47;
    pub const PDA: u32 = 51;
}

/// The PDA in the player's hand
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Device {
    None,
    InHand,
    /// It is being taken out or put away.
    Busy,
}

/// A tab with this name
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    None,
    OfLayout,
    OfScript,
}

/// `XrRsPdaHand`: what the PDA in the player's hand knows of the window
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Hand {
    /// Of the battery
    pub power: f32,
    /// Where the cursor was, and where it stays in
    cursor: Vec2,
    room: Rect,
    /// The stick under the thumb: where it goes, and where it is
    pub stick_to: Vec3,
    pub stick: Vec3,
    pub press_to: f32,
    pub press: f32,
}

/// The pages that are not a script's: their windows, and what they are known by. Nobody takes away the old ones when there is another
/// layout.
#[derive(Clone, Copy)]
struct Pages {
    windows: [Face; 3],
    tasks: *const task_page::Page,
    ranking: *const ranking_page::Page,
    news: *const news_page::Page,
}
impl Pages {
    const NONE: Pages = Pages { windows: [Face::NONE; 3], tasks: null(), ranking: null(), news: null() };
    // SAFETY of these: a page lives as long as its window, which this owns.
    fn tasks<'a>(self) -> Option<&'a task_page::Page> {
        unsafe { self.tasks.as_ref() }
    }
    fn ranking<'a>(self) -> Option<&'a ranking_page::Page> {
        unsafe { self.ranking.as_ref() }
    }
    fn news<'a>(self) -> Option<&'a news_page::Page> {
        unsafe { self.news.as_ref() }
    }
}

pub struct PdaWindow {
    window: Cell<Control>,
    pages: Cell<Pages>,
    hand: Cell<Hand>,
    layouts: RefCell<[CString; 4]>,
    parts: Cell<Option<Parts>>,
    /// These are in no window.
    over: RefCell<Option<Over>>,
    /// What the caption begins with
    title: RefCell<CString>,
    /// The page that is open. Scripts can have opened one of their own.
    page: Cell<Face>,
    /// Its name
    name: RefCell<CString>,
    /// Which buttons of the mouse are down
    left: Cell<bool>,
    right: Cell<bool>,
    /// The frame of the game in which it was drawn last
    drawn: Cell<Option<u32>>,
}

/// What the layout has
#[derive(Clone, Copy)]
struct Parts {
    frame: Control,
    caption: Control,
    clock: Control,
    battery: Control,
    tabs: Control,
}

/// What is drawn over everything
struct Over {
    hint: Owned,
    noise: Owned,
}

/// What a key does while the PDA is open
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    /// Like in any other window
    Usual,
    Close,
    /// The PDA in the hand gets it.
    ToDevice,
}

/// Nothing is borrowed while a control or the game is called: scripts may open another page meanwhile.
impl PdaWindow {
    /// `Init`
    unsafe fn build(&self) {
        let layouts = self.layouts.borrow().clone();
        let l = Layout::open(&layouts[0]);
        let w = self.window.get();
        self.page.set(Face::NONE);
        self.name.replace(CString::default());

        w.read(&l, c"main");
        let frame = Control::from(&l, c"background_static", Kind::Static, w);
        let caption = Control::from(&l, c"caption_static", Kind::Text, w);
        self.title.replace(said(caption.words()).to_owned());
        let clock = Control::from(&l, c"clock_wnd", Kind::Text, w);
        let hint = Owned::from(&l, c"hint_wnd", Kind::Hint);
        let battery = Control::from(&l, c"battery_bar", Kind::Bar, w);
        battery.show(true);
        self.make_pages(&layouts);
        let tabs = Control::from(&l, c"tab", Kind::Tabs, w);
        tabs.set_target(w);
        self.parts.set(Some(Parts { frame, caption, clock, battery, tabs }));
        self.refill_tabs();
        let noise = Owned::from(&l, c"noice_static", Kind::Static);
        let old = self.over.replace(Some(Over { hint, noise }));
        drop(old);
    }

    unsafe fn make_pages(&self, [_, tasks, ranking, news]: &[CString; 4]) {
        // The game gets at them as soon as each is there.
        let known = |which: usize, window: Face, change: &dyn Fn(&mut Pages)| {
            let mut pages = self.pages.get();
            pages.windows[which] = window;
            change(&mut pages);
            self.pages.set(pages);
        };
        let mut window = Face::NONE;
        let page = task_page::new(tasks, &mut window);
        known(0, window, &|to| to.tasks = page);
        let page = ranking_page::new(ranking, &mut window);
        known(1, window, &|to| to.ranking = page);
        let page = news_page::new(news, &mut window);
        known(2, window, &|to| to.news = page);
    }

    // ---- the tabs ----

    /// The name of the one that is chosen, empty if none is
    unsafe fn chosen(&self, tabs: Control) -> CString {
        said(tab_row::xr_rs_tabs_chosen(tabs.held())).to_owned()
    }
    unsafe fn tab(&self, tabs: Control, name: &CStr) -> (Face, Tab) {
        let tab = tab_row::xr_rs_tabs_find(tabs.held(), name.as_ptr());
        let kind = if tab.is_none() {
            Tab::None
        } else if tab_button::xr_rs_tab_is_added(Control::of(Kind::Tab, tab).held()) {
            Tab::OfScript
        } else {
            Tab::OfLayout
        };
        (tab, kind)
    }

    /// `RebuildExtraTabs`: the tabs of scripts are put in again. The one that was chosen stays so if it is still there.
    unsafe fn refill_tabs(&self) {
        let Some(tabs) = self.parts.get().map(|p| p.tabs) else { return };
        let chosen = self.chosen(tabs);
        tab_row::xr_rs_tabs_remove_added(tabs.held());
        crate::scripts::windows::add_tabs_of_scripts(tabs.face());
        tab_row::xr_rs_tabs_measure(tabs.held());
        if chosen.is_empty() {
            return;
        }
        let name = match self.tab(tabs, &chosen).1 {
            Tab::OfLayout => return tab_row::xr_rs_tabs_scroll_to(tabs.held(), chosen.as_ptr()),
            Tab::OfScript => chosen,
            Tab::None => {
                let first = tab_row::xr_rs_tabs_at(tabs.held(), 0);
                if first.is_none() {
                    return;
                }
                said(tab_button::xr_rs_tab_id(Control::of(Kind::Tab, first).held())).to_owned()
            }
        };
        if !name.is_empty() {
            tab_row::xr_rs_tabs_choose_none(tabs.held());
            tab_row::xr_rs_tabs_choose(tabs.held(), name.as_ptr());
        }
    }

    // ---- the pages ----

    /// Puts a page into the frame, or takes it out. Nothing happens if it is there or gone already.
    unsafe fn put(&self, frame: Control, page: Face, is_in: bool) {
        if frame.has(page) == is_in {
            return;
        }
        let page = Control::of(Kind::Window, page);
        if is_in { frame.attach(page) } else { frame.detach(page) }
    }

    /// The page that is open goes away.
    unsafe fn leave(&self) {
        let page = self.page.get();
        if let (false, Some(parts)) = (page.is_none(), self.parts.get()) {
            self.put(parts.frame, page, false);
            Control::of(Kind::Window, page).show(false);
        }
    }

    /// `SetActiveSubdialog`. A name that nobody has a page for keeps the page that was open.
    pub(super) unsafe fn open(&self, name: &CStr) {
        let Some(parts) = self.parts.get() else { return };
        self.leave();
        if let Some(which) = number(name) {
            self.page.set(self.pages.get().windows[which]);
        }
        let of_script = crate::scripts::windows::pda_page(name);
        if !of_script.is_none() {
            self.page.set(of_script);
        }

        let page = self.page.get();
        if page.is_none() {
            self.name.replace(CString::default());
        } else {
            self.put(parts.frame, page, true);
            Control::of(Kind::Window, page).show(true);
            self.name.replace(name.to_owned());
        }

        // Without a tab there is no caption either.
        let name = self.name.borrow().clone();
        let tab = self.tab(parts.tabs, &name).0;
        let has_tab = !tab.is_none();
        if has_tab {
            let title = self.title.borrow().clone();
            let text = Control::of(Kind::Static, tab).words();
            parts.caption.text(&joined(&[title.to_bytes(), said(text).to_bytes()], CAPTION));
            parts.clock.show(true);
            parts.battery.show(true);
        }
        parts.tabs.show(has_tab);
        parts.caption.show(has_tab);
    }

    /// `Show`, after the window itself was shown or hidden
    unsafe fn shown(&self, is_open: bool) {
        if !is_open {
            tell_player(c"ui_pda_hide");
            let page = self.page.get();
            if !page.is_none() {
                Control::of(Kind::Window, page).show(false);
                // The one of a script may be gone when the PDA is opened again.
                self.page.set(self.pages.get().windows[0]);
            }
            return;
        }
        tell_player(c"ui_pda");
        let name = self.name.borrow().clone();
        if !name.is_empty() {
            return self.open(&name);
        }
        self.open(TASKS);
        if let Some(parts) = self.parts.get() {
            tab_row::xr_rs_tabs_choose(parts.tabs.held(), TASKS.as_ptr());
        }
    }

    /// `Update`, after the window's own
    unsafe fn updated(&self) {
        let page = self.page.get();
        if !page.is_none() {
            Control::of(Kind::Window, page).update();
        }
        if let Some(parts) = self.parts.get() {
            parts.clock.text(time_of_day(native::game_time()).as_text());
            parts.battery.bar(self.hand.get().power);
        }
        if let Some(news) = self.pages.get().news() {
            news_page::xr_rs_news_page_work(news);
        }
    }

    /// `Draw`, after the window's own: hints, and the noise of the screen over all
    unsafe fn draw_over(&self) {
        let which = number(&self.name.borrow());
        let pages = self.pages.get();
        if let (Some(0), Some(tasks)) = (which, pages.tasks()) {
            task_page::xr_rs_task_page_draw_hint(tasks);
        }
        if let (Some(1), Some(ranking)) = (which, pages.ranking()) {
            ranking_page::xr_rs_ranking_page_draw_hint(ranking);
        }
        let over = self.over.borrow().as_ref().map(|o| (o.hint.0, o.noise.0));
        if let Some((hint, noise)) = over {
            hint.draw();
            noise.draw();
        }
    }

    /// The window is drawn once in a frame, on the screen or on the PDA in the hand.
    fn is_due(&self, frame: u32) -> bool {
        self.drawn.replace(Some(frame)) != Some(frame)
    }

    fn device(&self) -> Device {
        in_hand().map_or(Device::None, |pda| if pda.is_pending() { Device::Busy } else { Device::InHand })
    }

    /// Remembers which buttons are down, for the thumb on the PDA in the hand. Returns if the click is lost, since the PDA is not ready.
    unsafe fn press(&self, action: i32) -> bool {
        use super::own::mouse::{LEFT_DOWN, LEFT_UP, RIGHT_DOWN, RIGHT_UP};
        let (button, is_down) = match action {
            LEFT_DOWN | LEFT_UP => (&self.left, action == LEFT_DOWN),
            RIGHT_DOWN | RIGHT_UP => (&self.right, action == RIGHT_DOWN),
            _ => return false,
        };
        match self.device() {
            Device::None => false,
            Device::Busy => true,
            Device::InHand => {
                button.set(is_down);
                false
            }
        }
    }

    fn change(&self, change: impl FnOnce(&mut Hand)) {
        let mut hand = self.hand.get();
        change(&mut hand);
        self.hand.set(hand);
    }
    fn release_stick(&self, at_once: bool) {
        self.change(|h| {
            if at_once {
                (h.stick, h.press) = (Vec3::ZERO, 0.0);
            }
            (h.stick_to, h.press_to) = (Vec3::ZERO, 0.0);
        });
    }
    /// `MouseMovement`: the thumb and the stick follow the cursor, which stays in the PDA. `comes_back`: to where it was before
    pub unsafe fn follow_mouse(&self, comes_back: bool) {
        if comes_back {
            self.place_cursor();
        }
        let (at, Hand { room, cursor: before, .. }) = (screen::cursor(), self.hand.get());
        let now = if room.contains(at) { at } else { Vec2::new(at.x.clamp(room.x1, room.x2), at.y.clamp(room.y1, room.y2)) };
        if now != at {
            screen::xr_rs_cursor_place(&now);
        }
        self.change(|h| h.cursor = now);
        self.move_thumb(now.sub(before));
    }
    unsafe fn move_thumb(&self, by: Vec2) {
        let Some(pda) = in_hand() else { return };
        let thumb = pda::thumb(by, pda.thumb(), self.left.get() || self.right.get());
        self.change(|h| (h.press_to, h.stick_to) = (thumb.press, thumb.stick));
        move_thumb(Some(&thumb.bones));
    }
    unsafe fn place_cursor(&self) {
        let at = self.hand.get().cursor;
        // `similar` with its usual tolerance
        if !(at.x.abs() < 0.001 && at.y.abs() < 0.001) {
            screen::xr_rs_cursor_place(&at);
        }
    }
}

impl Own for PdaWindow {
    fn what(&self) -> What {
        What::Pda
    }
    fn stops_player(&self) -> Option<bool> {
        Some(false)
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        self.shown(shown);
        if shown {
            if let Some(windows) = game_windows::now() {
                windows.close_menu();
            }
        } else {
            xr_rs_hint_hide(Whose::Button);
            xr_rs_hint_hide(Whose::Picture);
        }
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        if on {
            self.place_cursor();
        } else {
            move_thumb(None);
            self.release_stick(false);
            self.left.set(false);
            self.right.set(false);
        }
        base.enable(on);
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        self.updated();
    }
    unsafe fn draw(&self, base: Base) {
        if self.is_due(clock().frame) {
            base.draw();
            self.draw_over();
        }
    }
    /// The page hears all but what the tabs say.
    unsafe fn hear(&self, _: Base, from: Face, what: i32, data: *mut c_void) {
        match what {
            TAB_CHANGED => {
                if let Some(parts) = self.parts.get().filter(|p| p.tabs.face() == from) {
                    let name = self.chosen(parts.tabs);
                    self.open(&name);
                }
            }
            own::button::CLICKED => {}
            _ => {
                let page = self.page.get();
                if !page.is_none() {
                    Control::of(Kind::Window, page).tell_from((!from.is_none()).then(|| Control::of(Kind::Window, from)), what, data);
                }
            }
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if !self.press(action) {
            base.mouse(at, action);
        }
        // The player may move meanwhile, but whatever the mouse does is for this window.
        true
    }
    unsafe fn key(&self, base: Base, key: i32, how: i32) -> bool {
        let is_press = how == own::key::PRESSED;
        if !base.control().is_shown() || !is_press && how != own::key::RELEASED {
            return false;
        }
        let action = key_bindings::action_of(key);
        let is_flat = psActorFlags.get() & AF_3D_PDA == 0;
        let closes = matches!(action, action::QUIT | action::INVENTORY | action::PDA);
        match self::key(is_flat, is_press, closes, || self.device()) {
            Key::Close => {
                base.control().close_dialog();
                action == action::QUIT
            }
            Key::ToDevice => in_hand().is_some_and(|pda| pda.hears(action, is_press)),
            Key::Usual => base.key(key, how),
        }
    }
    unsafe fn reset(&self, base: Base) {
        base.control().reset_children();
        let pages = self.pages.get();
        for (i, page) in pages.windows.into_iter().enumerate() {
            if page.is_none() {
                continue;
            }
            if let (1, Some(ranking)) = (i, pages.ranking()) {
                ranking_page::xr_rs_ranking_page_empty(ranking);
            }
            Control::of(Kind::Window, page).reset_children();
        }
    }
}

impl PdaWindow {
    fn drop_pages(&self) {
        for page in self.pages.replace(Pages::NONE).windows {
            if !page.is_none() {
                drop(Owned(Control::of(Kind::Window, page)));
            }
        }
    }
}
impl Drop for PdaWindow {
    fn drop(&mut self) {
        self.drop_pages();
    }
}

fn number(name: &CStr) -> Option<usize> {
    PAGES.iter().position(|p| *p == name)
}

/// `closes`: the action of the key is one that closes the PDA on the screen. `is_flat`: the PDA is on the screen, not in the hand.
fn key(is_flat: bool, is_press: bool, closes: bool, device: impl FnOnce() -> Device) -> Key {
    match (is_flat && is_press, closes) {
        (true, true) => Key::Close,
        (true, false) => Key::Usual,
        _ if device() == Device::None => Key::Usual,
        _ => Key::ToDevice,
    }
}

// ---- for ui/UIPdaWnd.h ----

unsafe fn it(window: Face) -> Rc<PdaWindow> {
    Control::of(Kind::Dialog, window).own()
}

impl PdaWindow {
    pub(super) unsafe fn list_tasks(&self, open: bool) {
        if open {
            self.open(TASKS);
        }
        if let Some(tasks) = self.pages.get().tasks() {
            task_page::xr_rs_task_page_open_list(tasks, open);
        }
    }
}

pub unsafe fn make() -> Face {
    let hand = Hand {
        power: 0.0,
        cursor: Vec2::new(512.0, 384.0),
        room: Rect::new(117.0, 39.0, 1024.0 - 121.0, 768.0 - 37.0),
        stick_to: Vec3::ZERO,
        stick: Vec3::ZERO,
        press_to: 0.0,
        press: 0.0,
    };
    let own = Rc::new(PdaWindow {
            window: Cell::new(Control::of(Kind::Window, Face::NONE)),
            pages: Cell::new(Pages::NONE),
            hand: Cell::new(hand),
            layouts: RefCell::new(LAYOUTS.map(CStr::to_owned)),
            parts: Cell::new(None),
            over: RefCell::new(None),
            title: RefCell::default(),
            page: Cell::new(Face::NONE),
            name: RefCell::default(),
            left: Cell::new(false),
            right: Cell::new(false),
            drawn: Cell::new(None),
    });
    let w = native::make_with(Kind::Dialog, Held::new(Kind::Dialog, own.clone()), 0.0);
    own.window.set(Control::of(Kind::Window, w));
    own.build();
    w
}

/// `SetPdaXml`: everything is made anew from other layouts, or from the same where none is given. Which tasks are shown stays.
pub(crate) unsafe fn set_layouts(w: Face, layouts: [Option<CString>; 4]) {
    let w = it(w);
    let shows = [0, 1, 2, 3].map(|i| w.pages.get().tasks().is_none_or(|tasks| task_page::xr_rs_task_page_shows(tasks, i)));
    w.leave();
    w.parts.set(None);
    w.drop_pages();
    let old = w.over.take();
    drop(old);
    w.window.get().detach_all();
    for (layout, new) in w.layouts.borrow_mut().iter_mut().zip(layouts) {
        *layout = new.unwrap_or_else(|| core::mem::take(layout));
    }
    w.build();
    if let Some(tasks) = w.pages.get().tasks() {
        for (i, shows) in (0..).zip(shows) {
            task_page::xr_rs_task_page_set_shows(tasks, i, shows);
        }
        task_page::xr_rs_task_page_fill(tasks);
    }
}

/// The page of tasks
pub(crate) unsafe fn tasks_of<'a>(w: Face) -> Option<&'a task_page::Page> {
    it(w).pages.get().tasks()
}

/// This and the next one are good until it changes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_layout(w: Face) -> Name {
    it(w).layouts.borrow()[0].as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_name(w: Face) -> Name {
    it(w).name.borrow().as_ptr()
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pda_window_open(w: Face, name: Name) {
    let name = said(name).to_owned();
    it(w).open(&name);
}
/// `GetActiveDialog`, and `SetActiveDialog`: it only counts as open.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_page(w: Face) -> Face {
    it(w).page.get()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_set_page(w: Face, page: Face) {
    it(w).page.set(page);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_tabs(w: Face) -> Face {
    it(w).parts.get().map_or(Face::NONE, |p| p.tabs.face())
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pda_window_refill_tabs(w: Face) {
    it(w).refill_tabs();
}

/// The page of the tasks
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_tasks(w: Face) -> *const task_page::Page {
    it(w).pages.get().tasks
}
/// `UpdatePda`: there are other tasks or news.
pub unsafe fn changed(w: Face) {
    let w = it(w);
    let pages = w.pages.get();
    if let Some(news) = pages.news() {
        news_page::xr_rs_news_page_changed(news);
    }
    let is_open = &**w.name.borrow() == TASKS;
    if let (true, Some(tasks)) = (is_open, pages.tasks()) {
        task_page::xr_rs_task_page_fill(tasks);
    }
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pda_window_update_ranking(w: Face) {
    Control::of(Kind::Window, it(w).pages.get().windows[1]).update();
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_hand(w: Face) -> *mut Hand {
    it(w).hand.as_ptr()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_pda_window_release_stick(w: Face, at_once: bool) {
    it(w).release_stick(at_once);
}

const _: () = assert!(size_of::<Hand>() == 60);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let never = || unreachable!();
        assert_eq!([key(true, true, true, never), key(true, true, false, never)], [Key::Close, Key::Usual]);
        // Letting go of a key goes to the PDA in the hand even then.
        assert_eq!(key(true, false, true, || Device::InHand), Key::ToDevice);
        assert_eq!([key(false, true, true, || Device::Busy), key(false, true, true, || Device::None)], [Key::ToDevice, Key::Usual]);
    }

    #[test]
    fn pages() {
        assert_eq!([number(TASKS), number(c"eptLogs"), number(c"other"), number(c"")], [Some(0), Some(2), None, None]);
    }
}
