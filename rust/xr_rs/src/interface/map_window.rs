//! The map in the PDA (`CUIMapWnd`, which is gone): the global map with those of the levels in it, the buttons beside it, the hint
//! that follows the cursor, and the menu of a right click, which scripts fill. How the map is zoomed and glides is in
//! [`super::map_state`].

#![allow(clippy::missing_safety_doc)]

use super::game_host::tell_player;
use super::pop_up::{xr_rs_pop_up_add_header, xr_rs_pop_up_clear, xr_rs_pop_up_clicked, xr_rs_pop_up_count, xr_rs_pop_up_line, xr_rs_pop_up_menu_of, xr_rs_pop_up_remove};
use super::{map_game, native};
use crate::text_and_console::settings::say;
use super::map::{fit, hint_title, real_under_cursor};
use super::map_doors;
use super::map_hint::Hint;
use super::map_marks::Mark;
use super::map_spot::spot_of;
use super::map_state::{Flight, Sight};
use super::map_view::View;
use super::own::{self, button, mouse, Base, Own};
use super::page::{joined, said, Control, Kind, Layout, Owned};
use super::screens::map_move;
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::task_page;
use super::window_tree::Face;
use super::xml::Node;
use crate::quests::{self, Task};
use crate::math::scalar::similar;
use crate::math::{Rect, Vec2, EPS_L};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;

pub type Name = *const c_char;

/// No object of the game
const NOBODY: u16 = u16::MAX;

/// Of `EUIMessages`
mod message {
    pub const BAR_VERTICAL: i32 = 31;
    pub const BAR_HORIZONTAL: i32 = 32;
    pub const MENU_CLICKED: i32 = 38;
}

/// Of DirectInput
mod key {
    pub const NUMPAD_MINUS: i32 = 0x4A;
    pub const NUMPAD_PLUS: i32 = 0x4E;
    pub const UP: i32 = 0xC8;
    pub const LEFT: i32 = 0xCB;
    pub const RIGHT: i32 = 0xCD;
    pub const DOWN: i32 = 0xD0;
}

/// What the player does now
#[derive(Clone, Default)]
pub struct Moment {
    /// Where the player is on the level, in metres
    pub player: Vec2,
    pub cursor: Vec2,
    /// How far the cursor has moved
    pub moved: Vec2,
    /// Seconds
    pub time: f32,
    pub frame: f32,
    /// Milliseconds
    pub now: u32,
    pub is_held: bool,
    /// Settings of the player
    pub zooms_in_to_cursor: bool,
    pub zooms_out_to_cursor: bool,
    pub wheel_is_inverted: bool,
}

/// Where the player clicked, for scripts
pub struct Click {
    pub level: Name,
    pub hint: Name,
    /// On the global map
    pub on_global: Vec2,
    /// In the world, in metres
    pub place: Vec2,
    pub object: u16,
}

/// Whom a line of the menu is about
#[derive(Clone)]
struct Owner {
    object: u16,
    level: Rc<CStr>,
    hint: Option<Rc<CStr>>,
}

impl Owner {
    fn hint(&self) -> Name {
        self.hint.as_ref().map_or(null(), |h| h.as_ptr())
    }
}

/// The buttons beside the map, `btn_nav_0` to `btn_nav_8`
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nav {
    Legend = 0,
    Up = 1,
    ZoomIn = 2,
    Left = 3,
    Player = 4,
    Right = 5,
    ZoomOut = 6,
    Down = 7,
    All = 8,
}
const NAVS: usize = 9;

/// `XrRsMapWindow`. Nothing is borrowed while a control or the game is called.
pub struct MapWindow {
    page: Weak<task_page::Page>,
    flight: RefCell<Flight>,
    /// The window opens for the first time, and goes to the player.
    is_new: Cell<bool>,
    /// When the buttons were looked at last
    nav_time: Cell<u32>,
    /// The control that the hint belongs to, and if that is a mark. Others may be deleted meanwhile.
    hinted: Cell<Option<(Face, bool)>>,
    /// The map of the level that was under the cursor last
    hovered: Cell<Face>,
    owners: RefCell<Vec<(Face, Owner)>>,
    parts: OnceCell<Parts>,
}

