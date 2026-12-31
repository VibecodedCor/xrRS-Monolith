//! A message box (`CUIMessageBox`): a picture, a text and buttons, and in some styles boxes to type in. Its layout is a part of
//! `message_box.xml`, whose name scripts give. And the dialog with nothing but such a box in it (`CUIMessageBoxEx`). The C++ classes
//! stay as names, because scripts make them.

#![allow(clippy::missing_safety_doc)]

use super::own::{What, self, key, Base, Held, Own};
use super::page::{said, Control, Kind, Layout, Message, Owned};
use super::shared::{OnceCell, Rc, RefCell};
use super::native;
use super::window_tree::Face;
use crate::math::Vec2;
use super::xml::Node as _;
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;
use std::ffi::CString;

type Name = *const c_char;

/// Everything that can be in a box. They are deleted in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    YesOk,
    No,
    Cancel,
    Copy,
    Picture,
    Words,
    Password,
    User,
    Url,
    Host,
    PasswordName,
    UserName,
    HostName,
}
const PARTS: usize = Part::HostName as usize + 1;

impl Part {
    fn kind(self) -> Kind {
        match self {
            Part::YesOk | Part::No | Part::Cancel | Part::Copy => Kind::Button,
            Part::Picture => Kind::Static,
            Part::Words | Part::PasswordName | Part::UserName | Part::HostName => Kind::Text,
            Part::Password | Part::User | Part::Url | Part::Host => Kind::Edit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Ok,
    Info,
    YesNo,
    YesNoCancel,
    DirectIp,
    Password,
    Login,
    QuitWindows,
    QuitGame,
    YesNoCopy,
}

const YES: (Part, &CStr) = (Part::YesOk, c"button_yes");
const NO: (Part, &CStr) = (Part::No, c"button_no");

impl Style {
    /// The one with this name in the layout file. Unknown names are plain boxes.
    fn named(name: &[u8]) -> Style {
        const NAMES: [(&[u8], Style); 9] = [
            (b"info", Style::Info),
            (b"yes_no", Style::YesNo),
            (b"yes_no_cancel", Style::YesNoCancel),
            (b"direct_ip", Style::DirectIp),
            (b"password", Style::Password),
            (b"ra_login", Style::Login),
            (b"quit_windows", Style::QuitWindows),
            (b"quit_game", Style::QuitGame),
            (b"yes_no_copy", Style::YesNoCopy),
        ];
        NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map_or(Style::Ok, |n| n.1)
    }

    /// What has to be in the layout file besides the picture and the text, from the back to the front
    fn parts(self) -> &'static [(Part, &'static CStr)] {
        match self {
            Style::Ok => &[(Part::YesOk, c"button_ok")],
            Style::Info => &[],
            Style::YesNo | Style::QuitWindows | Style::QuitGame => &[YES, NO],
            Style::YesNoCancel => &[YES, NO, (Part::Cancel, c"button_cancel")],
            Style::YesNoCopy => &[YES, NO, (Part::Copy, c"button_copy")],
            Style::DirectIp => &[
                (Part::HostName, c"cap_host"),
                (Part::Host, c"edit_host"),
                (Part::PasswordName, c"cap_password"),
                (Part::Password, c"edit_password"),
                YES,
                NO,
            ],
            Style::Password => &[
                (Part::UserName, c"cap_user_password"),
                (Part::PasswordName, c"cap_password"),
                (Part::User, c"edit_user_password"),
                (Part::Password, c"edit_password"),
                YES,
                NO,
            ],
            Style::Login => &[
                (Part::UserName, c"cap_login"),
                (Part::PasswordName, c"cap_password"),
                (Part::User, c"edit_login"),
                (Part::Password, c"edit_password"),
                YES,
                NO,
            ],
        }
    }

    /// What a button says to who asked. Enter and space press the first one, also where there is none.
    fn answer(self, button: Part) -> Option<Message> {
        match (button, self) {
            (Part::YesOk, Style::Ok | Style::Info) => Some(Message::BoxOk),
            (Part::YesOk, Style::QuitWindows) => Some(Message::BoxQuitWindows),
            (Part::YesOk, Style::QuitGame) => Some(Message::BoxQuitGame),
            (Part::YesOk, _) => Some(Message::BoxYes),
            (Part::No, _) => Some(Message::BoxNo),
            (Part::Cancel, _) => Some(Message::BoxCancel),
            (Part::Copy, _) => Some(Message::BoxCopy),
            _ => None,
        }
    }
}

/// An address that was typed in, "host:port", as the game wants it
fn host(typed: &[u8]) -> CString {
    let mut parts = typed.splitn(2, |&c| c == b':');
    let mut all = parts.next().unwrap_or_default().to_vec();
    if let Some(port) = parts.next() {
        all.extend_from_slice(b"/port=");
        all.extend_from_slice(port);
    }
    CString::new(all).expect("typed text has no zero inside")
}

