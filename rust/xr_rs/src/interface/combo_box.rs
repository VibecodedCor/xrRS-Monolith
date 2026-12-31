//! `CUIComboBox`: a field that opens a list of choices below itself. Scripts know it.

#![allow(clippy::missing_safety_doc)]

use super::list_box::{Numbers, Row, CHOSEN, CLICKED};
use super::looks::{Looks, LooksWindow};
use super::own::{mouse, Base, Held, Own};
use super::page::{picture_dimensions, said, translated, Control, Kind, Look};
use super::scroll::List;
use super::settings::{changed, Link, Setting};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::math::Vec2;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// Without the list
const HEIGHT: f32 = 20.0;
/// Between the left edge and the texts
const INDENT: f32 = 5.0;
/// How many choices are seen at once if nobody says it
const SEEN: i32 = 4;

#[derive(Clone, Copy)]
struct Parts {
    me: Control,
    /// Behind the text
    line: Control,
    text: Control,
    /// Around the list
    frame: Control,
    list: Control,
}

struct State {
    /// The number of the choice
    now: i32,
    /// Before the options were changed
    before: i32,
    /// How many choices are seen at once. 0: nobody has said it.
    seen: i32,
    /// Of the text, if it is enabled and if not
    colors: [u32; 2],
    is_open: bool,
    is_ready: bool,
    /// Numbers of choices that are left out
    hidden: Vec<i32>,
}

struct ComboBox {
    link: Link,
    parts: RefCell<Option<Parts>>,
    /// What `Parts::line` is
    looks: RefCell<Option<Rc<Looks>>>,
    state: RefCell<State>,
}

/// The number of a choice
fn number(row: &Row) -> i32 {
    row.numbers().data as isize as i32
}

impl ComboBox {
    fn parts(&self) -> Parts {
        self.parts.borrow().expect("it is built at once")
    }
    unsafe fn list(&self) -> (Rc<List>, Control) {
        let list = self.parts().list;
        (list.own(), list)
    }
    unsafe fn init(&self, at: Vec2, width: f32) {
        let Parts { me, line, text, frame, list } = self.parts();
        let (seen, color) = {
            let mut state = self.state.borrow_mut();
            state.is_ready = true;
            if state.seen == 0 {
                state.seen = SEEN;
            }
            (state.seen as f32, state.colors[0])
        };
        me.place(at);
        me.resize(Vec2::new(width, HEIGHT));
        line.place(Vec2::ZERO);
        line.resize(Vec2::new(width, HEIGHT));
        let looks = self.looks.borrow().clone().expect("it is built at once");
        // Both have the same picture, so nobody sees which it is.
        for look in [Look::Enabled, Look::Highlighted] {
            looks.picture(line, look, c"ui_inGame2_combobox_linetext", false);
        }
        looks.keep_ends();

        text.place(Vec2::new(INDENT, 0.0));
        text.resize(Vec2::new(width - INDENT, HEIGHT));
        text.text_in_middle();
        text.text_color(color);
        text.enable(false);

        let height = picture_dimensions(c"ui_inGame2_combobox_line_b").y;
        list.place(Vec2::new(INDENT, 0.0));
        list.resize(Vec2::new(width - INDENT, height * seen));
        let rows = list.own::<List>();
        rows.init(list);
        rows.set_rows(color, c"ui_inGame2_combobox_line", height);
        frame.frame_picture(c"ui_inGame2_combobox");
        frame.resize(Vec2::new(width, height * seen));
        frame.place(Vec2::new(0.0, HEIGHT));
        list.show(true);
        frame.show(false);
        list.set_target(me);
    }

    unsafe fn add(&self, name: &CStr, number: i32) -> Face {
        assert!(self.state.borrow().is_ready, "a choice is added to a combo box that is not initialized");
        let (list, me) = self.list();
        let new = list.add_text(me, name);
        let row = new.own::<Row>();
        row.set_numbers(Numbers { data: number as isize as *mut c_void, ..row.numbers() });
        new.face()
    }
    /// Shows what is chosen in the list, and returns its number.
    unsafe fn show_chosen(&self) -> Option<i32> {
        let (_, row) = self.list().0.chosen_row()?;
        self.parts().text.text(said(row.words()));
        Some(number(&row))
    }
    unsafe fn open(&self, on: bool) {
        let Parts { me, line, text, frame, list } = self.parts();
        if on {
            me.set_height(text.size().y + list.size().y);
        }
        frame.show(on);
        if !on {
            me.set_height(line.size().y);
        }
        self.state.borrow_mut().is_open = on;
        if let Some(parent) = me.parent() {
            parent.capture(me, on);
        }
    }
    /// Somebody has clicked on a line of the list.
    unsafe fn choose(&self) {
        let Some(new) = self.show_chosen() else { return };
        let old = core::mem::replace(&mut self.state.borrow_mut().now, new);
        self.open(false);
        if old != new {
            self.parts().me.tell_target(CHOSEN, null_mut());
        }
    }
    unsafe fn clear(&self) {
        let (list, me) = self.list();
        list.clear(me);
        self.parts().text.text(c"");
        self.state.borrow_mut().now = 0;
        self.open(false);
        self.state.borrow_mut().hidden.clear();
    }
    fn hide(&self, number: i32, is_hidden: bool) {
        let hidden = &mut self.state.borrow_mut().hidden;
        hidden.retain(|&n| n != number);
        if is_hidden {
            hidden.push(number);
        }
    }
}

