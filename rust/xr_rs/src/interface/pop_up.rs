//! Menus that open where the cursor is, on a click with the right button: `CUIPropertiesBox`, which scripts know. A line of a menu can
//! have a menu of its own, which opens beside it when the cursor is there.

#![allow(clippy::missing_safety_doc)]

use super::list_box::{self, Numbers, Row};
use super::own::{mouse, Base, Held, Own};
use super::page::{clock, cursor, joined, said, Control, Kind, Layout, Owned};
use super::scroll::List;
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::math::scalar::{i_floor, max};
use crate::math::{Rect, Vec2};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// `PROPERTY_CLICKED`
pub const CLICKED: i32 = 38;
/// How long a menu stays open without the cursor, in milliseconds
const STAYS_OPEN: u32 = 300;
/// Between a menu and its list
const MARGIN: f32 = 5.0;

/// A line with a menu of its own
#[derive(Clone, Copy)]
struct Branch {
    line: Face,
    menu: Control,
}

#[derive(Default)]
struct State {
    /// It belongs to a line of another one.
    is_branch: bool,
    /// The one of its own menus that is open
    open: Option<Branch>,
    branches: Vec<Branch>,
    /// The part of the parent that it was shown in
    room: Rect,
    /// When the open menu closes, or 0
    close_at: u32,
}

/// `me` is its window. The menus and lines that it knows exist.
pub struct PopUp {
    lines: Owned,
    state: RefCell<State>,
}

/// The size of a menu that is too high for its room: it gets a scroll bar.
fn cut(size: Vec2, room: &Rect, point: Vec2, bar: f32) -> Option<Vec2> {
    let (above, below) = (point.y - room.y1, room.y2 - point.y);
    let most = max(above, below) - MARGIN * 2.0;
    (size.y > most).then(|| Vec2::new(size.x + bar, most))
}
/// To the left of the point and below it, if there is room, or else above, or to the right above, or right below.
fn place(size: Vec2, room: &Rect, point: Vec2) -> Vec2 {
    let is_left = point.x - size.x > room.x1;
    let is_above = point.y - size.y > room.y1;
    if is_left && point.y + size.y < room.y2 {
        Vec2::new(point.x - size.x, point.y)
    } else if is_left && is_above {
        Vec2::new(point.x - size.x, point.y - size.y)
    } else if point.x + size.x < room.x2 && is_above {
        Vec2::new(point.x, point.y - size.y)
    } else {
        point
    }
}

/// What a menu does with the mouse
enum Goes {
    Here,
    /// To one of the menus that belong to it
    To(Control),
    /// To nobody: the click was elsewhere.
    Nowhere,
}

impl PopUp {
    unsafe fn new() -> Rc<PopUp> {
        let lines = Owned::new(Kind::ListBox);
        {
            let list = lines.0.own::<List>();
            list.look().borrow_mut().at_once = true;
        }
        Rc::new(PopUp { lines, state: RefCell::default() })
    }
    unsafe fn list(&self) -> Rc<List> {
        self.lines.0.own()
    }
    pub unsafe fn init(&self, me: Control, at: Vec2, size: Vec2) {
        me.place(at);
        me.resize(size);
        me.attach(self.lines.0);
        let layout = Layout::open(c"actor_menu.xml");
        me.frame_picture(layout.words(c"properties_box:texture").unwrap_or(c""));
        self.lines.0.read(&layout, c"properties_box:list");
        self.lines.0.place(Vec2::new(MARGIN, MARGIN));
        self.lines.0.resize(Vec2::new(size.x - MARGIN * 2.0, size.y - MARGIN * 2.0));
    }

    fn open(&self) -> Option<Branch> {
        self.state.borrow().open
    }
    fn menu_of(&self, line: Face) -> Option<Control> {
        self.state.borrow().branches.iter().find(|b| b.line == line).map(|b| b.menu)
    }

    pub unsafe fn add(&self, text: &CStr, numbers: Numbers) {
        let list = self.list();
        list.add_text(self.lines.0, text).own::<Row>().set_numbers(numbers);
    }
    unsafe fn add_header(&self, text: &CStr) -> Control {
        let line = self.list().add_text(self.lines.0, text);
        line.own::<Row>().set_color(0xffff_d27f);
        line.enable(false);
        line
    }
    /// A line with a menu, which is still empty and belongs to the window around `me`
    unsafe fn add_menu(&self, me: Control, label: &CStr) -> Control {
        let around = me.parent().expect("a menu is attached before it gets menus of its own");
        let line = self.list().add_text(self.lines.0, &joined(&[label.to_bytes(), b"  >"], 512));
        let menu = Control::alone(Kind::PopUp);
        let own = menu.own::<PopUp>();
        own.init(menu, Vec2::ZERO, Vec2::new(me.size().x, 300.0));
        own.state.borrow_mut().is_branch = true;
        menu.set_target(me);
        around.attach(menu);
        own.hide(menu);
        self.state.borrow_mut().branches.push(Branch { line: line.face(), menu });
        menu
    }
    unsafe fn remove(&self, line: Face) {
        if let Some(menu) = self.menu_of(line) {
            if self.open().is_some_and(|open| open.menu == menu) {
                self.close_open();
            }
            menu.own::<PopUp>().drop_menus();
            leave_parent(menu);
            let mut state = self.state.borrow_mut();
            let at = state.branches.iter().position(|b| b.line == line);
            at.map(|at| state.branches.remove(at));
        }
        self.list().remove(Control::of(Kind::Row, line));
    }
    pub unsafe fn clear(&self) {
        self.drop_menus();
        self.list().clear(self.lines.0);
    }
    unsafe fn drop_menus(&self) {
        self.close_open();
        loop {
            let Some(first) = self.state.borrow().branches.first().copied() else { break };
            self.state.borrow_mut().branches.remove(0);
            first.menu.own::<PopUp>().drop_menus();
            leave_parent(first.menu);
        }
    }

