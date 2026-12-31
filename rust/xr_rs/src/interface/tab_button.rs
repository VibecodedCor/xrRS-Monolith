//! `CUITabButton`: a tab in a [`super::tab_row`], `CUIRadioButton`, and `CUIScrollArrowButton`, which scrolls such a row.

#![allow(clippy::missing_safety_doc)]

use super::button::{letter, picture_of, Button, LOOKS};
use super::looks::LooksWindow;
use super::own::{Base, Held, Own, LEFT_BUTTON};
use super::page::{said, Control, Kind, Look};
use super::shared::{Rc, RefCell};
use super::tabs::{self, Tab};
use super::window_tree::Face;
use crate::math::{Rect, Vec2};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;
use std::sync::OnceLock;

/// `TAB_CHANGED`: what a tab says when it is clicked, and hears when it or another one is chosen
pub const CHANGED: i32 = 19;

/// `XrRsTabCalls`
#[repr(C)]
pub struct Calls {
    /// `CUITabButton` or `CUIScrollArrowButton`
    pub(super) make: unsafe extern "C-unwind" fn(Kind) -> Face,
    pub(super) held: unsafe extern "C-unwind" fn(tab: Face) -> *const Held,
    /// Of the button below it
    pub(super) held_button: unsafe extern "C-unwind" fn(tab: Face) -> *const Held,
    /// Only the picture. `ends`: may be null. Slanted ends that cut it off, see [`super::tab_row`]
    pub(super) draw_picture: unsafe extern "C-unwind" fn(tab: Face, ends: *const [Vec2; 4]),
    pub(super) draw_text: unsafe extern "C-unwind" fn(tab: Face),
    /// Font, place and alignment of its text
    pub(super) text_as: unsafe extern "C-unwind" fn(tab: Face, other: Face),
    pub(super) has_art: unsafe extern "C-unwind" fn(name: *const c_char) -> bool,
    /// Which part of the texture a `CUIStatic` shows
    pub(super) part: unsafe extern "C-unwind" fn(picture: Face, &mut Rect),
    pub(super) msg: unsafe extern "C-unwind" fn(*const c_char),
}

static CALLS: OnceLock<&'static Calls> = OnceLock::new();

pub(super) fn ask() -> &'static Calls {
    CALLS.get().expect("the first control sets it")
}

impl Calls {
    pub unsafe fn say(&self, parts: &[&[u8]]) {
        (self.msg)(CString::new(parts.concat()).expect("no text has a zero inside").as_ptr());
    }
}

unsafe fn part(picture: Control) -> Rect {
    let mut to = Rect::default();
    (ask().part)(picture.face(), &mut to);
    to
}

/// An arrow that is made of the two ends of a tab
struct Halves {
    windows: [Control; 2],
    look: Look,
}

#[derive(Default)]
struct State {
    id: Option<CString>,
    /// How far the next tab lies on this one; a gap is negative.
    overlap: f32,
    /// Added by a script, not from the layout file
    is_added: bool,
    /// Its picture without the letter of the look
    art: CString,
    icon: Option<Rc<LooksWindow>>,
    halves: Option<Halves>,
}

pub struct TabButton {
    is_arrow: bool,
    parts: RefCell<Option<(Control, Rc<Button>)>>,
    state: RefCell<State>,
}

