//! Lists of texts: `CUIListBox`, and its lines `CUIListBoxItem` and `CUIListBoxItemMsgChain`. Scripts know all three, and put windows
//! of their own between the lines too. Those do not count.

#![allow(clippy::missing_safety_doc)]

use super::own::{Base, Held, Own, LEFT_BUTTON, RIGHT_BUTTON};
use super::page::{self, row, said, text_width, translated, Control, Font, Kind};
use super::scroll::List;
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use super::xml;
use crate::math::Vec2;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `WINDOW_RBUTTON_DOWN`
const RIGHT_DOWN: i32 = 1;
/// `LIST_ITEM_CLICKED`
pub const CLICKED: i32 = 35;
/// `LIST_ITEM_SELECT`
pub const CHOSEN: i32 = 36;
/// `LIST_ITEM_FOCUS_RECEIVED`
const UNDER_CURSOR: i32 = 37;

/// How the lines of a list look
pub struct Rows {
    pub font: Font,
    pub height: f32,
    pub color: u32,
    /// Behind the line that is chosen
    picture: Option<CString>,
    /// The line under the cursor is chosen at once.
    pub at_once: bool,
    /// Colors within the text
    is_complex: bool,
    wraps: bool,
}

impl Default for Rows {
    fn default() -> Rows {
        Rows { font: null_mut(), height: 20.0, color: 0xff00_0000, picture: None, at_once: false, is_complex: false, wraps: true }
    }
}

/// `me` is the window of the list.
impl List {
    pub fn look(&self) -> &RefCell<Rows> {
        self.rows.as_ref().expect("only lists of texts have rows")
    }
    /// `picture`: behind the line that is chosen
    pub fn set_rows(&self, color: u32, picture: &CStr, height: f32) {
        let mut look = self.look().borrow_mut();
        (look.color, look.picture, look.height) = (color, Some(picture.to_owned()), height);
    }
    /// A new line, or one that a script has made, gets into the list.
    unsafe fn take_row(&self, me: Control, new: Control) {
        let (height, picture) = {
            let look = self.look().borrow();
            (look.height, look.picture.clone())
        };
        new.place(Vec2::ZERO);
        new.resize(Vec2::new(self.item_width(me), height));
        new.frame_lies(true);
        new.frame_picture(picture.as_deref().unwrap_or(c"ui_listline"));
        page::choose(new.face(), false);
        new.set_target(me);
        self.add(new, true);
    }
    pub unsafe fn add_row(&self, me: Control) -> Control {
        let (font, height, is_complex, wraps) = {
            let look = self.look().borrow();
            (look.font, look.height, look.is_complex, look.wraps)
        };
        let new = page::new_row(height);
        let text = new.own::<Row>().text();
        text.set_width(self.item_width(me));
        text.text_font(font);
        text.text_is_complex(is_complex);
        text.text_wraps(wraps);
        self.take_row(me, new);
        new
    }
    /// `name`: of a text of the game, or the text itself
    pub unsafe fn add_text(&self, me: Control, name: &CStr) -> Control {
        let new = self.add_row(me);
        let (height, color) = {
            let look = self.look().borrow();
            (look.height, look.color)
        };
        new.resize(Vec2::new(self.item_width(me), height));
        let text = new.own::<Row>().text();
        text.text_color(color);
        text.text(translated(name));
        text.set_width(self.item_width(me));
        new
    }

