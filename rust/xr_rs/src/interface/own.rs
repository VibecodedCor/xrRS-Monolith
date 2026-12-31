//! Windows that Rust answers for. The control is one of the engine's, but what it does when it is drawn, updated or
//! clicked is asked of an [`Own`] first, as if that were a class derived from the control's.

#![allow(clippy::missing_safety_doc)]

use super::page::{ask, Control, Kind, Owned};
use super::settings::Setting;
use super::shared::Rc;
use super::window_tree::Face;
use crate::math::Vec2;
use core::ffi::c_void;

/// Those of `EUIMessages` that a mouse sends
pub mod mouse {
    pub const LEFT_DOWN: i32 = 0;
    pub const RIGHT_DOWN: i32 = 1;
    pub const MIDDLE_DOWN: i32 = 2;
    pub const LEFT_UP: i32 = 3;
    pub const RIGHT_UP: i32 = 4;
    pub const MIDDLE_UP: i32 = 5;
    pub const MOVE: i32 = 6;
    pub const WHEEL_UP: i32 = 7;
    pub const WHEEL_DOWN: i32 = 8;
    pub const DOUBLE_CLICK: i32 = 9;
}

/// Those that a key sends
pub mod key {
    pub const PRESSED: i32 = 10;
    pub const RELEASED: i32 = 11;
}

/// Not one of `EUIMessages`: a key is still held
const HELD: i32 = -1;

/// Those that buttons send
pub mod button {
    pub const CLICKED: i32 = 17;
    pub const DOWN: i32 = 18;
}

/// Sent by a scroll bar that was moved
pub const SCROLLED: i32 = 31;
/// The same if it lies
pub const SCROLLED_SIDEWAYS: i32 = 32;

/// The left button of the mouse, where others have a key (`MOUSE_1`)
pub const LEFT_BUTTON: i32 = 0xED + 100;
/// `MOUSE_2`
pub const RIGHT_BUTTON: i32 = LEFT_BUTTON + 1;

/// The control as it is without its [`Own`]: what a class calls `inherited`
#[derive(Clone, Copy)]
pub struct Base(Control);

impl Base {
    /// `kind`: of the class that the control's is derived from
    pub(super) fn of(control: Control, kind: Kind) -> Base {
        Base(Control::of(kind, control.face()))
    }
    pub fn control(self) -> Control {
        self.0
    }
    pub fn face(self) -> Face {
        self.0.face()
    }
    pub unsafe fn show(self, shown: bool) {
        (ask().base_show)(self.0.kind(), self.0.face(), shown);
    }
    pub unsafe fn draw(self) {
        (ask().base_draw)(self.0.kind(), self.0.face());
    }
    pub unsafe fn update(self) {
        (ask().base_update)(self.0.kind(), self.0.face());
    }
    pub unsafe fn mouse(self, at: Vec2, action: i32) -> bool {
        (ask().base_mouse)(self.0.kind(), self.0.face(), at.x, at.y, action)
    }
    pub unsafe fn double_click(self) -> bool {
        (ask().base_double_click)(self.0.kind(), self.0.face())
    }
    pub unsafe fn focus(self, received: bool) {
        (ask().base_focus)(self.0.kind(), self.0.face(), received);
    }
    pub unsafe fn hear(self, from: Face, what: i32, data: *mut c_void) {
        (ask().base_hear)(self.0.kind(), self.0.face(), from, what, data);
    }
    pub unsafe fn scroll(self, wheel: i32) {
        (ask().base_scroll)(self.0.kind(), self.0.face(), wheel);
    }
    pub unsafe fn key(self, key: i32, action: i32) -> bool {
        (ask().base_key)(self.0.kind(), self.0.face(), key, action)
    }
    pub unsafe fn held_key(self, key: i32) -> bool {
        self.key(key, HELD)
    }
    pub unsafe fn press(self, button: i32) -> bool {
        (ask().base_press)(self.0.kind(), self.0.face(), button)
    }
    pub unsafe fn enable(self, on: bool) {
        (ask().base_enable)(self.0.kind(), self.0.face(), on);
    }
    pub unsafe fn stretch(self, is_height: bool, length: f32) {
        (ask().base_stretch)(self.0.kind(), self.0.face(), is_height, length);
    }
    pub unsafe fn reset(self) {
        (ask().base_reset)(self.0.kind(), self.0.face());
    }
    /// A button that does not choose its look
    pub unsafe fn update_as_plain_button(self) {
        (ask().base_update)(Kind::PlainButton, self.0.face());
    }
    /// Without what the control does itself
    pub unsafe fn mouse_as_window(self, at: Vec2, action: i32) -> bool {
        (ask().base_mouse)(Kind::Window, self.0.face(), at.x, at.y, action)
    }
    /// What is in the window, without itself
    pub unsafe fn draw_children(self) {
        (ask().base_draw)(Kind::Window, self.0.face());
    }
}

