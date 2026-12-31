//! `CUICheckButton`: a button that stays down until it is clicked again. Scripts know it. And `CUIEditKeyBind`: a field in which a key
//! is bound to an action

#![allow(clippy::missing_safety_doc)]

use super::controls::{key_command, key_message, key_taken_by};
use super::own::{button, window, Base, Held, Own, LEFT_BUTTON};
use super::page::{cut_text, is_button_held, small_font, Control, Kind, Look};
use super::settings::{connect, execute, tell_group, Link, Setting};
use super::shared::{Rc, RefCell};
use super::window_tree::Face;
use crate::key_bindings::{self, Action, Key};
use crate::math::Vec2;
use core::ffi::CStr;
use core::ptr::null_mut;

#[derive(Default)]
struct Check {
    before: bool,
    /// A script says how it looks.
    look: Option<Look>,
    /// Is only enabled while this is checked.
    follower: Option<Face>,
}

#[derive(Default)]
pub struct CheckBox {
    link: Link,
    me: RefCell<Option<Control>>,
    state: RefCell<Check>,
}

impl CheckBox {
    fn me(&self) -> Control {
        self.me.borrow().expect("it is built at once")
    }
}

impl Setting for CheckBox {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn load(&self) {
        self.me().press(self.link.is_on());
    }
    unsafe fn keep(&self) {
        let now = self.me().is_pressed();
        self.state.borrow_mut().before = now;
    }
    unsafe fn write(&self) {
        self.link.write(if self.me().is_pressed() { b"1" } else { b"0" });
    }
    unsafe fn put_back(&self) {
        self.me().press(self.state.borrow().before);
    }
    unsafe fn is_changed(&self) -> bool {
        self.state.borrow().before != self.me().is_pressed()
    }
}