    /// The lines, which must not change meanwhile
    unsafe fn all_rows<'a>(&self) -> impl Iterator<Item = (Face, Rc<Row>)> + 'a {
        self.items().iter().filter_map(|&w| Some((w, row::<Row>(w)?)))
    }
    pub unsafe fn row_at(&self, number: usize) -> Option<Face> {
        let _lock = self.pad()?.lock();
        self.all_rows().nth(number).map(|(w, _)| w)
    }
    pub unsafe fn row_with_tag(&self, tag: u32) -> Option<Face> {
        let _lock = self.pad()?.lock();
        self.all_rows().find(|(_, row)| row.numbers().tag == tag).map(|(w, _)| w)
    }
    pub unsafe fn row_with_text(&self, text: &CStr) -> Option<Face> {
        let _lock = self.pad()?.lock();
        self.all_rows().find(|(_, row)| said(row.text().words()) == text).map(|(w, _)| w)
    }
    pub unsafe fn number_of(&self, wanted: Face) -> Option<usize> {
        let _lock = self.pad()?.lock();
        self.all_rows().position(|(w, _)| w == wanted)
    }
    /// The number of the last one if none has it
    pub unsafe fn number_of_tag(&self, tag: u32) -> Option<usize> {
        let _lock = self.pad()?.lock();
        let mut last = None;
        for (number, (_, row)) in self.all_rows().enumerate() {
            last = Some(number);
            if row.numbers().tag == tag {
                break;
            }
        }
        last
    }
    /// The widest text
    pub unsafe fn longest(&self) -> f32 {
        let Some(pad) = self.pad() else { return 0.0 };
        let _lock = pad.lock();
        let width = |row: Rc<Row>| text_width(row.text().text_font_now(), row.text().words());
        self.all_rows().map(|(_, row)| width(row)).fold(0.0, |longest, width| if width > longest { width } else { longest })
    }
    pub unsafe fn chosen_row(&self) -> Option<(Face, Rc<Row>)> {
        let chosen = self.chosen()?;
        Some((chosen, row(chosen)?))
    }

    /// Something in the list tells something.
    pub(super) unsafe fn row_tells(&self, me: Control, from: Face, what: i32, data: *mut c_void) {
        match what {
            CHOSEN | CLICKED => me.tell_target(what, data),
            UNDER_CURSOR if self.look().borrow().at_once => self.choose(from),
            _ => {}
        }
    }
}

/// What others give a line: `XrRsRowNumbers`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Numbers {
    pub data: *mut c_void,
    pub tag: u32,
}

/// A line
pub struct Row {
    /// After a click on it others may do something too.
    is_link: bool,
    text: RefCell<Option<Control>>,
    /// C++ reads and writes them itself.
    numbers: UnsafeCell<Numbers>,
}

impl Row {
    fn text(&self) -> Control {
        self.text.borrow().expect("a line gets its text at once")
    }
    /// Until it changes. May be null
    pub unsafe fn words(&self) -> *const c_char {
        self.text().words()
    }
    pub unsafe fn set_color(&self, color: u32) {
        self.text().text_color(color);
    }
    pub fn numbers(&self) -> Numbers {
        // SAFETY: nobody holds a reference to them
        unsafe { *self.numbers.get() }
    }
    pub fn set_numbers(&self, to: Numbers) {
        // SAFETY: as above
        unsafe { *self.numbers.get() = to }
    }
    /// Another control behind those that are in the line
    unsafe fn append(&self, me: Control, kind: Kind, width: f32) -> Control {
        let at = {
            let _lock = me.lock();
            me.face().children().last().map_or(0.0, |last| last.pos().x + last.size().x)
        };
        let new = Control::alone(kind);
        new.place(Vec2::new(at, 0.0));
        new.resize(Vec2::new(width, me.size().y));
        me.attach(new);
        new
    }
    /// Another text, which looks as the first one
    unsafe fn append_text(&self, me: Control, text: &CStr, width: f32) -> Control {
        let first = *self.text.borrow();
        let new = self.append(me, Kind::Text, width);
        new.text_font(first.map_or(null_mut(), |t| t.text_font_now()));
        new.text_color(first.map_or(u32::MAX, |t| t.text_color_now()));
        new.text(text);
        new.text_in_middle();
        new
    }
    unsafe fn tag(&self) -> *mut c_void {
        (&raw mut (*self.numbers.get()).tag).cast()
    }
}

