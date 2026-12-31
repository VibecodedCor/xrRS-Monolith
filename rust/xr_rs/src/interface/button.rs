//! `CUIButton`, and `CUI3tButton`, which looks different when it is pressed, off, or under the cursor. Scripts know both and derive
//! classes from the second.

#![allow(clippy::missing_safety_doc)]

use super::hints::{self, Whose};
use super::looks::LooksWindow;
use super::own::{button, key, mouse, Base, Held, Own};
use super::page::{button_sound, is_button_held, said, Control, Kind, Look};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::key_bindings;
use crate::math::Vec2;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `CUIButton::E_BUTTON_STATE`
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    Not,
    Down,
    /// Pressed, but the cursor has left it.
    Left,
}

/// `CUI3tButton::EFrameMode`: what its pictures are
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Back {
    #[default]
    Picture,
    Line,
    Frame,
}

impl Back {
    /// As in a layout file
    pub fn numbered(number: i32) -> Back {
        match number {
            1 => Back::Line,
            2 => Back::Frame,
            _ => Back::Picture,
        }
    }
}

/// What only a `CUI3tButton` has
pub struct Front {
    kind: Back,
    /// The line stands, as far as the layout file gives it pictures of its own.
    stands: bool,
    /// For each [`Back`]. The first one is seen.
    backs: [Option<Rc<LooksWindow>>; 3],
    /// Of the text, for each [`Look`]. `None`: as an enabled one
    colors: [Option<u32>; 4],
}

impl Default for Front {
    fn default() -> Self {
        Front { kind: Back::Picture, stands: false, backs: [None, None, None], colors: [Some(0xffff_ffff), Some(0xffaa_aaaa), None, None] }
    }
}

struct State {
    press: Press,
    /// Stays down until another one is chosen: a tab, which has the mouse for itself.
    is_switch: bool,
    /// Two keys, and two actions. -1: none
    keys: [i32; 4],
    hint: CString,
}

pub struct Button {
    me: RefCell<Option<Control>>,
    state: RefCell<State>,
    front: Option<RefCell<Front>>,
}

pub const LOOKS: [Look; 4] = [Look::Enabled, Look::Disabled, Look::Highlighted, Look::Touched];

/// What the name of a picture ends with for a look
pub fn letter(look: Look) -> &'static [u8] {
    match look {
        Look::Enabled => b"_e",
        Look::Disabled => b"_d",
        Look::Highlighted => b"_h",
        Look::Touched => b"_t",
    }
}
pub fn picture_of(name: &CStr, look: Look) -> CString {
    CString::new([name.to_bytes(), letter(look)].concat()).expect("a name has no zero inside")
}

impl Button {
    fn new(has_looks: bool) -> Button {
        let state = State { press: Press::Not, is_switch: false, keys: [0, 0, -1, -1], hint: CString::default() };
        Button { me: RefCell::default(), state: RefCell::new(state), front: has_looks.then(RefCell::default) }
    }
    pub fn me(&self) -> Control {
        self.me.borrow().expect("it is built at once")
    }
    fn front(&self) -> &RefCell<Front> {
        self.front.as_ref().expect("a button without looks")
    }
    pub fn press(&self) -> Press {
        self.state.borrow().press
    }
    pub fn set_press(&self, press: Press) {
        self.state.borrow_mut().press = press;
    }
    pub fn stay_down(&self, on: bool) {
        self.state.borrow_mut().is_switch = on;
    }
    pub fn has_key(&self, key: i32) -> bool {
        let keys = self.state.borrow().keys;
        keys[..2].contains(&key) || keys[2..].iter().any(|&action| action != -1 && key_bindings::has(action as u32, key))
    }

    // ---- looks ----

    pub fn back(&self) -> Option<Rc<LooksWindow>> {
        self.front().borrow().backs.iter().flatten().next().cloned()
    }
    /// The picture of a look, if they are pictures: `CUIStatic`
    pub fn picture_in(&self, look: Look) -> Option<Control> {
        let back = self.front().borrow().backs[Back::Picture as usize].clone()?;
        back.1.of(look)
    }
    pub unsafe fn init(&self, at: Vec2, size: Vec2) {
        let kind = self.front().borrow().kind;
        let known = self.front().borrow().backs[kind as usize].clone();
        let me = self.me();
        let back = match known {
            Some(back) => back,
            None => {
                let back = Rc::new(LooksWindow::new([Kind::Static, Kind::Line, Kind::Frame][kind as usize]));
                back.0.belongs_to_parent();
                // The button draws it itself, below all else that is in it. A frame is drawn once more with the rest.
                if kind != Back::Frame {
                    back.0.face().set_custom_draw(true);
                }
                me.attach(back.0);
                self.front().borrow_mut().backs[kind as usize] = Some(back.clone());
                back
            }
        };
        back.0.place(Vec2::ZERO);
        back.0.resize(size);
        me.place(at);
        me.resize(size);
    }
    /// The name goes without the letter of the look.
    pub unsafe fn picture(&self, name: &CStr) {
        if let Some(back) = self.back() {
            for look in [Look::Enabled, Look::Disabled, Look::Touched, Look::Highlighted] {
                back.picture(look, &picture_of(name, look), false);
            }
        }
        self.me().show_picture(true);
    }
    /// How it looks now
    pub unsafe fn look(&self) -> Look {
        let face = self.me().face();
        if !face.is_enabled() {
            Look::Disabled
        } else if self.press() == Press::Down {
            Look::Touched
        } else if face.is_under_cursor() {
            Look::Highlighted
        } else {
            Look::Enabled
        }
    }
    pub fn color(&self, look: Look) -> u32 {
        let colors = self.front().borrow().colors;
        colors[look as usize].or(colors[0]).expect("an enabled button has a color")
    }
    pub fn colors(&self) -> [Option<u32>; 4] {
        self.front().borrow().colors
    }
    pub fn set_colors(&self, colors: [Option<u32>; 4]) {
        self.front().borrow_mut().colors = colors;
    }
    pub fn set_color(&self, look: Look, color: u32) {
        self.front().borrow_mut().colors[look as usize] = Some(color);
    }