/// `XrRsMessageBox`. Nothing is borrowed while a control or the game is called.
pub struct MessageBox {
    style: Cell<Style>,
    parts: RefCell<[Option<Owned>; PARTS]>,
    host: RefCell<CString>,
}

impl MessageBox {
    fn part(&self, part: Part) -> Option<Control> {
        self.parts.borrow()[part as usize].as_ref().map(|p| p.0)
    }

    unsafe fn clear(&self) {
        drop(self.parts.replace(Default::default()));
    }

    unsafe fn add(&self, layout: &Layout, window: Control, template: &CStr, part: Part, name: &CStr) {
        let new = Owned::new(part.kind());
        let control = new.0;
        window.attach(control);
        self.parts.borrow_mut()[part as usize] = Some(new);
        control.read_in(layout, template, name);
    }

    /// Makes the box anew. `false` if the file does not say what kind of box it is
    unsafe fn build(&self, window: Control, template: &CStr) -> bool {
        self.clear();
        let layout = Layout::open(c"message_box.xml");
        for (part, name) in [(Part::Picture, c"picture"), (Part::Words, c"message_text")] {
            if layout.has_in(template, name) {
                self.add(&layout, window, template, part, name);
            }
        }
        window.read(&layout, template);

        let element = layout.element(template);
        let Some(style) = element.attribute(c"type").map(Style::named) else { return false };
        self.style.set(style);
        for &(part, name) in style.parts() {
            self.add(&layout, window, template, part, name);
            // The two boxes to type in lead to each other.
            if let (Style::Login, Part::Password, Some(user), Some(password)) = (style, part, self.part(Part::User), self.part(Part::Password)) {
                user.next_to_type(password);
                password.next_to_type(user);
                user.type_here(true);
            }
        }
        if style == Style::YesNoCopy && layout.has_in(template, c"edit_url") {
            self.add(&layout, window, template, Part::Url, c"edit_url");
        }
        true
    }

    /// What the button is and says, or `None` if it says nothing
    fn said_by(&self, button: Part) -> Option<(Option<Control>, Message)> {
        self.style.get().answer(button).map(|answer| (self.part(button), answer))
    }
}

/// Tells who asked: for the button, then for the box. With the first one the box may be gone.
unsafe fn tell(window: Control, (button, answer): (Option<Control>, Message)) {
    let target = window.target();
    // Whoever leaves the game only hears it from the box.
    if !matches!(answer, Message::BoxQuitWindows | Message::BoxQuitGame) {
        target.hear(button, answer);
    }
    target.hear(Some(window), answer);
}

// ---- the dialog ----

/// `DIK_...`: enter, that of the numbers, and space
const YES_KEYS: [i32; 3] = [0x1C, 0x9C, 0x39];
/// The `MESSAGE_BOX_..._CLICKED` of `EUIMessages`. All but the last one, for copying, close the dialog.
mod clicked {
    pub const OK: i32 = 39;
    pub const YES: i32 = 40;
    pub const NO: i32 = 43;
    pub const CANCEL: i32 = 44;
}

/// A dialog with a box
#[derive(Default)]
pub struct Asking {
    inner: OnceCell<Owned>,
    /// Whoever asked wants to hear a no.
    hears_no: Cell<bool>,
    /// Gets the answer before the dialog closes.
    answered: OnceCell<Box<dyn Fn(bool)>>,
}

impl Own for Asking {
    fn what(&self) -> What {
        What::BoxDialog
    }
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        if from != self.inner().face() {
            return;
        }
        if what == clicked::YES || what == clicked::NO && self.hears_no.get() {
            if let Some(answered) = self.answered.get() {
                answered(what == clicked::YES);
            }
        }
        if (clicked::OK..=clicked::CANCEL).contains(&what) {
            base.control().close_dialog();
        }
        base.control().tell_target(what, data);
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        if action == key::PRESSED && YES_KEYS.contains(&key) {
            xr_rs_message_box_key(self.asks(), self.inner().face());
            return true;
        }
        base.key(key, action)
    }
}

impl Asking {
    /// One that Rust shows. `answered`: hears whether it was a yes, if it matters
    pub unsafe fn window(template: &CStr, answered: Option<Box<dyn Fn(bool)>>) -> Owned {
        let own = Rc::new(Asking::default());
        let window = own::window(Kind::Dialog, own.clone());
        own.build(window.0);
        if let Some(answered) = answered {
            _ = own.answered.set(answered);
        }
        own.fill(window.0, template);
        window
    }
    /// The dialog says something else. `name`: of a text in the table of texts
    pub unsafe fn say(dialog: Control, name: &CStr) {
        xr_rs_message_box_set_text(&*dialog.own::<Asking>().asks(), name.as_ptr());
    }