/// Which class of the game a window is for scripts, where its [`Kind`] does not say it
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Plain,
    /// `CUIActorMenu`
    Menu,
    /// `CUIPdaWnd`
    Pda,
    /// `CUIMainIngameWnd`
    Display,
    /// `CUIMessagesWindow`
    Messages,
    /// `CUIMotionIcon`
    Motion,
    /// `CUIHudStatesWnd`
    States,
    /// `CUIBinocularsVision`
    Vision,
    /// `CUIMMShniaga`
    Wheel,
    /// `CUIMapInfo`
    MapInfo,
    /// `CUIMessageBoxEx`
    BoxDialog,
    /// `CUIDialogWndEx`
    Script,
}

/// What a window does. All of it may be called again before it has returned, so nothing may be borrowed while a
/// control or the game is called.
pub trait Own {
    fn what(&self) -> What {
        What::Plain
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
    }
    unsafe fn draw(&self, base: Base) {
        base.draw();
    }
    unsafe fn update(&self, base: Base) {
        base.update();
    }
    /// Returns if it was for this window.
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action)
    }
    /// [`Base::mouse`] asks for it. Returns if that was all that had to be done.
    unsafe fn double_click(&self, base: Base) -> bool {
        base.double_click()
    }
    /// The cursor came or went.
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
    }
    /// Another control tells something, of `EUIMessages`.
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        base.hear(from, what, data);
    }
    /// The wheel was turned: [`mouse::WHEEL_UP`] or [`mouse::WHEEL_DOWN`]
    unsafe fn scroll(&self, base: Base, wheel: i32) {
        base.scroll(wheel);
    }
    /// A key was pressed or let go, `action` of `EUIMessages`. Returns if it was for this window.
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        base.key(key, action)
    }
    /// The mouse was moved that far. Only of a window that has taken it
    unsafe fn moved(&self, _base: Base, _by: Vec2) {}
    /// Every frame as long as it is held
    unsafe fn held_key(&self, base: Base, key: i32) -> bool {
        base.held_key(key)
    }
    /// A button of the mouse, [`LEFT_BUTTON`] or another. [`Base::mouse`] asks for it. Returns if that was all that had to be done.
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        base.press(button)
    }
    unsafe fn enable(&self, base: Base, on: bool) {
        base.enable(on);
    }
    /// Gets another width or height.
    unsafe fn stretch(&self, base: Base, is_height: bool, length: f32) {
        base.stretch(is_height, length);
    }
    /// It has got another size, all at once.
    unsafe fn resized(&self, _base: Base, _size: Vec2) {}
    /// Back to how it was at first
    unsafe fn reset(&self, base: Base) {
        base.reset();
    }
    /// Of a dialog: whether the player stands still while it is open. None: as it is allowed
    fn stops_player(&self) -> Option<bool> {
        None
    }
    /// If it shows a setting of the game
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        None
    }
}

/// `XrRsPageOwn`: what a control holds until it is deleted
pub struct Held(pub(super) Kind, pub(super) Rc<dyn Own>);

/// A control that `own` answers for, in no window yet
pub unsafe fn window(kind: Kind, own: Rc<dyn Own>) -> Owned {
    Owned(Control::of(kind, (ask().make_own)(kind, Held::new(kind, own))))
}

impl Held {
    /// `kind` is that of what it is derived from.
    pub fn new(kind: Kind, own: Rc<dyn Own>) -> *mut Held {
        Box::into_raw(Box::new(Held(kind, own)))
    }
    /// What the control was made with, which has to be a `T`
    pub unsafe fn own<T: Own>(held: *const Held) -> Rc<T> {
        let own = Rc::as_ptr(&(*held).1).cast::<T>();
        Rc::increment_strong_count(own);
        Rc::from_raw(own)
    }
    pub(super) unsafe fn setting(held: *const Held) -> Rc<dyn Setting> {
        (*held).1.clone().setting().expect("this control shows no setting")
    }
}