    // ---- what it does ----

    pub unsafe fn click(&self) {
        let me = self.me();
        me.tell_target(button::CLICKED, null_mut());
        if self.front.is_some() {
            button_sound(me, true);
        }
    }
    unsafe fn update_plain(&self, base: Base) {
        base.update();
        let face = base.face();
        if face.is_under_cursor() {
            let hint = self.state.borrow().hint.clone();
            hints::rest(Whose::Button, face, &hint, face.focus_time());
        }
    }
}

impl Own for Button {
    unsafe fn update(&self, base: Base) {
        self.update_plain(base);
        if self.front.is_none() {
            return;
        }
        let look = self.look();
        let me = self.me();
        if me.has_picture() {
            if let Some(back) = self.back() {
                back.1.show(look);
            }
        }
        me.text_color(self.color(look));
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        base.enable(on);
        if !on {
            base.face().set_under_cursor(false);
        }
    }
    unsafe fn reset(&self, base: Base) {
        base.face().set_under_cursor(false);
        base.reset();
    }
    unsafe fn stretch(&self, base: Base, is_height: bool, length: f32) {
        base.stretch(is_height, length);
        if self.front.is_some() {
            if let Some(back) = self.back() {
                back.1.stretch(is_height, length);
            }
        }
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if base.mouse(at, action) {
            return true;
        }
        let is_here = || base.face().is_under_cursor();
        match (self.press(), action) {
            (Press::Not, mouse::LEFT_DOWN | mouse::DOUBLE_CLICK) => {
                self.set_press(Press::Down);
                self.me().tell_target(button::DOWN, null_mut());
                return true;
            }
            (Press::Down, mouse::LEFT_UP) => {
                if is_here() {
                    self.click();
                }
                self.set_press(Press::Not);
            }
            (Press::Down, mouse::MOVE) if !is_here() => self.set_press(Press::Left),
            (Press::Left, mouse::MOVE) if is_here() => self.set_press(Press::Down),
            (Press::Left, mouse::LEFT_UP) => self.set_press(Press::Not),
            _ => {}
        }
        false
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        if received {
            if self.front.is_some() {
                button_sound(self.me(), false);
            }
            return;
        }
        if self.press() == Press::Down && is_button_held() && !self.state.borrow().is_switch {
            self.set_press(Press::Not);
        }
        hints::leave(Whose::Button, base.face());
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        if action == key::PRESSED && self.has_key(key) {
            self.click();
            return true;
        }
        base.key(key, action)
    }
}

unsafe fn own(held: *const Held) -> Rc<Button> {
    Held::own(held)
}

#[no_mangle]
pub extern "C" fn xr_rs_button_new(has_looks: bool) -> *mut Held {
    Held::new(Kind::Static, Rc::new(Button::new(has_looks)))
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_build(held: *const Held, w: Face) {
    *own(held).me.borrow_mut() = Some(Control::of(Kind::Static, w));
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_press(held: *const Held) -> Press {
    own(held).press()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_set_press(held: *const Held, press: Press) {
    own(held).set_press(press);
}
/// `which`: below 2 it is a key, else an action.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_set_key(held: *const Held, which: u32, key: i32) {
    own(held).state.borrow_mut().keys[which as usize] = i32::from(key as i16);
}
/// Null: none
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_set_hint(held: *const Held, text: *const c_char) {
    own(held).state.borrow_mut().hint = said(text).to_owned();
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_set_back(held: *const Held, kind: Back, stands: bool) {
    let own = own(held);
    let mut front = own.front().borrow_mut();
    (front.kind, front.stands) = (kind, stands);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_init(held: *const Held, at: &Vec2, size: &Vec2) {
    own(held).init(*at, *size);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_picture(held: *const Held, name: *const c_char) {
    own(held).picture(said(name));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_picture_for(held: *const Held, look: Look, name: *const c_char) {
    let own = own(held);
    let stands = own.front().borrow().stands;
    if let Some(back) = own.back() {
        back.picture(look, said(name), stands);
    }
}
/// `CUIStatic`, or null
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_picture_in(held: *const Held, look: Look) -> Face {
    own(held).picture_in(look).map_or(Face::NONE, Control::face)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_move_pictures(held: *const Held, by: &Vec2) {
    let back = own(held).front().borrow().backs[Back::Picture as usize].clone();
    if let Some(back) = back {
        back.1.move_pictures(*by);
    }
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_set_color(held: *const Held, look: Look, color: u32) {
    own(held).set_color(look, color);
}
/// If its pictures are pictures
#[no_mangle]
pub unsafe extern "C" fn xr_rs_button_show_look(held: *const Held, look: Look) {
    let back = own(held).front().borrow().backs[Back::Picture as usize].clone();
    if let Some(back) = back {
        back.1.show(look);
    }
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_draw_picture(held: *const Held) {
    let own = own(held);
    let Some(back) = own.back() else { return };
    if own.front().borrow().backs[Back::Picture as usize].is_some() {
        back.1.stretch_pictures();
    }
    back.0.draw();
}
/// Without choosing how it looks
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_button_update_plain(held: *const Held, w: Face) {
    own(held).update_plain(Base::of(Control::of(Kind::Static, w), Kind::Static));
}