struct Parts {
    window: Control,
    /// Through which the maps are seen
    frame: Control,
    global: Control,
    map: Rc<View>,
    levels: Vec<(CString, Owned, Rc<View>)>,
    hint: Hint,
    /// Vertical and horizontal
    bars: Option<[Control; 2]>,
    navs: (Control, [Control; NAVS]),
    menu: Control,
    /// Never shown. Scripts fill it again when a line is clicked, so that they know whom it was about.
    spare_menu: Control,
}

/// The map in the PDA, null if there is none now
static CURRENT: AtomicPtr<MapWindow> = AtomicPtr::new(core::ptr::null_mut());

impl Drop for MapWindow {
    fn drop(&mut self) {
        let _ = CURRENT.compare_exchange(core::ptr::from_mut(self), core::ptr::null_mut(), Ordering::AcqRel, Ordering::Relaxed);
    }
}

impl MapWindow {
    /// The part `start` of a layout file, which also has the buttons
    pub(super) unsafe fn build(page: &Rc<task_page::Page>, layout: &Layout, start: &CStr) -> (Owned, Rc<MapWindow>) {
        let moment = map_game::moment();
        let this = Rc::new(MapWindow {
            page: Rc::downgrade(page),
            flight: RefCell::new(Flight::default()),
            is_new: Cell::new(true),
            nav_time: Cell::new(moment.now),
            hinted: Cell::new(None),
            hovered: Cell::new(Face::NONE),
            owners: Default::default(),
            parts: OnceCell::new(),
        });
        CURRENT.store(Rc::as_ptr(&this).cast_mut(), Ordering::Release);
        let path = |name: &[u8]| joined(&[start.to_bytes(), b":", name], 512);
        let owned = own::window(Kind::Window, this.clone());
        let window = owned.0;
        window.read(layout, &path(b"main_wnd"));
        this.flight.borrow_mut().step = layout.element(start).float(c"map_move_step", 10.0);

        let frame = Control::from(layout, &path(b"level_frame"), Kind::Window, window);
        let outer_path = path(b"main_map_frame");
        let outer = Control::from(layout, &outer_path, Kind::Frame, window);
        let bars = if layout.element(start).int(c"scroll_enable", 0) == 1 {
            let look = layout.element(&outer_path);
            let (place, size) = (Rect::from_corners(outer.pos(), outer.pos().add(outer.size())), frame.size());
            let bar = |at, lies, length: f32| {
                let bar = Control::of(Kind::Window, map_game::bar(&at, lies, ((length * 0.1) as i32).max(1), length as i32));
                window.attach(bar);
                bar.set_target(window);
                bar
            };
            let lying = bar(Vec2::new(place.x1 + look.float(c"dx", 0.0), place.y2 - look.float(c"sy", 5.0)), true, size.x);
            let standing = bar(Vec2::new(place.x2 - look.float(c"sx", 5.0), place.y1 + look.float(c"dy", 0.0)), false, size.y);
            Some([standing, lying])
        } else {
            None
        };
        let hint = Hint::build(layout, &path(b"map_hint_item"));

        // Maps are as large as the window at first.
        let room = Rect::from_corners(frame.pos(), frame.pos().add(frame.size()));
        let put = |window: Control, view: &View| {
            let size = fit(&view.state().bound, &room);
            window.face().set_pos(Vec2::default());
            window.face().set_size(size);
        };
        let (window_of_map, map) = View::global();
        let global = window_of_map.to_parent();
        frame.attach(global);
        put(global, &map);
        let zoom = map.map().zoom().x;
        map.change(|s| s.least_zoom = zoom);
        this.flight.borrow_mut().zoom = zoom;

        let nav_window = Control::from(layout, c"btn_nav_parent", Kind::Static, window);
        let navs = core::array::from_fn(|i| {
            let name = joined(&[b"btn_nav_parent:btn_nav_", &[b'0' + i as u8]], 64);
            let nav = Control::from(layout, &name, Kind::Button, nav_window);
            nav.set_target(window);
            nav
        });

        let mut levels = Vec::new();
        for name in map_game::levels() {
            let (window, view) = View::level(&this, &map, &name);
            put(window.0, &view);
            levels.push((name, window, view));
        }
        global.set_target(window);

        let menu = |name: &CStr| {
            let menu = Control::of(Kind::Window, map_game::menu(name.as_ptr()));
            window.attach(menu);
            menu
        };
        let (menu, spare_menu) = (menu(c"property_box"), menu(c"property_box_scratch"));
        let _ = this.parts.set(Parts { window, frame, global, map, levels, hint, bars, navs: (nav_window, navs), menu, spare_menu });
        (owned, this)
    }