impl Setting for ComboBox {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn load(&self) {
        let (list, me) = self.list();
        list.clear(me);
        for (name, number) in self.link.tokens() {
            let is_hidden = self.state.borrow().hidden.contains(&number);
            if !is_hidden {
                self.add(&name, number);
            }
        }
        let now = translated(&self.link.text());
        self.parts().text.text(now);
        list.choose(list.row_with_text(now).unwrap_or(Face::NONE));
        self.state.borrow_mut().now = list.chosen_row().map_or(1, |(_, row)| number(&row));
    }
    unsafe fn keep(&self) {
        let mut state = self.state.borrow_mut();
        state.before = state.now;
    }
    unsafe fn write(&self) {
        let now = self.state.borrow().now;
        let all = self.link.tokens();
        let name = all.iter().find(|(_, number)| *number == now).map_or(c"", |(name, _)| name);
        self.link.write(name.to_bytes());
    }
    /// The lines have no tags, so it is always the last one that is chosen then.
    unsafe fn put_back(&self) {
        let before = {
            let mut state = self.state.borrow_mut();
            state.now = state.before;
            state.before
        };
        changed(self);
        let (list, _) = self.list();
        let at = list.number_of_tag(before as u32);
        list.choose(match at {
            Some(at) => list.row_at(at).unwrap_or(Face::NONE),
            None => Face::NONE,
        });
        if let Some(now) = self.show_chosen() {
            self.state.borrow_mut().now = now;
        }
        changed(self);
    }
    unsafe fn is_changed(&self) -> bool {
        let state = self.state.borrow();
        state.now != state.before
    }
}

impl Own for ComboBox {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        let color = self.state.borrow().colors[!base.face().is_enabled() as usize];
        self.parts().text.text_color(color);
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        if action != mouse::LEFT_DOWN {
            return false;
        }
        let is_open = self.state.borrow().is_open;
        if is_open {
            let on_bar = self.list().0.bar_window().is_some_and(|bar| bar.face().is_under_cursor());
            if !on_bar {
                self.open(false);
            }
            return !on_bar;
        }
        self.open(!self.parts().frame.is_shown());
        true
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
        if what == CLICKED && from == self.parts().list.face() {
            self.choose();
        }
    }
}

unsafe fn combo(held: *const Held) -> Rc<ComboBox> {
    Held::own(held)
}

#[no_mangle]
pub extern "C" fn xr_rs_combo_new() -> *mut Held {
    let state = State { now: 0, before: 0, seen: 0, colors: [0xff00_ff00, 0], is_open: false, is_ready: false, hidden: Vec::new() };
    Held::new(Kind::Window, Rc::new(ComboBox { link: Link::default(), parts: RefCell::default(), looks: RefCell::default(), state: RefCell::new(state) }))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_build(held: *const Held, w: Face) {
    let me = Control::of(Kind::Window, w);
    let LooksWindow(line, looks) = LooksWindow::new(Kind::Line);
    line.belongs_to_parent();
    me.attach(line);
    *combo(held).looks.borrow_mut() = Some(looks);
    let text = Control::new(Kind::Text, me);
    let frame = Control::new(Kind::Frame, me);
    let list = Control::new(Kind::ListBox, frame);
    *combo(held).parts.borrow_mut() = Some(Parts { me, line, text, frame, list });
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_init(held: *const Held, at: &Vec2, width: f32) {
    combo(held).init(*at, width);
}
/// How many choices are seen at once, only before it is initialized
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_set_seen(held: *const Held, count: i32) {
    let combo = combo(held);
    let mut state = combo.state.borrow_mut();
    assert!(state.seen == 0, "a combo box gets another height");
    state.seen = count;
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_color(held: *const Held, color: u32, is_on: bool) {
    combo(held).state.borrow_mut().colors[!is_on as usize] = color;
}
/// `CUIListBox`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_list(held: *const Held) -> Face {
    combo(held).parts().list.face()
}
/// What is drawn above all others: the open list, or null
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_above(held: *const Held) -> Face {
    let Parts { me, frame, .. } = combo(held).parts();
    if frame.is_shown() && me.face().is_seen() {
        frame.face()
    } else {
        Face::NONE
    }
}
/// `CUIListBoxItem`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_add(held: *const Held, name: *const c_char, number: i32) -> Face {
    combo(held).add(said(name), number)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_clear(held: *const Held) {
    combo(held).clear();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_number(held: *const Held) -> i32 {
    combo(held).state.borrow().now
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_combo_hide(held: *const Held, number: i32, is_hidden: bool) {
    combo(held).hide(number, is_hidden);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_text(held: *const Held) -> *const c_char {
    combo(held).parts().text.words()
}
/// Null: nothing changes
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_combo_set_text(held: *const Held, text: *const c_char) {
    if !text.is_null() {
        combo(held).parts().text.text(said(text));
    }
}