impl TabButton {
    pub unsafe fn of(tab: Face) -> Rc<TabButton> {
        Held::own((ask().held)(tab))
    }
    pub unsafe fn make(kind: Kind) -> Rc<TabButton> {
        TabButton::of((ask().make)(kind))
    }
    pub fn me(&self) -> Control {
        self.parts.borrow().as_ref().expect("it is built at once").0
    }
    pub fn button(&self) -> Rc<Button> {
        self.parts.borrow().as_ref().expect("it is built at once").1.clone()
    }
    pub fn id(&self) -> Option<CString> {
        self.state.borrow().id.clone()
    }
    pub fn is_added(&self) -> bool {
        self.state.borrow().is_added
    }
    pub fn set_added(&self, id: &CStr) {
        let mut state = self.state.borrow_mut();
        (state.id, state.is_added) = (Some(id.to_owned()), true);
    }
    pub fn set_overlap(&self, overlap: f32) {
        self.state.borrow_mut().overlap = overlap;
    }
    pub unsafe fn numbers(&self) -> Tab {
        let (face, state) = (self.me().face(), self.state.borrow());
        Tab { x: face.pos().x, width: face.size().x, overlap: state.overlap, is_added: state.is_added as u32, is_visible: face.is_shown() as u32 }
    }
    pub fn has_art(&self) -> bool {
        !self.state.borrow().art.is_empty()
    }
    /// The width of its slanted ends in its art
    pub unsafe fn cap(&self) -> f32 {
        let art = match self.button().picture_in(Look::Enabled) {
            Some(picture) => part(picture),
            None => Rect::default(),
        };
        tabs::cap(&art, self.me().size().x)
    }
    unsafe fn picture(&self, name: &CStr) {
        self.state.borrow_mut().art = name.to_owned();
        self.button().picture(name);
    }
    /// A tab that looks as this one, without a text
    pub unsafe fn another(&self, at: Vec2, size: Vec2) -> Rc<TabButton> {
        let new = TabButton::make(Kind::Tab);
        new.me().belongs_to_parent();
        new.button().init(at, size);
        let art = self.state.borrow().art.clone();
        if !art.is_empty() {
            new.picture(&art);
        }
        new.button().set_colors(self.button().colors());
        (ask().text_as)(new.me().face(), self.me().face());
        new
    }

    // ---- icons ----

    /// With a picture for each look, or one for all of them. Returns if there is one.
    pub unsafe fn set_icon(&self, name: &CStr) -> bool {
        if name.is_empty() {
            return false;
        }
        let has_art = |name: &CStr| (ask().has_art)(name.as_ptr());
        let has_looks = has_art(&picture_of(name, Look::Enabled));
        if !has_looks && !has_art(name) {
            return false;
        }
        let me = self.me();
        if let Some(old) = self.state.borrow_mut().icon.take() {
            me.detach(old.0);
        }
        let icon = Rc::new(LooksWindow::new(Kind::Static));
        icon.0.belongs_to_parent();
        icon.0.face().set_custom_draw(true);
        me.attach(icon.0);
        if has_looks {
            for look in LOOKS {
                let name = picture_of(name, look);
                if has_art(&name) {
                    icon.picture(look, &name, false);
                }
            }
        } else {
            icon.picture(Look::Enabled, name, false);
        }
        icon.1.stretch_pictures();
        icon.1.show(self.button().look());
        self.state.borrow_mut().icon = Some(icon);
        true
    }
    fn icon(&self) -> Option<Rc<LooksWindow>> {
        self.state.borrow().icon.clone()
    }
    pub unsafe fn fit_icon(&self, room: Vec2, at: Vec2, anchor: Vec2) {
        let Some(icon) = self.icon() else { return };
        let art = icon.1.of(Look::Enabled).map_or(Vec2::ZERO, |picture| part(picture).size());
        let [at, size] = tabs::icon(art, self.me().size(), room, at, anchor);
        icon.0.place(at);
        icon.0.resize(size);
        icon.1.stretch(false, size.x);
        icon.1.stretch(true, size.y);
    }

    // ---- arrows ----

