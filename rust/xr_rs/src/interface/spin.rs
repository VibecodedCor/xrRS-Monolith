//! `CUISpinNum`, `CUISpinFlt` and `CUISpinText`: a number or one of some names, with a button up and one down. Scripts know them.

#![allow(clippy::missing_safety_doc)]

use super::controls::{hold, is_changed, spin, spin_can, Hold, Value};
use super::own::{button, Base, Held, Own};
use super::page::{clock, small_font, translated, Control, Kind, Name, Owned};
use super::settings::{Link, Setting};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::math::Vec2;
use core::ffi::c_void;
use core::ptr::null_mut;
use std::ffi::CString;

const HEIGHT: f32 = 20.0;
const BUTTON: Vec2 = Vec2::new(11.0, 8.0);

/// `XrRsSpinKind`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    Whole,
    Float,
    /// One of the names that the setting can have
    Names,
}

struct State {
    /// For names the place in the list, or -1
    value: Value,
    /// For an undo
    before: u32,
    /// What the console calls it, and what the player sees. They come again with each load.
    names: Vec<(CString, CString)>,
    hold: Hold,
    color: u32,
    color_off: u32,
}

struct Parts {
    me: Control,
    frame: Control,
    /// Up and down
    buttons: [Control; 2],
    /// Not in the window: it is drawn after everything in it, a little to the right.
    text: Owned,
}

pub struct Spin {
    shows: Shows,
    link: Link,
    parts: RefCell<Option<Rc<Parts>>>,
    state: RefCell<State>,
}

impl Spin {
    fn new(shows: Shows) -> Rc<Spin> {
        let value = match shows {
            Shows::Whole => Value { is_float: 0, now: 0, most: 100, least: 0, step: 1 },
            Shows::Float => Value { is_float: 1, now: 0, most: 100f32.to_bits(), least: 0, step: 0.1f32.to_bits() },
            Shows::Names => Value { is_float: 0, now: 0, most: u32::MAX, least: 0, step: 1 },
        };
        let hold = Hold { last: 0, delay: 500, force: 0 };
        let state = State { value, before: 0, names: Vec::new(), hold, color: 0xffeb_dbb9, color_off: 0xff64_6464 };
        Rc::new(Spin { shows, link: Link::default(), parts: RefCell::default(), state: RefCell::new(state) })
    }
    unsafe fn build(&self, me: Control) {
        let frame = Control::new(Kind::Line, me);
        let buttons = [(); 2].map(|()| Control::new(Kind::Button, me));
        let text = Owned::new(Kind::Text);
        text.0.text_in_middle();
        text.0.text_font(small_font());
        text.0.text_color(self.state.borrow().color);
        *self.parts.borrow_mut() = Some(Rc::new(Parts { me, frame, buttons, text }));
    }
    fn parts(&self) -> Rc<Parts> {
        self.parts.borrow().clone().expect("it is built at once")
    }
    unsafe fn init(&self, at: Vec2, width: f32) {
        let parts = self.parts();
        let size = Vec2::new(width, HEIGHT);
        parts.me.place(at);
        parts.me.resize(size);
        parts.frame.place(Vec2::ZERO);
        parts.frame.resize(size);
        parts.frame.frame_picture(c"ui_inGame2_spin_box");
        let looks = [(1.0, c"ui_inGame2_spin_box_button_top"), (BUTTON.y + 2.0, c"ui_inGame2_spin_box_button_bottom")];
        for (button, (y, picture)) in parts.buttons.iter().zip(looks) {
            button.button_init(Vec2::new(width - BUTTON.x - 2.0, y), BUTTON);
            button.button_picture(picture);
        }
        parts.text.0.resize(Vec2::new(width - BUTTON.x - 10.0, HEIGHT));
        if self.shows != Shows::Names {
            self.show_value();
        }
    }

    unsafe fn show_value(&self) {
        let shown = {
            let state = self.state.borrow();
            let now = state.value.now;
            match self.shows {
                Shows::Whole => CString::new((now as i32).to_string()),
                Shows::Float => CString::new(format!("{:.1}", f64::from(f32::from_bits(now)))),
                Shows::Names => Ok(state.names.get(now as usize).expect("a setting of names has one").1.clone()),
            }
        };
        self.parts().text.0.text(&shown.expect("numbers have no zero byte"));
    }
    fn can(&self) -> [bool; 2] {
        spin_can(&self.state.borrow().value)
    }
    unsafe fn step(&self, is_up: bool) {
        if self.shows == Shows::Names && !self.can()[usize::from(!is_up)] {
            return; // perhaps there are no names yet
        }
        {
            let value = &mut self.state.borrow_mut().value;
            value.now = spin(value, is_up);
        }
        self.show_value();
    }
    fn set_most(&self) {
        let mut state = self.state.borrow_mut();
        state.value.most = (state.names.len() as u32).wrapping_sub(1);
    }
}