    pub unsafe fn show(&self, me: Control, room: &Rect, point: Vec2) {
        let (list, lines) = (self.list(), self.lines.0);
        if let Some(size) = cut(me.size(), room, point, list.bar_window().map_or(0.0, |bar| bar.face().size().x)) {
            me.resize(size);
            lines.resize(size);
            list.init(lines);
            list.stretch_all(lines);
            list.changed();
        }
        self.state.borrow_mut().room = *room;
        me.place(place(me.size(), room, point));
        me.show(true);
        me.reset_children();
        let is_branch = self.state.borrow().is_branch;
        if !is_branch {
            if let Some(parent) = me.parent() {
                parent.capture(me, true);
            }
        }
        let height = list.inner_size(lines).y;
        if height > lines.size().y {
            list.set_bar_range(i_floor(height));
        }
    }
    pub unsafe fn hide(&self, me: Control) {
        me.show(false);
        me.face().let_go();
        self.close_open();
    }
    unsafe fn close_open(&self) {
        if let Some(open) = self.open() {
            open.menu.own::<PopUp>().hide(open.menu);
        }
        let mut state = self.state.borrow_mut();
        state.open = None;
        state.close_at = 0;
    }
    /// The menu of a line opens beside this one, right or left of it.
    unsafe fn open_menu(&self, me: Control, branch: Branch) {
        let room = self.state.borrow().room;
        let left = me.pos().x;
        let right = left + me.size().x;
        let width = branch.menu.size().x;
        let x = if right + width <= room.x2 { right } else { left - width };
        let y = branch.line.on_screen().y1 - me.face().parent().on_screen().y1;
        branch.menu.own::<PopUp>().show(branch.menu, &Rect { x1: x, y1: y, ..room }, Vec2::new(x, y));
        let mut state = self.state.borrow_mut();
        state.open = Some(branch);
        state.close_at = 0;
    }

    /// As high as its lines, and as wide as the longest one
    pub unsafe fn fit(&self, me: Control) {
        let (list, lines) = (self.list(), self.lines.0);
        let (height, indents) = (list.look().borrow().height, list.indents());
        let size = Vec2::new(list.longest() + indents.x + 2.0, height * list.items().len() as f32 + indents.y);
        me.resize(size);
        lines.resize(me.size());
        list.stretch_all(lines);
    }
    /// The line that was clicked, in this menu or the open one of a line
    pub unsafe fn clicked(&self) -> Option<Face> {
        match self.open() {
            Some(open) if open.menu.is_shown() => open.menu.own::<PopUp>().clicked(),
            _ => self.list().chosen_row().map(|(w, _)| w),
        }
    }

    /// It, or one of the menus that belong to it
    unsafe fn under(&self, me: Control, cursor: Vec2) -> Option<Control> {
        if let Some(open) = self.open().filter(|open| open.menu.is_shown()) {
            if let Some(deeper) = open.menu.own::<PopUp>().under(open.menu, cursor) {
                return Some(deeper);
            }
        }
        me.face().on_screen().contains(cursor).then_some(me)
    }
    /// The menu that all the others belong to gets the mouse, also for those.
    unsafe fn whose_mouse(&self, me: Control, is_down: bool) -> Goes {
        if self.state.borrow().is_branch {
            return Goes::Here;
        }
        match self.under(me, cursor()) {
            Some(menu) if menu.face() != me.face() => Goes::To(menu),
            None if is_down => Goes::Nowhere,
            _ => Goes::Here,
        }
    }
    /// A mouse in this very menu
    unsafe fn mouse_here(&self, base: Base, at: Vec2, action: i32) -> bool {
        if !matches!(action, mouse::WHEEL_UP | mouse::WHEEL_DOWN) {
            return base.mouse(at, action);
        }
        let (list, lines) = (self.list(), self.lines.0);
        if list.inner_size(lines).y > lines.size().y {
            list.mouse(Base::of(lines, Kind::Window), at, action);
        }
        true
    }
}

unsafe fn leave_parent(menu: Control) {
    if let Some(parent) = menu.parent() {
        parent.detach(menu);
    }
}