    /// From the art of a tab, or only in the color that its text has when it is chosen
    pub unsafe fn become_arrow(&self, like: &TabButton, has_art: bool) {
        let colors = like.button().colors();
        if !has_art {
            if let Some(color) = colors[Look::Touched as usize].or(colors[0]) {
                self.button().set_color(Look::Enabled, color);
            }
            return;
        }
        self.set_overlap(like.state.borrow().overlap);
        let art = like.state.borrow().art.clone();
        self.state.borrow_mut().art = art;
        let me = self.me();
        let windows = [Control::new(Kind::Static, me), Control::new(Kind::Static, me)];
        self.state.borrow_mut().halves = Some(Halves { windows, look: Look::Enabled });
        self.look_as(windows, Look::Enabled);
        let half = Vec2::new(me.size().x * 0.5, me.size().y);
        for (i, window) in windows.into_iter().enumerate() {
            window.place(Vec2::new(i as f32 * half.x, 0.0));
            window.resize(half);
        }
        self.button().set_colors(colors);
    }
    unsafe fn look_as(&self, halves: [Control; 2], look: Look) {
        let look = if look == Look::Disabled { Look::Enabled } else { look };
        let art = CString::new([self.state.borrow().art.to_bytes(), letter(look)].concat()).expect("a name has no zero inside");
        for (i, half) in halves.into_iter().enumerate() {
            half.picture(&art);
            let mut to = part(half);
            let cap = to.y2 - to.y1;
            if i == 0 {
                to.x2 = to.x1 + cap;
            } else {
                to.x1 = to.x2 - cap;
            }
            half.picture_part(to);
        }
    }
}

impl Own for TabButton {
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        if self.is_arrow {
            base.mouse(at, action)
        } else {
            base.mouse_as_window(at, action)
        }
    }
    unsafe fn press(&self, base: Base, button: i32) -> bool {
        if self.is_arrow {
            return base.press(button);
        }
        if button == LEFT_BUTTON {
            self.me().tell_target(CHANGED, null_mut());
        }
        button == LEFT_BUTTON
    }
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        let face = self.me().face();
        if what != CHANGED || !face.is_enabled() {
            return;
        }
        let button = self.button();
        if from == face {
            button.set_press(super::button::Press::Down);
            button.click();
        } else {
            button.set_press(super::button::Press::Not);
        }
    }
    unsafe fn update(&self, base: Base) {
        base.update();
        let button = self.button();
        let look = button.look();
        if let Some(icon) = self.icon() {
            icon.1.show(look);
            if let Some(now) = icon.1.now() {
                let has_looks = LOOKS[1..].iter().any(|&look| icon.1.of(look).is_some());
                now.tint(if has_looks { 0xffff_ffff } else { button.color(look) });
            }
        }
        let halves = self.state.borrow().halves.as_ref().filter(|h| h.look != look).map(|h| h.windows);
        if let Some(halves) = halves {
            self.look_as(halves, look);
            if let Some(halves) = &mut self.state.borrow_mut().halves {
                halves.look = look;
            }
        }
    }
}

unsafe fn own(held: *const Held) -> Rc<TabButton> {
    Held::own(held)
}

/// What is needed of the game, before the first tab is made
#[no_mangle]
pub extern "C" fn xr_rs_tab_calls(calls: &'static Calls) {
    let _ = CALLS.set(calls);
}
#[no_mangle]
pub extern "C" fn xr_rs_tab_new(is_arrow: bool) -> *mut Held {
    Held::new(Kind::Button, Rc::new(TabButton { is_arrow, parts: RefCell::default(), state: RefCell::default() }))
}
/// `button`: the one below it
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tab_build(held: *const Held, button: *const Held, w: Face) {
    *own(held).parts.borrow_mut() = Some((Control::of(Kind::Static, w), Held::own(button)));
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tab_set_id(held: *const Held, id: *const c_char) {
    own(held).state.borrow_mut().id = (!id.is_null()).then(|| said(id).to_owned());
}
/// It stays as long as the tab has this name. Null: it has none.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tab_id(held: *const Held) -> *const c_char {
    let own = own(held);
    let id = own.state.borrow().id.as_ref().map_or(core::ptr::null(), |id| id.as_ptr());
    id
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_tab_is_added(held: *const Held) -> bool {
    own(held).is_added()
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tab_picture(held: *const Held, name: *const c_char) {
    own(held).picture(said(name));
}
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_tab_draw_icon(held: *const Held) {
    let own = own(held);
    if let Some(icon) = own.icon() {
        if own.me().size().x > 0.0 {
            icon.0.draw();
        }
    }
}
