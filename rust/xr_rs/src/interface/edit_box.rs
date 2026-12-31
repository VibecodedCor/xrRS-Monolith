//! `CUIEditBox`: a field to type in. The line itself, with what keys do to it, is [`Line`]. Scripts know both classes, `CUICustomEdit`
//! too.

#![allow(clippy::missing_safety_doc)]

use super::own::{key, mouse, Base, Held, Own, LEFT_BUTTON, RIGHT_BUTTON};
use super::page::{self, clock, said, Control, Font, Kind};
use super::settings::{Link, Setting};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::line_edit::{Line, Mode, Press};
use crate::math::Vec2;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `WINDOW_KEYBOARD_CAPTURE_LOST`
const KEYS_LOST: i32 = 14;
/// `EDIT_TEXT_COMMIT` and `EDIT_TEXT_CANCEL`
const DONE: i32 = 82;
const CANCELED: i32 = 83;

/// How much can be typed if nobody says it
const ROOM: u32 = 256;

/// Why somebody leaves the field
#[derive(Clone, Copy, PartialEq)]
enum Why {
    Escape,
    Enter,
    Tab,
    /// Somebody else has the keyboard now.
    Lost,
}

/// Keys that do something for the field, by their `DIK_…`. The one for the console must not type anything.
const SPECIAL: [(u32, Option<Why>); 5] =
    [(0x01, Some(Why::Escape)), (0x1c, Some(Why::Enter)), (0x9c, Some(Why::Enter)), (0x29, None), (0x0f, Some(Why::Tab))];

struct State {
    has_focus: bool,
    is_read_only: bool,
    /// What is seen of the text has to be found out anew.
    needs_fit: bool,
    /// Where the cursor is behind the start of what is seen, on the screen
    cursor: f32,
    /// Where the tabulator goes
    next: Option<Face>,
    background: Option<Control>,
    /// Before the options were changed
    before: CString,
}

pub struct EditBox {
    link: Link,
    me: RefCell<Option<Control>>,
    line: RefCell<Line>,
    state: RefCell<State>,
}

impl EditBox {
    fn new() -> EditBox {
        let state =
            State { has_focus: false, is_read_only: false, needs_fit: true, cursor: 0.0, next: None, background: None, before: CString::default() };
        let edit =
            EditBox { link: Link::default(), me: RefCell::default(), line: RefCell::new(Line::new(page::keyboard())), state: RefCell::new(state) };
        edit.start(ROOM, Mode::Text);
        edit
    }
    fn me(&self) -> Control {
        self.me.borrow().expect("it is built at once")
    }
    /// `most`: how many characters, with the 0 at the end
    fn start(&self, most: u32, mode: Mode) {
        {
            let mut line = self.line.borrow_mut();
            line.begin(most, mode);
            line.set_marks(mode == Mode::ReadOnly);
            for (number, (key, _)) in SPECIAL.iter().enumerate() {
                line.give_call(*key, 0, number as u32);
            }
        }
        self.set(b"");
        let mut state = self.state.borrow_mut();
        (state.is_read_only, state.has_focus) = (mode == Mode::ReadOnly, false);
    }
    fn set(&self, text: &[u8]) {
        self.line.borrow_mut().set(text, clock().frame);
    }
    fn text(&self) -> CString {
        self.line.borrow().text().to_owned()
    }

    unsafe fn place(&self, at: Vec2, size: Vec2) {
        let background = self.state.borrow().background;
        if let Some(background) = background {
            background.place(Vec2::ZERO);
            background.resize(size);
        }
        let me = self.me();
        me.place(at);
        me.resize(size);
    }
    /// `CUIFrameLineWnd`
    unsafe fn background(&self) -> Control {
        let me = self.me();
        let known = self.state.borrow().background;
        let line = known.unwrap_or_else(|| {
            let line = Control::new(Kind::Line, me);
            self.state.borrow_mut().background = Some(line);
            line
        });
        line.place(Vec2::ZERO);
        line.resize(me.size());
        line
    }

    /// Takes the keyboard, or only lets go of it.
    unsafe fn type_here(&self, on: bool) {
        let me = self.me();
        if on {
            if let Some(parent) = me.parent() {
                parent.capture_keys(me, true);
            }
        }
        self.state.borrow_mut().has_focus = on;
    }
    unsafe fn leave(&self, why: Why) {
        let has_text = !self.line.borrow().text().is_empty();
        {
            let state = self.state.borrow();
            match why {
                Why::Escape if has_text && state.is_read_only => return,
                Why::Tab if state.next.is_none() => return,
                Why::Lost if !state.has_focus => return,
                _ => {}
            }
        }
        if why == Why::Escape && has_text {
            return self.set(b"");
        }
        self.state.borrow_mut().has_focus = false;
        let me = self.me();
        let parent = me.parent();
        if let Some(parent) = parent.filter(|_| why != Why::Lost) {
            parent.capture_keys(me, false);
        }
        me.tell_target(if why == Why::Escape { CANCELED } else { DONE }, null_mut());
        if why == Why::Tab {
            let next = self.state.borrow().next.map(|next| Control::of(Kind::Edit, next));
            if let (Some(parent), Some(next)) = (parent, next) {
                parent.capture_keys(next, true);
                next.type_here(true);
            }
        }
    }

    unsafe fn press(&self, key: i32) {
        let press = self.line.borrow_mut().press_key(key);
        match press {
            Press::NoKey => return,
            Press::Nothing => {}
            Press::Call(number) => {
                if let Some(why) = SPECIAL[number as usize].1 {
                    self.leave(why);
                }
            }
        }
        self.line.borrow_mut().key_done(key, clock().frame);
    }
    unsafe fn hold(&self, key: i32) {
        if !self.line.borrow_mut().hold(key, clock().frame, page::repeat_after()) {
            return;
        }
        let repeat_time = self.line.borrow_mut().begin_again();
        self.press(key);
        self.line.borrow_mut().end_again(repeat_time);
    }