impl Own for PopUp {
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        let me = base.control();
        let is_line = from == self.lines.0.face() && what == list_box::CLICKED;
        if is_line && self.list().chosen_row().is_some_and(|(line, _)| self.menu_of(line).is_some()) {
            return;
        }
        let from_menu = || self.state.borrow().branches.iter().any(|b| b.menu.face() == from);
        if is_line || (what == CLICKED && from != self.lines.0.face() && from_menu()) {
            me.tell_target(CLICKED, null_mut());
            self.hide(me);
        }
        base.hear(from, what, data);
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        let me = base.control();
        match self.whose_mouse(me, matches!(action, mouse::LEFT_DOWN | mouse::RIGHT_DOWN)) {
            Goes::Here => self.mouse_here(base, at, action),
            Goes::Nowhere => {
                self.hide(me);
                true
            }
            Goes::To(menu) => {
                let (cursor, corner) = (cursor(), menu.face().on_screen());
                menu.own::<PopUp>().mouse_here(Base::of(menu, Kind::Frame), Vec2::new(cursor.x - corner.x1, cursor.y - corner.y1), action)
            }
        }
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        let (me, cursor) = (base.control(), cursor());
        let is_on = |w: Face| w.on_screen().contains(cursor);
        let line = self.state.borrow().branches.iter().copied().find(|b| is_on(b.line));
        let open = self.open();
        if let Some(line) = line.filter(|line| open.is_none_or(|open| open.menu != line.menu)) {
            self.close_open();
            self.open_menu(me, line);
            return;
        }
        let Some(open) = open.filter(|open| open.menu.is_shown()) else { return };
        let is_near = is_on(open.line) || open.menu.own::<PopUp>().under(open.menu, cursor).is_some();
        let now = clock().now;
        {
            let mut state = self.state.borrow_mut();
            if is_near {
                state.close_at = 0;
            } else if state.close_at == 0 {
                state.close_at = now.wrapping_add(STAYS_OPEN);
            }
            if state.close_at == 0 || now < state.close_at {
                return;
            }
        }
        self.close_open();
    }
    unsafe fn key(&self, _: Base, _: i32, _: i32) -> bool {
        true
    }
}

// For `CUIPropertiesBox`

unsafe fn menu(held: *const Held, w: Face) -> (Rc<PopUp>, Control) {
    (Held::own(held), Control::of(Kind::PopUp, w))
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_new() -> *mut Held {
    Held::new(Kind::Frame, PopUp::new())
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_init(held: *const Held, w: Face, at: &Vec2, size: &Vec2) {
    let (menu, me) = menu(held, w);
    menu.init(me, *at, *size);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_add(held: *const Held, text: *const c_char, numbers: &Numbers) {
    Held::own::<PopUp>(held).add(said(text), *numbers);
}
/// The line, `CUIListBoxItem`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_add_header(held: *const Held, text: *const c_char) -> Face {
    Held::own::<PopUp>(held).add_header(said(text)).face()
}
/// The menu, `CUIPropertiesBox`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_add_menu(held: *const Held, w: Face, label: *const c_char) -> Face {
    let (menu, me) = menu(held, w);
    menu.add_menu(me, said(label)).face()
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_remove(held: *const Held, line: Face) {
    Held::own::<PopUp>(held).remove(line);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_remove_with_tag(held: *const Held, tag: u32) {
    let list = Held::own::<PopUp>(held).list();
    let line = list.row_with_tag(tag).expect("no line of a menu has this tag");
    list.remove(Control::of(Kind::Row, line));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_clear(held: *const Held) {
    Held::own::<PopUp>(held).clear();
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_show(held: *const Held, w: Face, room: &Rect, point: &Vec2) {
    let (menu, me) = menu(held, w);
    menu.show(me, room, *point);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_hide(held: *const Held, w: Face) {
    let (menu, me) = menu(held, w);
    menu.hide(me);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_fit(held: *const Held, w: Face) {
    let (menu, me) = menu(held, w);
    menu.fit(me);
}
/// How many lines it has
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_count(held: *const Held) -> u32 {
    Held::own::<PopUp>(held).list().items().len() as u32
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_line(held: *const Held, number: u32) -> Face {
    Held::own::<PopUp>(held).list().row_at(number as usize).unwrap_or(Face::NONE)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_menu_of(held: *const Held, line: Face) -> Face {
    Held::own::<PopUp>(held).menu_of(line).map_or(Face::NONE, Control::face)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_pop_up_clicked(held: *const Held) -> Face {
    Held::own::<PopUp>(held).clicked().unwrap_or(Face::NONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        let room = Rect::new(0.0, 0.0, 100.0, 100.0);
        let size = Vec2::new(30.0, 40.0);
        let at = |x, y| place(size, &room, Vec2::new(x, y));
        assert_eq!([at(50.0, 20.0), at(50.0, 80.0), at(10.0, 80.0), at(10.0, 20.0)], [
            Vec2::new(20.0, 20.0),
            Vec2::new(20.0, 40.0),
            Vec2::new(10.0, 40.0),
            Vec2::new(10.0, 20.0)
        ]);
        assert_eq!(cut(size, &room, Vec2::new(0.0, 50.0), 7.0), None);
        assert_eq!(cut(Vec2::new(30.0, 90.0), &room, Vec2::new(0.0, 30.0), 7.0), Some(Vec2::new(37.0, 60.0)));
    }
}