impl Own for CheckBox {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn update(&self, base: Base) {
        let look = self.state.borrow().look;
        match look {
            Some(look) => {
                base.update_as_plain_button();
                self.me().button_look(look);
            }
            None => base.update(),
        }
        let follower = self.state.borrow().follower;
        if let Some(follower) = follower {
            Control::of(Kind::Window, follower).enable(self.me().is_pressed());
        }
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        if received || !(self.me().is_pressed() && is_button_held()) {
            base.focus(received);
        }
    }
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        let me = base.control();
        if button == LEFT_BUTTON {
            // One that the cursor left while it was going down is not up.
            me.press(me.is_released());
        }
        me.tell_target(button::CLICKED, null_mut());
        true
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse_as_window(at, action)
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_check_new() -> *mut Held {
    Held::new(Kind::Button, Rc::new(CheckBox::default()))
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_check_build(held: *const Held, w: Face) {
    *Held::own::<CheckBox>(held).me.borrow_mut() = Some(Control::of(Kind::Button, w));
}
/// -1: as it is
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_check_set_look(held: *const Held, look: i32) {
    let own = Held::own::<CheckBox>(held);
    let look = match look {
        -1 => None,
        0 => Some(Look::Enabled),
        1 => Some(Look::Disabled),
        2 => Some(Look::Highlighted),
        3 => Some(Look::Touched),
        _ => return,
    };
    own.state.borrow_mut().look = look;
    if let Some(look) = look {
        own.me().button_look(look);
    }
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_check_set_follower(held: *const Held, w: Face) {
    Held::own::<CheckBox>(held).state.borrow_mut().follower = (!w.is_none()).then_some(w);
}

// ---- keys ----

/// The group of all such fields
const GROUP: &CStr = c"key_binding";

#[derive(Default)]
struct Keys {
    action: Option<&'static Action>,
    now: Option<&'static Key>,
    before: Option<&'static Key>,
    /// The next key is for this field.
    listens: bool,
}

struct KeyBox {
    /// Not the second key of the action
    is_first: bool,
    link: Link,
    parts: RefCell<Option<(Control, Control)>>,
    state: RefCell<Keys>,
}

impl KeyBox {
    fn parts(&self) -> (Control, Control) {
        self.parts.borrow().expect("it is built at once")
    }
    unsafe fn init(&self, me: Control, at: Vec2, size: Vec2) {
        me.place(at);
        me.resize(size);
        me.frame_lies(true);
        me.frame_picture(c"ui_listline2");
        let text = Control::new(Kind::Text, me);
        text.place(Vec2::ZERO);
        text.resize(size);
        text.text_font(small_font());
        *self.parts.borrow_mut() = Some((me, text));
        self.listen(false);
    }
    unsafe fn listen(&self, on: bool) {
        self.state.borrow_mut().listens = on;
        self.parts().1.text_blink(on.then_some(c"ui_map_area_anim"));
    }
    unsafe fn show(&self) {
        let name = self.state.borrow().now.map(Key::local_name).filter(|name| !name.is_empty());
        match name {
            Some(name) => self.show_text(name),
            None => self.parts().1.text(c"---"),
        }
    }
    /// As much of it as fits
    unsafe fn show_text(&self, words: &[u8]) {
        let (me, text) = self.parts();
        text.text(&cut_text(text.text_font_now(), words, me.size().x));
    }
    fn action(&self) -> &'static Action {
        self.state.borrow().action.expect("the field has an action")
    }
    /// `number`: of the key or the mouse button
    unsafe fn bind(&self, base: Base, number: i32) {
        let key = Key::numbered(number);
        self.state.borrow_mut().now = key;
        let Some(key) = key else { return };
        self.show();
        self.focus(base, false);
        let message = key_message(self.action().name(), key.name());
        tell_group(GROUP, CStr::from_bytes_until_nul(&message.bytes).unwrap_or_default());
    }
}

impl Setting for KeyBox {
    fn link(&self) -> &Link {
        &self.link
    }
    unsafe fn named(&self, action: &CStr) {
        self.state.borrow_mut().action = Action::named(action.to_bytes());
    }
    unsafe fn load(&self) {
        let key = key_bindings::key_of(self.action(), !self.is_first);
        self.state.borrow_mut().now = key;
        self.show();
    }
    unsafe fn keep(&self) {
        let mut state = self.state.borrow_mut();
        state.before = state.now;
    }
    unsafe fn write(&self) {
        let (action, key) = (self.action().name(), self.state.borrow().now);
        execute(&[key_command(action, None, !self.is_first).as_bytes()]);
        if let Some(key) = key {
            execute(&[key_command(action, Some(key.name()), !self.is_first).as_bytes()]);
        }
    }
    unsafe fn put_back(&self) {
        let mut state = self.state.borrow_mut();
        state.now = state.before;
    }
    unsafe fn is_changed(&self) -> bool {
        let state = self.state.borrow();
        state.now.map(core::ptr::from_ref) != state.before.map(core::ptr::from_ref)
    }
    /// Another action got a key: "action=key".
    unsafe fn hear(&self, message: &CStr) {
        let Some(key) = self.state.borrow().now else { return };
        if key_taken_by(message.to_bytes(), self.action().name(), key.name()).is_some() {
            self.state.borrow_mut().now = None;
            self.show_text(b"---");
        }
    }
}

impl Own for KeyBox {
    fn setting(self: Rc<Self>) -> Option<Rc<dyn Setting>> {
        Some(self)
    }
    unsafe fn draw(&self, base: Base) {
        if self.state.borrow().listens {
            base.control().frame_draw();
        }
        base.draw_children();
    }
    unsafe fn focus(&self, base: Base, received: bool) {
        base.focus(received);
        if !received {
            self.listen(false);
            let text = self.parts().1;
            text.text_color(text.text_color_now() | 0xff00_0000);
        }
    }
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        if self.state.borrow().listens {
            self.bind(base, button);
            return true;
        }
        if button == LEFT_BUTTON {
            self.listen(base.face().is_under_cursor());
        }
        base.press(button)
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        if (LEFT_BUTTON..LEFT_BUTTON + 3).contains(&key) {
            return false;
        }
        if base.key(key, action) {
            return true;
        }
        let listens = self.state.borrow().listens;
        if listens {
            self.bind(base, key);
        }
        listens
    }
}

/// A field for the first or second key of an action, in no window yet
pub(super) unsafe fn key_box(is_first: bool, at: Vec2, size: Vec2, action: &CStr) -> Control {
    let own = Rc::new(KeyBox { is_first, link: Link::default(), parts: RefCell::default(), state: RefCell::default() });
    let me = window(Kind::Line, own.clone()).to_parent();
    own.init(me, at, size);
    connect(own, action, GROUP);
    me
}
