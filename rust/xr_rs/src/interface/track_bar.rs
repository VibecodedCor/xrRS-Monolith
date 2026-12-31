//! `CUITrackBar`: a slider for a number, which scripts know

#![allow(clippy::missing_safety_doc)]

use super::controls::{bar_fit, bar_middle, bar_slider, bar_value, bar_wheel, is_changed, Value};
use super::looks::Looks;
use super::own::{button, mouse, Base, Held, Own};
use super::page::{is_button_held, narrow, picture_dimensions, Control, Kind, Look};
use super::settings::{changed, Link, Setting};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::math::scalar::i_floor;
use crate::math::Vec2;
use core::ffi::CStr;
use core::ptr::null_mut;

#[derive(Clone, Copy)]
struct State {
    value: Value,
    /// For an undo
    before: u32,
    /// The most is to the left.
    is_inverted: bool,
    /// The mouse was pressed on it.
    is_dragged: bool,
}

struct Parts {
    me: Control,
    /// It looks the same in all.
    back: Looks,
    slider: Control,
}

pub struct TrackBar {
    link: Link,
    parts: RefCell<Option<Rc<Parts>>>,
    state: RefCell<State>,
}

impl TrackBar {
    fn new() -> Rc<TrackBar> {
        let bits = f32::to_bits;
        let value = Value { is_float: 1, now: bits(0.0), most: bits(1.0), least: bits(0.0), step: bits(0.01) };
        let state = State { value, before: 0, is_inverted: false, is_dragged: false };
        Rc::new(TrackBar { link: Link::default(), parts: RefCell::default(), state: RefCell::new(state) })
    }
    unsafe fn build(&self, me: Control) {
        *self.parts.borrow_mut() = Some(Rc::new(Parts { me, back: Looks::new(Kind::Line), slider: Control::new(Kind::Button, me) }));
    }
    fn parts(&self) -> Rc<Parts> {
        self.parts.borrow().clone().expect("a slider is built at once")
    }
    fn state(&self) -> State {
        *self.state.borrow()
    }
    unsafe fn init(&self, at: Vec2, size: Vec2) {
        let parts = self.parts();
        let Parts { me, slider, back } = &*parts;
        me.place(at);
        me.resize(size);
        for look in [Look::Enabled, Look::Disabled] {
            back.picture(*me, look, c"ui_inGame2_opt_slider_bar", false);
        }
        let knob = picture_dimensions(c"ui_inGame2_opt_slider_box_e");
        slider.button_init(Vec2::ZERO, Vec2::new(knob.x * narrow(), knob.y));
        slider.button_picture(c"ui_inGame2_opt_slider_box");
    }

    fn set(&self, now: u32) {
        self.state.borrow_mut().value.now = now;
    }
    /// The slider goes to where the value is.
    unsafe fn place_slider(&self) {
        let (parts, state) = (self.parts(), self.state());
        let x = bar_slider(&state.value, state.is_inverted, parts.slider.size().x, parts.me.size().x);
        parts.slider.place(Vec2::new(x, parts.slider.pos().y));
    }
    unsafe fn tell(&self) {
        self.parts().me.tell_target(button::CLICKED, null_mut());
    }
    unsafe fn follow_mouse(&self) {
        let (parts, state) = (self.parts(), self.state());
        let now = bar_value(&state.value, state.is_inverted, parts.me.face().mouse_at().x, parts.slider.size().x, parts.me.size().x);
        self.set(now);
        if is_changed(state.value.is_float != 0, state.value.now, now) {
            self.tell();
        }
        self.place_slider();
        changed(self);
    }
    unsafe fn set_bounds(&self, least: u32, most: u32, is_float: bool) {
        let fit = {
            let value = &mut self.state.borrow_mut().value;
            (value.least, value.most) = (least, most);
            bar_fit(&Value { is_float: is_float.into(), ..*value })
        };
        if let Some(now) = fit {
            self.set(now);
            changed(self);
        }
    }
}