    /// Shows the end of what is before the cursor, and what fits behind that.
    unsafe fn fit(&self, me: Control, font: Font) {
        let (before, all) = {
            let line = self.line.borrow();
            (line.before_cursor().to_owned(), line.text().to_owned())
        };
        let room = me.size().x;
        let on_screen = |text: &CStr| page::font_width(font, text.as_ptr());
        let width = |text: &CStr| page::from_screen(on_screen(text));
        let count = before.count_bytes();
        let mut from = 0;
        let mut wide = width(&before);
        while wide > room && from < count {
            wide = width(&before.as_c_str()[from..]);
            from += 1;
        }

        let behind = &all.as_bytes()[from..];
        let first = |count: usize| CString::new(&behind[..count.min(behind.len())]).expect("a text has no zero inside");
        let mut fits = 1;
        wide = width(&first(fits));
        while wide < room && fits < behind.len() {
            wide = width(&first(fits));
            fits += 1;
        }
        me.text(&first(fits));
        let left = &before.as_c_str()[from..];
        let cursor = if me.text_is_secret() { on_screen(&CString::new(vec![b'*'; left.count_bytes()]).expect("as above")) } else { on_screen(left) };
        self.state.borrow_mut().cursor = cursor;
    }
}

impl Setting for EditBox {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn load(&self) {
        self.set(self.link.text().to_bytes());
    }
    unsafe fn keep(&self) {
        let now = self.text();
        self.state.borrow_mut().before = now;
    }
    unsafe fn write(&self) {
        self.link.write(self.text().as_bytes());
    }
    unsafe fn put_back(&self) {
        let before = self.state.borrow().before.clone();
        self.set(before.as_bytes());
    }
    unsafe fn is_changed(&self) -> bool {
        self.state.borrow().before.as_c_str() != self.line.borrow().text()
    }
}

impl Own for EditBox {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        self.state.borrow_mut().needs_fit = true;
        base.show(shown);
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        base.enable(on);
        if !on {
            base.control().tell_target(KEYS_LOST, null_mut());
        }
    }
    unsafe fn update(&self, base: Base) {
        let clock = clock();
        self.line.borrow_mut().go_on(clock.real, clock.frame, page::repeat_after());
        base.update();
    }
    unsafe fn draw(&self, base: Base) {
        let me = base.control();
        let font = me.text_font_now();
        if self.line.borrow().has_changed() || self.state.borrow().needs_fit {
            self.fit(me, font);
            self.state.borrow_mut().needs_fit = false;
        }
        base.draw();
        let (has_focus, cursor) = {
            let state = self.state.borrow();
            (state.has_focus, state.cursor)
        };
        if has_focus {
            let corner = me.face().on_screen().lt();
            let at = page::to_screen(me.text_starts(Vec2::new(corner.x + 0.0, corner.y + 2.0)));
            page::write(font, Vec2::new(at.x + cursor, at.y), c"_");
        }
        page::flush(font);
    }
    unsafe fn mouse(&self, _: Base, _: Vec2, action: i32) -> bool {
        if matches!(action, mouse::LEFT_DOWN | mouse::DOUBLE_CLICK) && !self.state.borrow().has_focus {
            self.type_here(true);
        }
        false
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        if !self.state.borrow().has_focus {
            return false;
        }
        // A click somewhere else, which others get too
        if matches!(key, LEFT_BUTTON | RIGHT_BUTTON) && !base.face().is_under_cursor() {
            self.leave(Why::Enter);
            return false;
        }
        match action {
            key::PRESSED => self.press(key),
            key::RELEASED => self.line.borrow_mut().release(clock().frame),
            _ => return false,
        }
        true
    }
    unsafe fn held_key(&self, _: Base, key: i32) -> bool {
        let has_focus = self.state.borrow().has_focus;
        if has_focus {
            self.hold(key);
        }
        has_focus
    }
    unsafe fn hear(&self, _: Base, _: Face, what: i32, _: *mut c_void) {
        if what == KEYS_LOST {
            self.leave(Why::Lost);
        }
    }
}

unsafe fn edit(held: *const Held) -> Rc<EditBox> {
    Held::own(held)
}

#[no_mangle]
pub extern "C" fn xr_rs_edit_new() -> *mut Held {
    Held::new(Kind::Static, Rc::new(EditBox::new()))
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_edit_build(held: *const Held, w: Face) {
    *edit(held).me.borrow_mut() = Some(Control::of(Kind::Static, w));
}
/// Empty again
#[no_mangle]
pub unsafe extern "C" fn xr_rs_edit_start(held: *const Held, most: u32, mode: Mode) {
    edit(held).start(most, mode);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_edit_place(held: *const Held, at: &Vec2, size: &Vec2) {
    edit(held).place(*at, *size);
}
/// `CUIFrameLineWnd`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_edit_background(held: *const Held) -> Face {
    edit(held).background().face()
}
/// It stays where it is until the field starts again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_edit_text(held: *const Held) -> *const c_char {
    let edit = edit(held);
    let text = edit.line.borrow().text().as_ptr();
    text
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_edit_set_text(held: *const Held, text: *const c_char) {
    let text = said(text).to_owned(); // it may be its own
    edit(held).set(text.as_bytes());
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_edit_type_here(held: *const Held, on: bool) {
    edit(held).type_here(on);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_edit_set_next(held: *const Held, next: Face) {
    edit(held).state.borrow_mut().next = (!next.is_none()).then_some(next);
}