impl Setting for Spin {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn load(&self) {
        let value = self.state.borrow().value;
        let [now, least, most] = match self.shows {
            Shows::Whole => self.link.whole().map(|v| v as u32),
            Shows::Float => self.link.float().map(f32::to_bits),
            Shows::Names => {
                let new: Vec<_> =
                    self.link.tokens().into_iter().map(|(name, _)| (translated(&name).to_owned(), name)).map(|(shown, name)| (name, shown)).collect();
                self.state.borrow_mut().names.extend(new);
                self.set_most();
                let name = self.link.text();
                let state = self.state.borrow();
                [state.names.iter().position(|(n, _)| *n == name).map_or(value.now, |i| i as u32), 0, state.value.most]
            }
        };
        self.state.borrow_mut().value = Value { now, least, most, ..value };
        self.show_value();
    }
    unsafe fn keep(&self) {
        let mut state = self.state.borrow_mut();
        state.before = state.value.now;
    }
    unsafe fn write(&self) {
        let text = {
            let state = self.state.borrow();
            let now = state.value.now;
            match self.shows {
                Shows::Whole => (now as i32).to_string().into_bytes(),
                Shows::Float => format!("{:.6}", f64::from(f32::from_bits(now))).into_bytes(),
                Shows::Names => state.names.get(now as usize).expect("a setting of names has one").0.to_bytes().to_vec(),
            }
        };
        self.link.write(&text);
    }
    unsafe fn put_back(&self) {
        {
            let mut state = self.state.borrow_mut();
            state.value.now = state.before;
        }
        self.show_value();
    }
    unsafe fn is_changed(&self) -> bool {
        let state = self.state.borrow();
        is_changed(self.shows == Shows::Float, state.value.now, state.before)
    }
}

impl Own for Spin {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, _: *mut c_void) {
        if what != button::CLICKED {
            return;
        }
        if let Some(i) = self.parts().buttons.iter().position(|b| b.face() == from) {
            self.step(i == 0);
            base.control().tell_target(button::CLICKED, null_mut());
        }
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        base.enable(on);
        let (parts, state) = (self.parts(), self.state.borrow());
        let color = if on { state.color_off } else { state.color }; // the wrong way round until the next update
        drop(state);
        parts.buttons.iter().rev().for_each(|b| b.enable(on));
        parts.text.0.text_color(color);
    }
    unsafe fn draw(&self, base: Base) {
        base.draw();
        let (text, at) = (self.parts().text.0, base.face().on_screen());
        text.place(Vec2::new(at.x1 + 3.0, at.y1));
        text.draw();
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        let parts = self.parts();
        for b in &parts.buttons {
            if !b.face().is_under_cursor() {
                b.press(false);
            }
        }
        let held = parts.buttons.iter().position(|b| b.is_pressed());
        let steps = hold(&mut self.state.borrow_mut().hold, clock().real, held.is_some());
        if self.shows != Shows::Names {
            for _ in 0..steps {
                self.step(held == Some(0));
            }
        }
        let is_on = base.face().is_enabled();
        for (b, can) in parts.buttons.iter().zip(self.can()) {
            b.enable(is_on && can);
        }
        let color = {
            let state = self.state.borrow();
            if is_on {
                state.color
            } else {
                state.color_off
            }
        };
        parts.text.0.text_color(color);
    }
}

// For `CUICustomSpin`

#[no_mangle]
pub extern "C" fn xr_rs_spin_new(shows: Shows) -> *mut Held {
    Held::new(Kind::Window, Spin::new(shows))
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_spin_build(held: *const Held, w: Face) {
    Held::own::<Spin>(held).build(Control::of(Kind::Window, w));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_spin_init(held: *const Held, at: &Vec2, width: f32) {
    Held::own::<Spin>(held).init(*at, width);
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_spin_text(held: *const Held) -> Name {
    Held::own::<Spin>(held).parts().text.0.words()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_spin_color(held: *const Held, color: u32, is_on: bool) {
    let own = Held::own::<Spin>(held);
    let mut state = own.state.borrow_mut();
    *(if is_on { &mut state.color } else { &mut state.color_off }) = color;
}