    unsafe fn build(&self, window: Control) {
        let inner = Owned::new(Kind::MessageBox);
        inner.0.set_name(c"msg_box");
        window.attach(inner.0);
        window.keep_cursor();
        _ = self.inner.set(inner);
    }
    fn inner(&self) -> Control {
        self.inner.get().expect("made with the dialog").0
    }
    /// The box, which lives as long as this
    unsafe fn asks(&self) -> *const MessageBox {
        native::message_box_in(self.inner().face())
    }

    /// `InitMessageBox`: the dialog comes where the box is, as large as that.
    unsafe fn fill(&self, window: Control, template: &CStr) {
        let inner = self.inner();
        assert!(xr_rs_message_box_build(&*self.asks(), inner.face(), template.as_ptr()), "message_box.xml does not say what kind of box {template:?} is");
        window.place(inner.pos());
        window.resize(inner.size());
        inner.place(Vec2::ZERO);
        if xr_rs_message_box_tells_no(&*self.asks()) {
            self.hears_no.set(true);
        }
    }
}

// ---- C interface, declared in `src/xrGame/xr_rs_message_box.h` ----

/// For scripts, nothing is asked in it yet
pub unsafe fn make_dialog() -> Face {
    let own = Rc::new(Asking::default());
    let w = native::make_with(Kind::Dialog, Held::new(Kind::Dialog, own.clone()), 0.0);
    own.build(Control::of(Kind::Dialog, w));
    w
}
/// For scripts: `InitMessageBox`, and the box in the dialog
pub unsafe fn fill_dialog(dialog: Face, template: &CStr) {
    let dialog = Control::of(Kind::Dialog, dialog);
    dialog.own::<Asking>().fill(dialog, template);
}
pub unsafe fn box_in(dialog: Face) -> *const MessageBox {
    Control::of(Kind::Dialog, dialog).own::<Asking>().asks()
}

#[no_mangle]
pub extern "C" fn xr_rs_message_box_new() -> *mut MessageBox {
    Box::into_raw(Box::new(MessageBox { style: Cell::new(Style::Ok), parts: Default::default(), host: Default::default() }))
}

/// While the window of the box still lives
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_free(b: *mut MessageBox) {
    drop(Box::from_raw(b));
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_build(b: &MessageBox, window: Face, template: Name) -> bool {
    b.build(Control::of(Kind::Static, window), CStr::from_ptr(template))
}

/// Enter or space
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_key(b: *const MessageBox, window: Face) {
    if let Some(answer) = (*b).said_by(Part::YesOk) {
        tell(Control::of(Kind::Static, window), answer);
    }
}

/// `from` was clicked.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_click(b: *const MessageBox, window: Face, from: Face) {
    let button = [Part::YesOk, Part::No, Part::Cancel, Part::Copy].into_iter().find(|&p| (*b).part(p).is_some_and(|c| c.face() == from));
    if let Some(answer) = button.and_then(|button| (*b).said_by(button)) {
        tell(Control::of(Kind::Static, window), answer);
    }
}

/// Whether a box that asks yes or no hears of a no by itself (`CUIMessageBoxEx`)
#[no_mangle]
pub extern "C" fn xr_rs_message_box_tells_no(b: &MessageBox) -> bool {
    matches!(b.style.get(), Style::YesNo | Style::QuitWindows | Style::QuitGame)
}

/// `name`: of a text in the table of texts
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_set_text(b: &MessageBox, name: Name) {
    if let Some(words) = b.part(Part::Words) {
        words.named_text(said(name));
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_text(b: &MessageBox) -> Name {
    b.part(Part::Words).map_or(null(), |c| c.words())
}

/// What was typed in as the address, which lives until the next question, or null
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_host(b: &MessageBox) -> Name {
    let Some(typed) = b.part(Part::Host) else { return null() };
    let host = host(said(typed.words()).to_bytes());
    let mut kept = b.host.borrow_mut();
    *kept = host;
    kept.as_ptr()
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_message_box_password(b: &MessageBox) -> Name {
    b.part(Part::Password).map_or(null(), |c| c.words())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(Style::named(b"Yes_No"), Style::YesNo);
        assert_eq!(Style::named(b"yes"), Style::Ok);
        assert_eq!(Style::Info.answer(Part::YesOk), Some(Message::BoxOk));
        assert_eq!(Style::Info.answer(Part::Picture), None);
        assert_eq!(Style::YesNoCancel.answer(Part::Cancel), Some(Message::BoxCancel));
    }

    #[test]
    fn addresses() {
        assert_eq!(host(b"1.2.3.4:55").as_bytes(), b"1.2.3.4/port=55");
        assert_eq!(host(b"here").as_bytes(), b"here");
        assert_eq!(host(b"a:b:c").as_bytes(), b"a/port=b:c");
    }
}