    unsafe fn moment(&self) -> Moment {
        map_game::moment()
    }

    // ---- maps ----

    unsafe fn sight(&self, parts: &Parts) -> Sight {
        Sight { map: parts.map.map(), corner: parts.global.face().on_screen().lt(), view: parts.frame.face().on_screen() }
    }

    unsafe fn level<'a>(&self, parts: &'a Parts, name: &CStr) -> Option<&'a Rc<View>> {
        let level = parts.levels.iter().find(|l| l.0.as_c_str() == name).map(|l| &l.2);
        if level.is_none() {
            say([b"~ Level Map '", name.to_bytes(), b"' not registered"].concat());
        }
        level
    }

    /// `SetTargetMap`: it glides to a place in the world of a level, else to its middle.
    pub(super) unsafe fn go_to(&self, level: &CStr, at: Option<Vec2>, closer: bool) {
        let Some(parts) = self.parts.get() else { return };
        if let Some(map) = self.level(parts, level) {
            self.go_to_map(parts, map, at, closer);
        }
    }
    unsafe fn go_to_map(&self, parts: &Parts, level: &View, at: Option<Vec2>, closer: bool) {
        let at = at.unwrap_or_else(|| level.state().bound.center());
        let to = level.place(at, true).add(level.control().pos()).div_v(parts.map.map().zoom());
        let global = parts.map.state();
        let mut flight = self.flight.borrow_mut();
        if closer {
            flight.set_zoom(global.most_zoom, &global);
        }
        flight.go_to(to);
    }
    unsafe fn go_to_player(&self, parts: &Parts) {
        let player = self.moment().player;
        self.flight.borrow_mut().player = player;
        match self.level(parts, map_doors::level()) {
            Some(level) => self.go_to_map(parts, level, Some(player), true),
            None => self.show_all(parts),
        }
    }
    unsafe fn show_all(&self, parts: &Parts) {
        let sight = self.sight(parts);
        let global = parts.map.state();
        let mut flight = self.flight.borrow_mut();
        flight.set_zoom(global.least_zoom, &global);
        flight.go_to(sight.middle());
    }

    /// The map was dragged, and stays there.
    unsafe fn drag(&self, parts: &Parts, by: Vec2) {
        parts.global.place(parts.global.pos().add(by));
        parts.global.place(parts.map.map().keep_in_view());
        self.set_bars(parts);
        self.hide_hint();
        let sight = self.sight(parts);
        self.flight.borrow_mut().stay(&sight);
    }

    /// `with_wheel`: it may go to the cursor.
    unsafe fn change_zoom(&self, parts: &Parts, zoom_in: bool, with_wheel: bool) {
        let m = self.moment();
        let to_cursor = with_wheel && if zoom_in { m.zooms_in_to_cursor } else { m.zooms_out_to_cursor };
        let sight = self.sight(parts);
        let changed = self.flight.borrow_mut().zoom_step(&parts.map.state(), &sight, zoom_in, to_cursor.then_some(m.cursor));
        if changed {
            self.hide_hint();
        }
    }

    unsafe fn set_bars(&self, parts: &Parts) {
        if let Some([standing, lying]) = parts.bars.map(|bars| bars.map(Control::face)) {
            let (at, size) = (parts.global.pos(), parts.global.size());
            map_game::set_bar(standing, map_game::least_of_bar(standing), size.y.floor() as i32, (-at.y).floor() as i32);
            map_game::set_bar(lying, map_game::least_of_bar(standing), size.x.floor() as i32, (-at.x).floor() as i32);
        }
    }

    // ---- the hint ----

    /// Gives the hint to a control. It goes away if there is no room.
    unsafe fn give_hint(&self, parts: &Parts, to: Face, is_spot: bool) {
        self.hinted.set(Some((to, is_spot)));
        if !parts.hint.fit(&parts.frame.face().on_screen(), self.moment().cursor) {
            self.hide_hint();
        }
    }
    unsafe fn hint_text(&self, to: Face, text: &CStr) {
        if let (true, Some(parts)) = (self.hinted.get().is_none(), self.parts.get()) {
            parts.hint.say(text);
            self.give_hint(parts, to, false);
        }
    }
    /// A mark in front takes it from one behind it.
    pub(super) unsafe fn hint_spot(&self, spot: Face) {
        let Some(parts) = self.parts.get() else { return };
        let is_free = match self.hinted.get() {
            None => true,
            Some((now, is_spot)) => is_spot && layer(now) < layer(spot),
        };
        if is_free {
            let Some(mark) = mark_of(spot) else { return };
            match quests::of_mark(mark.face(), true) {
                Some(task) => self.tell(parts, task),
                None => parts.hint.say(said(mark.hint())),
            }
            self.give_hint(parts, spot, true);
        }
    }
    unsafe fn tell(&self, parts: &Parts, task: Task) {
        parts.hint.tell(&*task, native::game_time());
    }
    pub(super) unsafe fn hint_task(&self, task: Task, at: Face) {
        if let Some(parts) = self.parts.get() {
            self.tell(parts, task);
            self.give_hint(parts, at, false);
        }
    }
    pub(super) fn hide_hint(&self) {
        self.hinted.set(None);
    }
    pub(super) fn hide_hint_of(&self, of: Face) {
        if self.hinted.get().is_some_and(|h| h.0 == of) {
            self.hide_hint();
        }
    }
    pub(super) unsafe fn draw_hint(&self) {
        let (Some(parts), Some((of, is_spot))) = (self.parts.get(), self.hinted.get()) else { return };
        if parts.menu.is_shown() {
            return;
        }
        let is_there = !is_spot || mark_of(of).is_some_and(|mark| mark.has_hint());
        if is_there {
            parts.hint.draw();
        }
    }

    /// The map of a level is under the cursor.
    pub(super) unsafe fn hover(&self, map: Face, name: &CStr) {
        const DELAY: u32 = 500;
        self.hovered.set(map);
        let Some(parts) = self.parts.get() else { return };
        if self.moment().now > map.focus_time().wrapping_add(DELAY) {
            if similar(parts.map.map().zoom().x, parts.map.state().least_zoom, EPS_L) {
                self.hint_text(map, name);
            } else {
                self.hide_hint_of(map);
            }
        }
    }

    // ---- the menu ----

    /// All marks under the cursor, one for each object, those in front first
    unsafe fn marks_at(&self, clicked: Face, cursor: Vec2) -> Vec<Rc<Mark>> {
        let mut found: Vec<Rc<Mark>> = Vec::new();
        let parent = clicked.parent();
        if !parent.is_none() {
            for &spot in parent.children().to_vec().iter().rev() {
                if let Some(mark) = mark_of(spot).filter(|mark| found.iter().all(|f| f.object != mark.object)) {
                    if spot.on_screen().contains(cursor) {
                        found.push(mark);
                    }
                }
            }
        }
        if found.is_empty() {
            found.extend(mark_of(clicked));
        }
        found
    }

    /// Remembers whom the lines from `first` on are about, and those of the menus that they open.
    unsafe fn own_lines(&self, menu: Face, first: u32, owner: &Owner) {
        for i in first..xr_rs_pop_up_count(native::held(menu)) {
            let line = xr_rs_pop_up_line(native::held(menu), i);
            self.owners.borrow_mut().push((line, owner.clone()));
            let next = xr_rs_pop_up_menu_of(native::held(menu), line);
            if !next.is_none() {
                self.own_lines(next, 0, owner);
            }
        }
    }

    /// `ActivatePropertiesBox`: `clicked` is the window of a mark, or none.
    pub(super) unsafe fn open_menu(&self, clicked: Face) {
        let Some(parts) = self.parts.get() else { return };
        let (menu, cursor) = (parts.menu.face(), self.moment().cursor);
        let marks = if spot_of(clicked).is_some() { self.marks_at(clicked, cursor) } else { Vec::new() };
        xr_rs_pop_up_clear(native::held(menu));
        self.owners.borrow_mut().clear();

        let mut owners = Vec::new();
        for mark in marks {
            let hint = mark.hint();
            owners.push(Owner { object: mark.object, level: mark.level().into(), hint: (!hint.is_null()).then(|| said(hint).into()) });
        }
        for owner in &owners {
            let title = CString::new(hint_title(owner.hint.as_ref().map_or(b"", |h| h.to_bytes()))).unwrap_or_default();
            let before = xr_rs_pop_up_count(native::held(menu));
            let line = xr_rs_pop_up_add_header(native::held(menu), if title.is_empty() { owner.level.as_ptr() } else { title.as_ptr() });
            map_game::fill_menu(menu, owner.object, owner.level.as_ptr(), owner.hint());
            if xr_rs_pop_up_count(native::held(menu)) == before + 1 {
                xr_rs_pop_up_remove(native::held(menu), line);
            } else {
                self.own_lines(menu, before + 1, owner);
            }
        }

        let top = owners.first().cloned().unwrap_or(Owner { object: NOBODY, level: c"".into(), hint: None });
        let before = xr_rs_pop_up_count(native::held(menu));
        let level = self.hovered.get();
        if let Some((name, _, view)) = parts.levels.iter().find(|l| l.1 .0.face() == level) {
            let sight = self.sight(parts);
            let click = Click {
                level: name.as_ptr(),
                hint: top.hint(),
                on_global: sight.under_cursor(cursor),
                place: real_under_cursor(&view.map(), level.on_screen().lt(), sight.view.lt(), cursor),
                object: top.object,
            };
            map_game::fill_menu_of_place(menu, &click);
        }
        self.own_lines(menu, before, &top);

        if xr_rs_pop_up_count(native::held(menu)) > 0 {
            let corner = parts.window.face().on_screen().lt();
            map_game::open_menu(menu, &parts.frame.face().on_screen().sub(corner.x, corner.y), &cursor.sub(corner));
        }
    }

    /// A mark was clicked.
    pub(super) unsafe fn choose(&self, spot: Face) {
        if let Some(mark) = mark_of(spot) {
            if let Some(task) = quests::of_mark(mark.face(), true) {
                quests::activate(task);
            }
            map_game::choose(mark.object, mark.level().as_ptr(), mark.kind.as_ptr());
        }
    }

    unsafe fn menu_clicked(&self, parts: &Parts) {
        let (menu, spare) = (parts.menu.face(), parts.spare_menu.face());
        let line = xr_rs_pop_up_clicked(native::held(menu));
        if line.is_none() {
            return;
        }
        let owner = self.owners.borrow().iter().find(|o| o.0 == line).map(|o| o.1.clone());
        if let Some(owner) = owner {
            // Mods remember whom they were asked about last. After several marks that is the last one, so they are asked again.
            if owner.object != NOBODY {
                xr_rs_pop_up_clear(native::held(spare));
                map_game::fill_menu(spare, owner.object, owner.level.as_ptr(), owner.hint());
                xr_rs_pop_up_clear(native::held(spare));
            }
            map_game::tell_owner(owner.object, owner.level.as_ptr());
        }
        map_game::tell_clicked(menu);
    }

    // ---- buttons ----

    unsafe fn press(&self, parts: &Parts, nav: Nav) {
        match nav {
            Nav::Legend => {
                if let Some(page) = self.page.upgrade() {
                    page.turn_legend();
                }
            }
            Nav::Player => self.go_to_player(parts),
            Nav::ZoomIn | Nav::ZoomOut => self.change_zoom(parts, nav == Nav::ZoomIn, false),
            Nav::All => self.show_all(parts),
            _ => {}
        }
    }

    /// The map moves as long as one of the arrows is held.
    unsafe fn look_at_arrows(&self, parts: &Parts) {
        const PERIOD: u32 = 10;
        let now = self.moment().now;
        if now.wrapping_sub(self.nav_time.get()) < PERIOD {
            return;
        }
        self.nav_time.set(now);
        let mut held = [false; 4];
        for (held, nav) in held.iter_mut().zip([Nav::Up, Nav::Left, Nav::Right, Nav::Down]) {
            let c = parts.navs.1[nav as usize];
            *held = c.face().is_under_cursor() && c.is_pressed();
        }
        let step = self.flight.borrow().step;
        if let Some(by) = map_move(held, step) {
            self.drag(parts, by);
        }
    }
}

