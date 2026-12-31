//! `CUIButtonHint`: the text that comes up next to the cursor when it rests on a button or a picture. There is one for buttons and one
//! for pictures, which are made with the main menu.

#![allow(clippy::missing_safety_doc)]

use super::page::{clock, cursor, said, Control, Kind, Layout, Owned};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::math::{Rect, Vec2};
use core::ffi::{c_char, CStr};

/// `XrRsHint`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Button,
    Picture,
}

/// How long the cursor has to rest, in milliseconds
const REST: u32 = 700;
const SCREEN: Rect = Rect::new(0.0, 0.0, 1024.0, 768.0);
/// How far below the cursor a hint goes that fits nowhere else
const BELOW_CURSOR: f32 = 45.0;
/// How much higher the frame is than the text
const BORDER: f32 = 20.0;

struct Hint {
    frame: Owned,
    text: Control,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    /// What the text is about
    owner: Option<Face>,
    /// The owner was drawn, so this is drawn too.
    is_seen: bool,
}

struct Hints(RefCell<[Option<Rc<Hint>>; 2]>);

// SAFETY: a cell is for more than one thread, and the windows are only used by the one that has the interface at that time.
unsafe impl Sync for Hints {}
unsafe impl Send for Hints {}

static HINTS: Hints = Hints(RefCell::new([None, None]));

fn hint(whose: Whose) -> Option<Rc<Hint>> {
    HINTS.0.borrow()[whose as usize].clone()
}

impl Hint {
    unsafe fn new() -> Rc<Hint> {
        let layout = Layout::open(c"hint_item.xml");
        let frame = Owned::from(&layout, c"button_hint", Kind::Frame);
        let text = Control::from(&layout, c"button_hint:description", Kind::Text, frame.0);
        Rc::new(Hint { frame, text, state: RefCell::default() })
    }
    unsafe fn show(&self, owner: Face, words: &CStr) {
        self.state.borrow_mut().owner = Some(owner);
        self.text.named_text(words);
        self.text.grow_to_text();
        self.frame.0.resize(Vec2::new(self.frame.0.size().x, self.text.size().y + BORDER));
        self.text.blink_again();
        self.frame.0.place(place(self.frame.0.size(), cursor()));
    }
    unsafe fn draw(&self) {
        if !self.state.borrow().is_seen {
            return;
        }
        self.text.update();
        self.frame.0.frame_tint(self.text.text_color_now() | 0x00ff_ffff);
        self.frame.0.draw();
        self.state.borrow_mut().is_seen = false;
    }
}

fn is_inside(r: &Rect) -> bool {
    SCREEN.x1 < r.x1 && SCREEN.x2 > r.x2 && SCREEN.y1 < r.y1 && SCREEN.y2 > r.y2
}
/// Above the cursor and to the right of it, if there is room, or else to the left, below, or right below
fn place(size: Vec2, cursor: Vec2) -> Vec2 {
    // The size is taken from the rectangle each time, as in the C++: that rounds it.
    let mut r = Rect::new(0.0, 0.0, size.x, size.y).add(cursor.x, cursor.y);
    r = r.sub(0.0, r.size().y);
    if !is_inside(&r) {
        r = r.sub(r.size().x, 0.0);
    }
    if !is_inside(&r) {
        r = r.add(0.0, r.size().y);
    }
    if !is_inside(&r) {
        r = r.add(r.size().x, BELOW_CURSOR);
    }
    r.lt()
}

/// The cursor is on `owner` since then. No other hint may be there.
pub unsafe fn rest(whose: Whose, owner: Face, words: &CStr, since: u32) {
    let Some(hint) = hint(whose).filter(|_| !words.is_empty()) else { return };
    if hint.state.borrow().owner.is_none() && clock().now > since.wrapping_add(REST) {
        hint.show(owner, words);
    }
}
pub fn leave(whose: Whose, owner: Face) {
    if let Some(hint) = hint(whose) {
        let mut state = hint.state.borrow_mut();
        state.owner = state.owner.filter(|&now| now != owner);
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hints_make() {
    for whose in [Whose::Button, Whose::Picture] {
        let new = Hint::new();
        HINTS.0.borrow_mut()[whose as usize] = Some(new);
    }
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_hints_free() {
    let old = HINTS.0.replace([None, None]);
    drop(old);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hints_draw() {
    for whose in [Whose::Button, Whose::Picture] {
        if let Some(hint) = hint(whose) {
            hint.draw();
        }
    }
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hint_rest(whose: Whose, owner: Face, words: *const c_char, since: u32) {
    rest(whose, owner, said(words), since);
}
#[no_mangle]
pub extern "C" fn xr_rs_hint_leave(whose: Whose, owner: Face) {
    leave(whose, owner);
}
/// Whoever it is about
#[no_mangle]
pub extern "C" fn xr_rs_hint_hide(whose: Whose) {
    if let Some(hint) = hint(whose) {
        hint.state.borrow_mut().owner = None;
    }
}
/// `owner` is drawn.
#[no_mangle]
pub extern "C" fn xr_rs_hint_seen(whose: Whose, owner: Face) {
    if let Some(hint) = hint(whose) {
        let mut state = hint.state.borrow_mut();
        if state.owner == Some(owner) {
            state.is_seen = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_stays_on_the_screen() {
        let size = Vec2::new(100.0, 40.0);
        for (at, to) in [
            ((500.0, 300.0), (500.0, 260.0)),
            ((1000.0, 300.0), (900.0, 260.0)),
            ((1000.0, 20.0), (900.0, 20.0)),
            ((500.0, 20.0), (400.0, 20.0)),
            ((20.0, 20.0), (20.0, 65.0)),
        ] {
            assert_eq!(place(size, Vec2::new(at.0, at.1)), Vec2::new(to.0, to.1));
        }
    }
}