impl Setting for TrackBar {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn load(&self) {
        let value = self.state().value;
        let [now, least, most] = if value.is_float != 0 {
            self.link.float().map(f32::to_bits)
        } else {
            self.link.whole().map(|v| v as u32)
        };
        self.state.borrow_mut().value = Value { now, least, most, ..value };
        self.place_slider();
    }
    unsafe fn keep(&self) {
        let mut state = self.state.borrow_mut();
        state.before = state.value.now;
    }
    unsafe fn write(&self) {
        let value = self.state().value;
        let text = if value.is_float != 0 { format!("{:.6}", f64::from(f32::from_bits(value.now))) } else { (value.now as i32).to_string() };
        self.link.write(text.as_bytes());
    }
    unsafe fn put_back(&self) {
        self.set(self.state().before);
        self.place_slider();
    }
    unsafe fn is_changed(&self) -> bool {
        let state = self.state();
        is_changed(state.value.is_float != 0, state.before, state.value.now)
    }
    unsafe fn hear(&self, message: &CStr) {
        if message == c"set_default_value" {
            self.set(bar_middle(&self.state().value));
            self.place_slider();
        }
    }
}

impl Own for TrackBar {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn draw(&self, _: Base) {
        let parts = self.parts();
        parts.back.draw();
        parts.slider.draw();
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        if self.state().is_dragged && !is_button_held() {
            self.state.borrow_mut().is_dragged = false;
        }
    }
    /// Its own size stays, only that of its pictures changes.
    unsafe fn stretch(&self, _: Base, is_height: bool, length: f32) {
        self.parts().back.stretch(is_height, length);
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        base.enable(on);
        self.parts().slider.enable(on);
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action);
        let is_here = base.face().is_under_cursor();
        match action {
            mouse::MOVE if is_here && self.state().is_dragged && is_button_held() => self.follow_mouse(),
            mouse::LEFT_DOWN => {
                self.state.borrow_mut().is_dragged = is_here;
                if is_here {
                    self.follow_mouse();
                }
            }
            mouse::LEFT_UP => self.state.borrow_mut().is_dragged = false,
            mouse::WHEEL_UP | mouse::WHEEL_DOWN => {
                let state = self.state();
                self.set(bar_wheel(&state.value, state.is_inverted, action == mouse::WHEEL_UP));
                self.tell();
                self.place_slider();
                changed(self);
            }
            _ => {}
        }
        true
    }
}

// For `CUITrackBar`

unsafe fn own(held: *const Held) -> Rc<TrackBar> {
    Held::own(held)
}

#[no_mangle]
pub extern "C" fn xr_rs_track_bar_new() -> *mut Held {
    Held::new(Kind::Window, TrackBar::new())
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_build(held: *const Held, w: Face) {
    own(held).build(Control::of(Kind::Window, w));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_init(held: *const Held, at: &Vec2, size: &Vec2, is_float: bool) {
    let bar = own(held);
    bar.init(*at, *size);
    bar.state.borrow_mut().value.is_float = is_float.into();
}
/// Rounded down if the bar is not for floats
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_set_step(held: *const Held, step: f32) {
    let bar = own(held);
    let value = &mut bar.state.borrow_mut().value;
    value.step = if value.is_float != 0 { step.to_bits() } else { i_floor(step) as u32 };
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_invert(held: *const Held, on: bool) {
    own(held).state.borrow_mut().is_inverted = on;
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_is_inverted(held: *const Held) -> bool {
    own(held).state().is_inverted
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_whole(held: *const Held) -> i32 {
    own(held).state().value.now as i32
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_float(held: *const Held) -> f32 {
    f32::from_bits(own(held).state().value.now)
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_set_whole(held: *const Held, now: i32) {
    let bar = own(held);
    bar.set(now as u32);
    bar.place_slider();
}
/// A bar for whole numbers has always taken a float here and shown nonsense.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_set_float(held: *const Held, now: f32) {
    let bar = own(held);
    let now = if bar.state().value.is_float != 0 { now } else { i_floor(now) as f32 };
    bar.set(now.to_bits());
    bar.place_slider();
}
/// To the most or the least. The slider stays where it is.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_track_bar_check(held: *const Held, on: bool) {
    let bar = own(held);
    let value = &mut bar.state.borrow_mut().value;
    value.now = if on { value.most } else { value.least };
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_set_whole_bounds(held: *const Held, least: i32, most: i32) {
    own(held).set_bounds(least as u32, most as u32, false);
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_track_bar_set_float_bounds(held: *const Held, least: f32, most: f32) {
    own(held).set_bounds(least.to_bits(), most.to_bits(), true);
}