impl Own for MapWindow {
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        let Some(parts) = self.parts.get() else { return };
        let player = self.moment().player;
        let has_walked = self.flight.borrow().has_walked(player);
        if has_walked {
            self.go_to_player(parts);
        }
        parts.global.detach_all();
        parts.global.show(false);
        for (_, level, _) in &parts.levels {
            level.0.detach_all();
        }
        if shown {
            let view = parts.frame.face().on_screen();
            parts.global.show(true);
            parts.map.change(|s| s.work = view);
            for (_, level, map) in &parts.levels {
                parts.global.attach(level.0);
                level.0.show(true);
                map.change(|s| s.work = view);
            }
            if self.is_new.get() {
                base.update(); // only maps, not their way
                self.go_to_player(parts);
                self.is_new.set(false);
            }
            tell_player(c"ui_pda_map_local");
        }
        self.hide_hint();
    }

    unsafe fn draw(&self, base: Base) {
        base.draw();
        if let Some(parts) = self.parts.get() {
            parts.navs.0.draw();
        }
    }

    unsafe fn update(&self, base: Base) {
        let Some(parts) = self.parts.get() else { return base.update() };
        let view = parts.frame.face().on_screen();
        parts.map.change(|s| s.work = view);
        base.update();
        let (sight, m) = (self.sight(parts), self.moment());
        let least = parts.map.state().least_zoom;
        let place = self.flight.borrow_mut().update(&sight, least, m.time, m.frame);
        if let Some(place) = place {
            parts.global.face().set_pos(place.lt());
            parts.global.face().set_size(place.size());
            parts.global.update();
            self.set_bars(parts);
        }
        self.look_at_arrows(parts);
    }

    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        let (Some(parts), m) = (self.parts.get(), self.moment()) else { return false };
        if !parts.frame.face().on_screen().contains(m.cursor) {
            return false;
        }
        match action {
            mouse::RIGHT_UP => {
                self.open_menu(Face::NONE);
                return false;
            }
            mouse::MOVE if m.is_held => self.drag(parts, m.moved),
            mouse::WHEEL_DOWN => self.change_zoom(parts, m.wheel_is_inverted, true),
            mouse::WHEEL_UP => self.change_zoom(parts, !m.wheel_is_inverted, true),
            _ => return false,
        }
        true
    }

    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        match (key, self.parts.get()) {
            (key::NUMPAD_MINUS | key::NUMPAD_PLUS, Some(parts)) => {
                self.change_zoom(parts, key == key::NUMPAD_PLUS, false);
                true
            }
            _ => base.key(key, action),
        }
    }

    unsafe fn held_key(&self, base: Base, key: i32) -> bool {
        let step = self.flight.borrow().step;
        let by = match key {
            key::UP => Vec2::new(0.0, step),
            key::DOWN => Vec2::new(0.0, -step),
            key::LEFT => Vec2::new(step, 0.0),
            key::RIGHT => Vec2::new(-step, 0.0),
            _ => return base.held_key(key),
        };
        if let Some(parts) = self.parts.get() {
            self.drag(parts, by);
        }
        true
    }

    /// Nothing goes on to the controls.
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        let Some(parts) = self.parts.get() else { return };
        let is_bar = |i: usize| parts.bars.is_some_and(|bars| bars[i].face() == from);
        match what {
            button::DOWN => {
                const ALL: [Nav; 5] = [Nav::Legend, Nav::ZoomIn, Nav::Player, Nav::ZoomOut, Nav::All];
                if let Some(&nav) = ALL.iter().find(|&&n| parts.navs.1[n as usize].face() == from) {
                    self.press(parts, nav);
                }
            }
            message::BAR_VERTICAL if is_bar(0) => {
                let y = -(map_game::bar_at(from) as f32);
                parts.global.place(Vec2::new(parts.global.pos().x, y));
            }
            message::BAR_HORIZONTAL if is_bar(1) => {
                let x = -(map_game::bar_at(from) as f32);
                parts.global.place(Vec2::new(x, parts.global.pos().y));
            }
            message::MENU_CLICKED if from == parts.menu.face() => self.menu_clicked(parts),
            _ => {}
        }
    }

    unsafe fn reset(&self, _: Base) {
        let mut flight = self.flight.borrow_mut();
        let center = flight.center;
        flight.go_to(center);
    }
}

/// The mark that a window shows
fn mark_of(window: Face) -> Option<Rc<Mark>> {
    spot_of(window)?.mark()
}
fn layer(spot: Face) -> i32 {
    spot_of(spot).map_or(0, |s| s.layer())
}

unsafe fn current<'a>() -> Option<&'a MapWindow> {
    CURRENT.load(Ordering::Acquire).as_ref()
}

/// The PDA's map glides to a place in the world of a level, or to its middle.
pub unsafe fn go_to(level: &CStr, at: Option<Vec2>, closer: bool) {
    if let Some(w) = current() {
        w.go_to(level, at, closer);
    }
}

/// A mark is deleted.
pub unsafe fn forget(mark: &Rc<Mark>) {
    if let Some(w) = current() {
        if w.hinted.get().is_some_and(|(of, is_spot)| is_spot && mark_of(of).is_some_and(|m| Rc::ptr_eq(&m, mark))) {
            w.hide_hint();
        }
    }
}