impl Own for Row {
    unsafe fn draw(&self, base: Base) {
        if page::is_chosen(base.face()) {
            base.control().frame_draw();
        }
        base.draw_children();
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        if received {
            base.control().tell_target(UNDER_CURSOR, null_mut());
        }
    }
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        let me = base.control();
        match button {
            LEFT_BUTTON => {
                if let Some(list) = me.parent().and_then(|pad| pad.parent()) {
                    page::choose_in_list(list.face(), me.face());
                }
                me.tell_target(CHOSEN, self.tag());
                me.tell_target(CLICKED, self.tag());
            }
            RIGHT_BUTTON => me.tell_target(RIGHT_DOWN, self.tag()),
            _ => return false,
        }
        !self.is_link
    }
}

// For `CUIListBox`

unsafe fn list(held: *const Held, w: Face) -> (Rc<List>, Control) {
    (Held::own(held), Control::of(Kind::Window, w))
}
fn face(row: Option<Face>) -> Face {
    row.unwrap_or(Face::NONE)
}
fn number(n: Option<usize>) -> u32 {
    n.map_or(u32::MAX, |n| n as u32)
}

/// How the lines look: C++ asks for this and changes it. `XrRsRowsLook`
#[repr(C)]
pub struct RowsLook {
    font: Font,
    height: f32,
    color: u32,
}

pub(super) unsafe fn set_letters(held: *const Held, font: Font, color: u32) {
    let list = Held::own::<List>(held);
    let mut look = list.look().borrow_mut();
    (look.font, look.color) = (font, color);
}
/// As a layout file has it
#[no_mangle]
pub unsafe extern "C" fn xr_rs_rows_set(held: *const Held, color: u32, font: Font, v: &xml::ListBox) {
    let list = Held::own::<List>(held);
    let mut look = list.look().borrow_mut();
    (look.font, look.height, look.color) = (font, v.item_height, color);
    (look.is_complex, look.wraps) = (v.complex != 0, v.wrap != 0);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rows_add(held: *const Held, w: Face, text: *const c_char) -> Face {
    let (list, me) = list(held, w);
    list.add_text(me, said(text)).face()
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rows_add_made(held: *const Held, w: Face, row: Face) {
    let (list, me) = list(held, w);
    list.take_row(me, Control::of(Kind::Row, row));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rows_at(held: *const Held, number: u32) -> Face {
    face(Held::own::<List>(held).row_at(number as usize))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rows_chosen(held: *const Held) -> Face {
    face(Held::own::<List>(held).chosen_row().map(|(w, _)| w))
}
/// Or -1
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rows_number_of(held: *const Held, w: Face) -> u32 {
    number(Held::own::<List>(held).number_of(w))
}

// For `CUIListBoxItem`

#[no_mangle]
pub extern "C" fn xr_rs_row_new(is_link: bool) -> *mut Held {
    let numbers = Numbers { data: null_mut(), tag: u32::MAX };
    Held::new(Kind::Line, Rc::new(Row { is_link, text: RefCell::new(None), numbers: UnsafeCell::new(numbers) }))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_row_build(held: *const Held, w: Face, height: f32) {
    let (row, me) = (Held::own::<Row>(held), Control::of(Kind::Row, w));
    me.set_height(height);
    let text = row.append_text(me, c"", 10.0);
    *row.text.borrow_mut() = Some(text);
}
/// `CUITextWnd`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_row_text(held: *const Held) -> Face {
    Held::own::<Row>(held).text().face()
}
/// They stay where they are.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_row_numbers(held: *const Held) -> *mut Numbers {
    Held::own::<Row>(held).numbers.get()
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_row_append_text(held: *const Held, w: Face, text: *const c_char, width: f32) -> Face {
    Held::own::<Row>(held).append_text(Control::of(Kind::Row, w), said(text), width).face()
}
/// `CUIStatic`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_row_append_picture(held: *const Held, w: Face, width: f32) -> Face {
    Held::own::<Row>(held).append(Control::of(Kind::Row, w), Kind::Static, width).face()
}
