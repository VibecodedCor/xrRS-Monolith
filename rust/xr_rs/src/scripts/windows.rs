//! Windows for scripts: a window itself, pictures, texts, frames, and dialogs that a script derives (`CUIScriptWnd`). What they do is in
//! [`crate::interface`]. Controls are in [`super::controls`].

use super::ask;
use super::calls::{adopt, Function, Kept, Theirs};
use super::bind::offer::{
    free, known, offer_to_all, overload, marked, replaceable, Adopted, Any, ByValue, Choice, Constant, Known, LuaFunction, New, Nothing, Out, Pointer, Text,
};
use super::bind::registry;
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::controls::{Bar, Button, Check, Choice as ComboBox, Field, List, MapInfo, Menu, Message, MessageDialog, MessageRow, Row, Rows, Slider, Spin};
use super::controls::{FloatSpin, NameSpin, Tab, Tabs, ThreeLooks, Typing, Vision, Wheel, WholeSpin};
use super::lua::State;
use super::player_windows::{Display, StatesWindow, Messages, MotionIcon, Pda, PlayerMenu};
use super::records::GameObject;
use crate::gear::icon_windows::{xr_rs_icon_model, xr_rs_icon_scale, xr_rs_icon_turn, Icon};
use crate::interface::drawing::{Pic, StaticLook, COVER, FILL};
use crate::interface::lights::{xr_rs_light_out, xr_rs_light_restart, xr_rs_light_set, Light};
use crate::interface::screen::{self, Which};
use crate::interface::shared::Rc;
use crate::interface::{model_icon, native};
use crate::interface::open_dialogs::{self, Dialogs};
use crate::interface::own::{Base, Held, Own, What};
use crate::interface::page::{self, said, Control, Kind};
use crate::interface::window::place_hint;
use crate::interface::window_tree::{mouse_holder, Face};
use crate::math::{color, Rect, Vec2};
use crate::rules::pictures::LineTo;
use crate::text_and_console::text_block::Text as Block;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::cell::{Cell, RefCell};
use std::ffi::CString;

/// A class of windows
pub(super) trait Window: Known + Sized {
    const KIND: Kind;
    /// If the kind does not say it
    const WHAT: What;

    unsafe fn make() -> Face;

    /// Such a class, which is still to be described and registered
    fn whole(name: &'static CStr) -> Whole<Self> {
        Whole::new(name).destroyed_by(destroy)
    }
    /// The same for one that scripts make without saying more
    fn made(name: &'static CStr) -> Whole<Self> {
        Self::whole(name).made_there_by(|| unsafe { Self::make() }.as_ptr().cast::<Self>())
    }
    /// Null stays null, and so does what is of another class.
    unsafe fn is(w: Face) -> bool {
        !w.is_none() && if Self::WHAT == What::Plain { native::is_kind(w, Self::KIND) } else { native::what(w) == Self::WHAT }
    }
}
unsafe extern "C-unwind" fn destroy(window: *mut c_void) {
    native::delete(Face::at(window))
}

/// One from which scripts derive
macro_rules! derived {
    ($($name:ident)*) => { $(
        impl $crate::scripts::calls::Scripted for $name {
            fn script(&self) -> &$crate::scripts::calls::Script {
                // SAFETY: it is a window.
                unsafe { $crate::interface::native::script_of($crate::scripts::windows::face(self)) }
            }
        }
    )* };
}
pub(super) use derived;

/// `windows! { Button: "CUIButton", Button; Pda: "CUIPdaWnd", Dialog, Pda, pda_window::make; }`: what C++ calls it, its kind, and if that does
/// not say all what it is and how it is made
macro_rules! windows {
    ($($(#[$doc:meta])* $name:ident: $class:literal, $kind:ident $(, $what:ident, $make:expr)?;)*) => {
        $($(#[$doc])* pub struct $name([u8; 0]);
        impl $crate::scripts::windows::Window for $name {
            const KIND: Kind = Kind::$kind;
            windows! { @more $kind $(, $what, $make)? }
        })*
        $crate::scripts::bind::offer::known!($($name = $class),*);
    };
    (@more $kind:ident) => {
        const WHAT: $crate::interface::own::What = $crate::interface::own::What::Plain;
        unsafe fn make() -> Face {
            $crate::interface::native::make(Kind::$kind)
        }
    };
    (@more $kind:ident, $what:ident, $make:expr) => {
        const WHAT: $crate::interface::own::What = $crate::interface::own::What::$what;
        unsafe fn make() -> Face {
            $make()
        }
    };
}
pub(super) use windows;

/// Null stays null.
pub(super) unsafe fn face<T>(window: *const T) -> Face {
    Face::at(window.cast_mut().cast())
}
pub(crate) fn window<T>(face: Face) -> Pointer<T> {
    Pointer(face.as_ptr().cast())
}
pub(super) fn done(_: ()) -> Nothing {
    Nothing
}

windows! {
    Plain: "CUIWindow", Window;
    Dialog: "CUIDialogWnd", Dialog;
    Frame: "CUIFrameWindow", Frame;
    Line: "CUIFrameLineWnd", Line;
    Hint: "UIHint", Hint;
    Picture: "CUIStatic", Static;
    Model: "CUI3dStatic", Model;
    Sleep: "CUISleepStatic", Sleep;
    Words: "CUITextWnd", Text;
    /// `CUIScriptWnd` for scripts, which always derive from it
    ScriptDialog: "CUIDialogWndEx", Dialog, Script, || Face::NONE;
}
derived!(ScriptDialog);
/// `CDialogHolder`, `CUILines`, `CGameFont`, `EUIMessages`
pub struct Holder([u8; 0]);
pub struct Lines([u8; 0]);
pub struct Font([u8; 0]);
struct Events([u8; 0]);
known!(Holder = "CDialogHolder@", Lines = "CUILines@", Font = "CGameFont@", Events = "ui_events@");

/// Functions of a class that a derived class has too, see [`marked`]
pub(super) const UPDATE: usize = 1;
pub(super) const IS_SHOWN: usize = 2;
pub(super) const SHOW_DIALOG: usize = 3;
pub(super) const HIDE_DIALOG: usize = 4;

pub(super) unsafe fn show_dialog(dialog: *mut Dialog, hides_display: bool) {
    open_dialogs::open(face(dialog), hides_display)
}
pub(super) unsafe fn hide_dialog(dialog: *mut Dialog) {
    open_dialogs::close(face(dialog))
}

/// # Safety
/// `l` is open.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_windows(l: *mut State) {
    for_all(l);
    plain(l);
    dialogs(l);
    pictures(l);
    texts(l);
}

// ---- what the engine asks scripts about windows ----

/// Those of a new message: itself, its time, caption, text and picture, and the list that it is in
pub(crate) unsafe fn tell_of_news([message, time, caption, text, picture, list]: [Face; 6]) {
    let given = (window::<Plain>(message), window::<Words>(time), window::<Words>(caption), window::<Words>(text), window::<Picture>(picture), window::<List>(list));
    ask::tell(c"_G.CUIMessagesWindow__AddIconedPdaMessage", given);
}
/// Scripts put tabs of their own into the PDA.
pub(crate) unsafe fn add_tabs_of_scripts(tabs: Face) {
    ask::tell(c"pda_dynamic_tabs.build_extra_tabs", (window::<Tabs>(tabs),));
}
/// The page of the PDA that a script has for this name, or none
pub(crate) unsafe fn pda_page(name: &CStr) -> Face {
    ask::ask::<Pointer<ScriptDialog>>(c"pda.set_active_subdialog", (Text(name.as_ptr()),)).map_or(Face::NONE, |page| face(page.0))
}

/// Its window, if it is one
pub(crate) unsafe fn face_of_dialog(dialog: Pointer<ScriptDialog>) -> Option<Face> {
    (!dialog.0.is_null()).then(|| face(dialog.0))
}

/// The window that a function of a script makes, for a thing with this name
pub(crate) unsafe fn made_by(function: &CStr, whose: &[u8]) -> Option<Face> {
    let name = function.to_bytes();
    if !ask::exists(function) {
        crate::text_and_console::settings::say([b"[", whose, b"]: Script UI functor [", name, b"] does not exist!"].concat());
        return None;
    }
    let made = ask::ask::<Pointer<ScriptDialog>>(function, ()).filter(|made| !made.0.is_null()).map(|made| face(made.0));
    if made.is_none() {
        crate::text_and_console::settings::say([b"[", whose, b"]: Failed to load script UI [", name, b"]!"].concat());
    }
    made
}

unsafe fn for_all(l: *mut State) {
    macro_rules! fonts {
        ($($name:literal: $which:ident),*) => { [$(($name, free(|| Pointer(screen::font(Which::$which).cast::<Font>())))),*] };
    }
    let whole = |color: u32| f64::from(color as i32);
    offer_to_all(
        l,
        &[
            (c"GetARGB", free(|a: u16, r: u16, g: u16, b: u16| f64::from(color::argb(a.into(), r.into(), g.into(), b.into()) as i32))),
            (c"ClrGetA", free(|c: u32| f64::from(color::get_a(c)))),
            (c"ClrGetR", free(|c: u32| f64::from(color::get_r(c)))),
            (c"ClrGetG", free(|c: u32| f64::from(color::get_g(c)))),
            (c"ClrGetB", free(|c: u32| f64::from(color::get_b(c)))),
            (c"ClrSetA", free(move |c: u32, to: u16| whole(color::subst_alpha(c, to.into())))),
            (c"ClrSetR", free(move |c: u32, to: u16| whole(color::subst_red(c, to.into())))),
            (c"ClrSetG", free(move |c: u32, to: u16| whole(color::subst_green(c, to.into())))),
            (c"ClrSetB", free(move |c: u32, to: u16| whole(color::subst_blue(c, to.into())))),
            (c"GetCursorPosition", free(|| New(page::cursor()))),
            (c"SetCursorPosition", free(|to: Out<Vec2>| done(screen::xr_rs_cursor_place(&*to.0)))),
            (c"GetCursorVisible", free(|| screen::xr_rs_cursor_is_shown())),
            (c"SetCursorVisible", free(|on: bool| done(screen::xr_rs_cursor_show(on)))),
            (c"FitInRect", free(|w: Pointer<Plain>, area: Rect, border: f32, left_if_wide: f32| fit(Control::of(Kind::Window, face(w.0)), &area, border, left_if_wide))),
        ],
    );
    offer_to_all(
        l,
        &fonts![
            c"GetFontSmall": Small, c"GetFontMedium": Medium, c"GetFontDI": Shaded, c"GetFontGraffiti19Russian": Graffiti19,
            c"GetFontGraffiti22Russian": Graffiti22, c"GetFontLetterica16Russian": Letterica16, c"GetFontLetterica18Russian": Letterica18,
            c"GetFontGraffiti32Russian": Graffiti32, c"GetFontGraffiti50Russian": Graffiti50, c"GetFontLetterica25": Letterica25
        ],
    );
    Whole::<Font>::new(c"CGameFont").constants(&[(c"alLeft", 0), (c"alRight", 1), (c"alCenter", 2)]).register(l, None);
}

/// `fit_in_rect`: puts a window beside the cursor, inside of `area`. False: there is no room.
unsafe fn fit(w: Control, area: &Rect, border: f32, left_if_wide: f32) -> bool {
    let mut cursor = page::cursor();
    if page::is_wide() {
        cursor.x -= left_if_wide;
    }
    place_hint(w.size(), area, border, cursor).map(|at| w.place(at)).is_some()
}

unsafe fn plain(l: *mut State) {
    type P = *mut Plain;
    fn it(p: P) -> Control {
        // SAFETY: it is a window.
        Control::of(Kind::Window, unsafe { face(p) })
    }
    macro_rules! casts {
        ($($name:literal: $class:ty $(, $shown:ident)?;)*) => {
            vec![$(($name, vec![overload(|p: P| casts!(@give cast::<$class>(p) $(, $shown)?))])),*]
        };
        (@give $at:expr) => { Pointer($at) };
        // A script may have made it.
        (@give $at:expr, shown) => { Theirs($at) };
    }
    /// Null for null, and if it is not of this class
    unsafe fn cast<T: Window>(p: P) -> *mut T {
        if T::is(face(p)) { p.cast() } else { null_mut() }
    }
    Plain::made(c"CUIWindow")
        .functions(vec![
            (c"AttachChild", vec![overload(|p: P, child: Adopted<Plain>| done(it(p).attach(it(child.0))))]),
            (c"AttachChildKeepOwner", vec![overload(|p: P, child: Pointer<Plain>| done(it(p).attach(it(child.0))))]),
            (c"DetachChild", vec![overload(|p: P, child: Pointer<Plain>| done(it(p).detach(it(child.0))))]),
            (c"FindChild", vec![overload(|p: P, name: Text| window::<Plain>(native::face::xr_rs_window_find(face(p), name.0)))]),
            (c"SetAutoDelete", vec![overload(|p: P, on: bool| done(face(p).set_owned(on)))]),
            (c"IsAutoDelete", vec![overload(|p: P| face(p).is_owned())]),
            (c"IsCursorOverWindow", vec![overload(|p: *const Plain| face(p).is_under_cursor())]),
            (c"FocusReceiveTime", vec![overload(|p: *const Plain| f64::from(face(p).focus_time()))]),
            (c"GetAbsoluteRect", vec![overload(|p: P, to: Out<Rect>| done(*to.0 = face(p).on_screen()))]),
            (c"SetWndRect", vec![overload(|p: P, to: ByValue<Rect>| {
                face(p).set_pos(to.0.lt());
                face(p).set_size(to.0.size());
                Nothing
            })]),
            (c"SetWndPos", vec![overload(|p: P, to: ByValue<Vec2>| done(face(p).set_pos(to.0)))]),
            (c"SetWndSize", vec![overload(|p: P, to: ByValue<Vec2>| done(face(p).set_size(to.0)))]),
            // Scripts see how it moves on.
            (c"GetWndPos", vec![overload(|p: P| Constant(face(p).pos_at()))]),
            (c"GetWidth", vec![overload(|p: *const Plain| face(p).size().x)]),
            (c"GetHeight", vec![overload(|p: *const Plain| face(p).size().y)]),
            (c"Enable", vec![overload(|p: P, on: bool| done(it(p).enable(on)))]),
            (c"IsEnabled", vec![overload(|p: P| face(p).is_enabled())]),
            (c"Show", vec![overload(|p: P, on: bool| done(it(p).show(on)))]),
            (c"IsShown", vec![marked(IS_SHOWN, overload(|p: P| face(p).is_shown()))]),
            (c"SetHideLock", vec![overload(|p: P, on: bool| {
                face(p).lock_hidden(on);
                if on {
                    it(p).show(false);
                }
                Nothing
            })]),
            (c"GetHideLock", vec![overload(|p: *const Plain| face(p).is_locked_hidden())]),
            (c"SetMouseCapture", vec![overload(|p: P, on: bool| done(native::face::xr_rs_window_follow_mouse(face(p), on)))]),
            (c"IsMouseCapturer", vec![overload(|p: P| mouse_holder() == face(p))]),
            (c"EnableClip", vec![overload(|p: P, on: bool| done(native::face::xr_rs_window_clip(face(p), on)))]),
            (c"IsClipEnabled", vec![overload(|p: *const Plain| face(p).is_clipped())]),
            (c"SetClipRect", vec![overload(|p: P, to: ByValue<Rect>| done(native::face::xr_rs_window_clip_to(face(p), &to.0)))]),
            (c"ResetClipRect", vec![overload(|p: P| done(face(p).forget_clip()))]),
            (c"Update", vec![marked(UPDATE, overload(|p: P| done(it(p).update())))]),
            (c"WindowName", vec![overload(|p: P| Text(native::face::xr_rs_window_name(face(p))))]),
            (c"SetWindowName", vec![overload(|p: P, name: Text| done(native::face::xr_rs_window_set_name(face(p), name.0)))]),
            (c"SetPPMode", vec![overload(|p: P| done(native::face::xr_rs_window_after_effects(face(p), true)))]),
            (c"ResetPPMode", vec![overload(|p: P| done(native::face::xr_rs_window_after_effects(face(p), false)))]),
        ])
        .functions(casts! {
            c"cast_3tButton": ThreeLooks;
            c"cast_ActorMenu": PlayerMenu;
            c"cast_BinocularsVision": Vision;
            c"cast_Button": Button;
            c"cast_CheckButton": Check;
            c"cast_ComboBox": ComboBox;
            c"cast_CustomEdit": Typing;
            c"cast_CustomSpin": Spin;
            c"cast_DialogWnd": Dialog;
            c"cast_EditBox": Field;
            c"cast_FrameLineWnd": Line;
            c"cast_FrameWindow": Frame;
            c"cast_Hint": Hint;
            c"cast_HudStatesWnd": StatesWindow;
            c"cast_ListBox": Rows;
            c"cast_ListBoxItem": Row, shown;
            c"cast_ListBoxItemMsgChain": MessageRow, shown;
            c"cast_MMShniaga": Wheel;
            c"cast_MainIngameWnd": Display;
            c"cast_MapInfo": MapInfo;
            c"cast_MessageBox": Message;
            c"cast_MessageBoxEx": MessageDialog;
            c"cast_MessagesWindow": Messages;
            c"cast_MotionIcon": MotionIcon;
            c"cast_PdaWnd": Pda;
            c"cast_ProgressBar": Bar;
            c"cast_PropertiesBox": Menu;
            c"cast_ScriptWnd": ScriptDialog, shown;
            c"cast_ScrollView": List;
            c"cast_SleepStatic": Sleep;
            c"cast_SpinFlt": FloatSpin;
            c"cast_SpinNum": WholeSpin;
            c"cast_SpinText": NameSpin;
            c"cast_Static": Picture;
            c"cast_TabButton": Tab;
            c"cast_TabControl": Tabs;
            c"cast_TextWnd": Words;
            c"cast_TrackBar": Slider;
        })
        .register(l, None);

    // Both change the size as the class of the window does it.
    macro_rules! framed {
        ($name:literal, $class:ident, $kind:ident) => {
            $class::made($name)
                .derived_from::<Plain>(0)
                .functions(vec![
                    (c"SetWidth", vec![overload(|p: *mut $class, to: f32| done(Control::of(Kind::$kind, face(p)).set_width(to)))]),
                    (c"SetHeight", vec![overload(|p: *mut $class, to: f32| done(Control::of(Kind::$kind, face(p)).set_height(to)))]),
                ])
        };
    }
    framed!(c"CUIFrameWindow", Frame, Frame)
        .functions(vec![(c"SetColor", vec![overload(|p: *mut Frame, color: u32| done(Control::of(Kind::Frame, face(p)).frame_tint(color)))])])
        .register(l, None);
    framed!(c"CUIFrameLineWnd", Line, Line)
        .functions(vec![(c"SetColor", vec![overload(|p: *mut Line, color: u32| done(Control::of(Kind::Line, face(p)).frame_tint(color)))])])
        .register(l, None);
    framed!(c"UIHint", Hint, Hint)
        .functions(vec![
            (c"SetHintText", vec![overload(|p: *mut Hint, text: Text| done(Control::of(Kind::Hint, face(p)).text(said(text.0))))]),
            (c"GetHintText", vec![overload(|p: *const Hint| Text(native::face::xr_rs_window_hint_text(face(p))))]),
        ])
        .register(l, None);

    Whole::<Events>::new(c"ui_events")
        .constants(&[
            (c"WINDOW_LBUTTON_DOWN", 0),
            (c"WINDOW_RBUTTON_DOWN", 1),
            (c"WINDOW_LBUTTON_UP", 3),
            (c"WINDOW_RBUTTON_UP", 4),
            (c"WINDOW_MOUSE_MOVE", 6),
            (c"WINDOW_MOUSE_WHEEL_UP", 7),
            (c"WINDOW_MOUSE_WHEEL_DOWN", 8),
            (c"WINDOW_LBUTTON_DB_CLICK", 9),
            (c"WINDOW_KEY_PRESSED", 10),
            (c"WINDOW_KEY_RELEASED", 11),
            (c"WINDOW_KEYBOARD_CAPTURE_LOST", 14),
            (c"BUTTON_CLICKED", 17),
            (c"BUTTON_DOWN", 18),
            (c"TAB_CHANGED", 19),
            (c"CHECK_BUTTON_SET", 20),
            (c"CHECK_BUTTON_RESET", 21),
            (c"RADIOBUTTON_SET", 22),
            (c"SCROLLBOX_MOVE", 30),
            (c"SCROLLBAR_VSCROLL", 31),
            (c"SCROLLBAR_HSCROLL", 32),
            (c"LIST_ITEM_CLICKED", 35),
            (c"LIST_ITEM_SELECT", 36),
            (c"PROPERTY_CLICKED", 38),
            (c"MESSAGE_BOX_OK_CLICKED", 39),
            (c"MESSAGE_BOX_YES_CLICKED", 40),
            (c"MESSAGE_BOX_QUIT_WIN_CLICKED", 41),
            (c"MESSAGE_BOX_QUIT_GAME_CLICKED", 42),
            (c"MESSAGE_BOX_NO_CLICKED", 43),
            (c"MESSAGE_BOX_CANCEL_CLICKED", 44),
            (c"MESSAGE_BOX_COPY_CLICKED", 45),
            (c"EDIT_TEXT_COMMIT", 82),
            (c"MAIN_MENU_RELOADED", 87),
        ])
        .register(l, None);
}
// ---- dialogs ----

unsafe fn dialogs(l: *mut State) {
    unsafe fn all<'a>(holder: *mut Holder) -> &'a Dialogs {
        &*holder.cast()
    }
    Whole::<Holder>::new(c"CDialogHolder")
        .functions(vec![
            (c"AddDialogToRender", vec![overload(|p: *mut Holder, w: Pointer<Plain>| done(all(p).add(face(w.0))))]),
            (c"RemoveDialogToRender", vec![overload(|p: *mut Holder, w: Pointer<Plain>| done(all(p).remove(face(w.0))))]),
        ])
        .register(l, None);

    type D = *mut Dialog;
    Dialog::whole(c"CUIDialogWnd")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"ShowDialog", vec![marked(SHOW_DIALOG, overload(|p: D, hides_display: bool| done(show_dialog(p, hides_display))))]),
            (c"HideDialog", vec![marked(HIDE_DIALOG, overload(|p: D| done(hide_dialog(p))))]),
            (c"GetHolder", vec![overload(|p: D| Pointer(native::holder(face(p)).cast_mut().cast::<Holder>()))]),
            (c"AllowMovement", vec![overload(|p: D, on: bool| done(native::dialog_of(face(p)).moves = on))]),
            (c"AllowCursor", vec![overload(|p: D, on: bool| done(native::dialog_of(face(p)).has_cursor = on))]),
            (c"AllowCenterCursor", vec![overload(|p: D, on: bool| done(native::dialog_of(face(p)).centers_cursor = on))]),
            (c"AllowWorkInPause", vec![overload(|p: D, on: bool| done(native::dialog_of(face(p)).works_in_pause = on))]),
        ])
        .register(l, None);

    type S = *mut ScriptDialog;
    /// As the engine does it
    unsafe fn base(p: S) -> Base {
        native::below_script(face(p))
    }
    ScriptDialog::whole(c"CUIScriptWnd")
        .derived_from::<Dialog>(0)
        .adopted_by(Some(adopt::<ScriptDialog>))
        .made_for_script_by(|| |me| new_dialog(me).as_ptr().cast::<ScriptDialog>())
        .functions(vec![
            (c"AddCallback", vec![overload(|p: S, control: Text, event: i16, call: LuaFunction, me: Any| {
                done(answering(p).0.set(control, event, Function(Kept::of(call.l, call.at)), Kept::of(me.l, me.at)))
            })]),
            (c"Register", vec![overload(|p: S, child: Pointer<Plain>, name: Text| {
                native::face::xr_rs_window_set_name(face(child.0), name.0);
                Control::of(Kind::Window, face(child.0)).set_target(Control::of(Kind::Window, face(p)));
                Nothing
            })]),
            (c"OnKeyboard", vec![replaceable(overload(|p: S, key: i32, action: Choice| base(p).key(key, action.0)))]),
            (c"OnMouse", vec![replaceable(overload(|p: S, x: f32, y: f32, action: Choice| base(p).mouse(Vec2::new(x, y), action.0)))]),
            (c"OnMouseMoveRelative", vec![replaceable(overload(|_: S, _x: f32, _y: f32| Nothing))]),
            (c"Update", vec![marked(UPDATE, replaceable(overload(|p: S| done(base(p).update()))))]),
            (c"Dispatch", vec![replaceable(overload(|_: S, _a: i32, _b: i32| true))]),
            // What makes it by its class calls this.
            (c"_construct", vec![overload(|p: S| Theirs(p))]),
            // There was more to it once.
            (c"Load", vec![overload(|_: S, _layout: Text| true)]),
        ])
        .register(l, None);
}
struct Answered {
    control: Option<CString>,
    event: i16,
    call: Function,
    /// What it is called with, usually the dialog
    me: Kept,
}

/// What a dialog of a script does when something happens with its controls
#[derive(Default)]
struct Answers(RefCell<Vec<Answered>>, Cell<Option<u32>>);

unsafe fn name_of(name: *const c_char) -> Option<CString> {
    (!name.is_null()).then(|| CStr::from_ptr(name).into())
}

impl Answers {
    unsafe fn set(&self, control: Text, event: i16, call: Function, me: Kept) {
        let control = name_of(control.0);
        self.1.set(Some(registry::of(me.state()).id));
        let mut all = self.0.borrow_mut();
        match all.iter_mut().find(|a| a.control == control && a.event == event) {
            Some(there) => (there.call, there.me) = (call, me),
            None => all.push(Answered { control, event, call, me }),
        }
    }
}

impl Drop for Answers {
    fn drop(&mut self) {
        // After its Lua is closed there is nothing to give back.
        if self.1.get().is_some_and(|id| !registry::is_open(id)) {
            core::mem::forget(self.0.take());
        }
    }
}

/// The dialog itself
#[derive(Default)]
struct Answering(Answers);

unsafe fn answering(dialog: *mut ScriptDialog) -> Rc<Answering> {
    Control::of(Kind::Dialog, face(dialog)).own()
}
unsafe fn new_dialog(me: *mut Weak) -> Face {
    let w = native::make_with(Kind::Dialog, Held::new(Kind::Dialog, Rc::new(Answering::default())), 0.0);
    native::belongs_to_script(w, me);
    w
}

/// Asks the script, whose functions call those of the engine if they want to.
impl Own for Answering {
    fn what(&self) -> What {
        What::Script
    }
    unsafe fn update(&self, base: Base) {
        native::script_of(base.face()).call(c"Update", ())
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        native::script_of(base.face()).ask(c"OnKeyboard", (f64::from(key), f64::from(action)))
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        native::script_of(base.face()).ask(c"OnMouse", (at.x, at.y, f64::from(action)))
    }
    unsafe fn moved(&self, base: Base, by: Vec2) {
        native::script_of(base.face()).call(c"OnMouseMoveRelative", (by.x, by.y))
    }
    /// An error in what answers ends the game. The dialog may be gone afterwards.
    unsafe fn hear(&self, base: Base, from: Face, what: i32, data: *mut c_void) {
        let name = if from.is_none() { null() } else { native::face::xr_rs_window_name(from) };
        let name = (!name.is_null()).then(|| CStr::from_ptr(name));
        let known = self.0 .0.borrow().iter().find(|a| i32::from(a.event) == what && a.control.as_deref() == name).map(|a| (a.call.clone(), a.me.clone()));
        match known {
            Some((call, me)) => call.call((&me,)),
            None => base.hear(from, what, data),
        }
    }
}

// ---- pictures and texts ----

unsafe fn pictures(l: *mut State) {
    type P = *mut Picture;
    fn it(p: P) -> Control {
        // SAFETY: it is a picture.
        Control::of(Kind::Static, unsafe { face(p) })
    }
    unsafe fn pic<'a>(p: P) -> &'a mut Pic {
        &mut *native::face::xr_rs_window_picture(face(p))
    }
    unsafe fn look<'a>(p: P) -> &'a mut StaticLook {
        &mut *native::face::xr_rs_window_picture_look(face(p))
    }
    unsafe fn light<'a>(p: P) -> &'a mut Light {
        &mut *native::face::xr_rs_window_light(face(p))
    }
    /// Shows it like that, or as it is if it was shown like that.
    unsafe fn set_mode(p: P, mode: u32, on: bool) {
        let look = look(p);
        if on {
            look.mode = mode;
        } else if look.mode == mode {
            look.mode = StaticLook::NATIVE;
        } else {
            return;
        }
        pic(p).fit = if look.mode == StaticLook::COVER { COVER } else { FILL };
    }
    Picture::made(c"CUIStatic")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"SetTextureColor", vec![overload(|p: P, color: u32| done(it(p).tint(color)))]),
            (c"GetTextureColor", vec![overload(|p: *const Picture| f64::from(native::tint(face(p))))]),
            (c"AdjustHeightToText", vec![overload(|p: P| done(it(p).grow_to_text()))]),
            (c"AdjustWidthToText", vec![overload(|p: P| done(it(p).fit_width()))]),
            (c"TextControl", vec![overload(|p: P| Pointer(native::face::xr_rs_window_words(face(p)).cast::<Lines>()))]),
            (c"InitTexture", vec![overload(|p: P, name: Text| done(it(p).picture(said(name.0))))]),
            (c"InitTextureEx", vec![overload(|p: P, name: Text, shader: Text| done(native::face::xr_rs_window_load_with(face(p), name.0, shader.0)))]),
            (c"SetTextureRect", vec![overload(|p: P, part: Pointer<Rect>| done(pic(p).show_part(*part.0)))]),
            (c"GetTextureRect", vec![overload(|p: P| Constant(&pic(p).texture))]),
            (c"SetStretchTexture", vec![overload(|p: P, on: bool| done(set_mode(p, StaticLook::STRETCH, on)))]),
            (c"GetStretchTexture", vec![overload(|p: P| look(p).mode == StaticLook::STRETCH)]),
            (c"SetCoverTexture", vec![overload(|p: P, on: bool| done(set_mode(p, StaticLook::COVER, on)))]),
            (c"GetCoverTexture", vec![overload(|p: P| look(p).mode == StaticLook::COVER)]),
            (c"EnableHeading", vec![overload(|p: P, on: bool| done(look(p).is_turned = on))]),
            (c"GetHeading", vec![overload(|p: P| look(p).angle)]),
            (c"SetHeading", vec![overload(|p: P, angle: f32| done(look(p).angle = angle))]),
            (c"SetHeadingPivot", vec![overload(|p: P, at: Vec2, offset: Vec2, keeps_corner: bool| done(pic(p).turn_around(Some((at, offset, keeps_corner)))))]),
            (c"ResetHeadingPivot", vec![overload(|p: P| done(pic(p).turn_around(None)))]),
            (c"SetLineTo", vec![overload(|p: P, x1: f32, y1: f32, x2: f32, y2: f32, thickness: f32| {
                let line = LineTo::between(Vec2::new(x1, y1), Vec2::new(x2, y2), thickness);
                it(p).resize(line.size);
                if line.length != 0.0 {
                    it(p).place(line.pos);
                    (look(p).is_turned, look(p).angle) = (true, line.angle);
                }
                line.length
            })]),
            (c"SetConstHeading", vec![overload(|p: P, on: bool| done(look(p).keeps_turn = on))]),
            (c"GetConstHeading", vec![overload(|p: P| look(p).keeps_turn)]),
            (c"SetColorAnimation", vec![overload(|p: P, name: Text, how: u8, delay: f32| done(xr_rs_light_set(light(p), name.0, how.into(), delay)))]),
            (c"ResetColorAnimation", vec![overload(|p: P| done(xr_rs_light_restart(light(p), page::clock().real)))]),
            (c"RemoveColorAnimation", vec![overload(|p: P| done(xr_rs_light_out(light(p))))]),
            // These two do not say that there is a pivot.
            (c"SetOnlyHeadingPivot", vec![overload(|p: P, at: Vec2| done(pic(p).pivot = at))]),
            (c"GetOnlyHeadingPivot", vec![overload(|p: *const Picture| New(pic(p.cast_mut()).pivot))]),
            (c"SetOnlyHeadingOffset", vec![overload(|p: P, by: Vec2| done(pic(p).offset = by))]),
            (c"GetOnlyHeadingOffset", vec![overload(|p: *const Picture| New(pic(p.cast_mut()).offset))]),
        ])
        .register(l, None);

    type M = *mut Model;
    unsafe fn icon<'a>(p: M) -> &'a Icon {
        model_icon::icon(face(p))
    }
    Model::made(c"CUI3dStatic")
        .derived_from::<Picture>(0)
        .functions(vec![
            (c"SetObject", vec![overload(|p: M, object: Pointer<GameObject>| done(model_icon::show_object(face(p), object.0.cast())))]),
            (c"SetVisual", vec![overload(|p: M, name: Text| done(xr_rs_icon_model(icon(p), name.0)))]),
            (c"SetRotation", vec![overload(|p: M, x: f32, y: f32, z: f32| done(xr_rs_icon_turn(icon(p), x, y, z)))]),
            (c"SetScale", vec![overload(|p: M, scale: f32| done(xr_rs_icon_scale(icon(p), scale)))]),
        ])
        .register(l, None);
    Sleep::made(c"CUISleepStatic").derived_from::<Picture>(0).register(l, None);
}

unsafe fn texts(l: *mut State) {
    unsafe fn block<'a>(lines: *mut Lines) -> &'a mut Block {
        &mut *native::face::xr_rs_words_block(&mut *lines.cast())
    }
    type L = *mut Lines;
    Whole::<Lines>::new(c"CUILines")
        .functions(vec![
            (c"SetFont", vec![overload(|p: L, font: Pointer<Font>| done(native::face::xr_rs_words_set_font(&mut *p.cast(), font.0.cast())))]),
            (c"SetText", vec![overload(|p: L, text: Text| done(native::face::xr_rs_words_say(&mut *p.cast(), text.0, false)))]),
            (c"SetTextST", vec![overload(|p: L, name: Text| done(native::face::xr_rs_words_say(&mut *p.cast(), name.0, true)))]),
            (c"GetText", vec![overload(|p: L| Text(native::face::xr_rs_words_said(&*p.cast())))]),
            (c"SetElipsis", vec![overload(|p: L, on: bool| done(block(p).end_with_dots(on)))]),
            (c"SetTextColor", vec![overload(|p: L, color: u32| done(block(p).paint(color)))]),
        ])
        .register(l, None);

    type P = *mut Words;
    unsafe fn of(p: P) -> L {
        native::face::xr_rs_window_words(face(p)).cast()
    }
    Words::made(c"CUITextWnd")
        .derived_from::<Plain>(0)
        .functions(vec![
            (c"AdjustHeightToText", vec![overload(|p: P| done(Control::of(Kind::Text, face(p)).grow_to_text()))]),
            (c"AdjustWidthToText", vec![overload(|p: P| done(Control::of(Kind::Text, face(p)).fit_width()))]),
            (c"SetText", vec![overload(|p: P, text: Text| done(native::face::xr_rs_words_say(&mut *of(p).cast(), text.0, false)))]),
            (c"SetTextST", vec![overload(|p: P, name: Text| done(native::face::xr_rs_words_say(&mut *of(p).cast(), name.0, true)))]),
            (c"GetText", vec![overload(|p: P| Text(native::face::xr_rs_words_said(&*of(p).cast())))]),
            (c"SetFont", vec![overload(|p: P, font: Pointer<Font>| done(native::face::xr_rs_words_set_font(&mut *of(p).cast(), font.0.cast())))]),
            (c"GetFont", vec![overload(|p: P| Pointer(native::face::xr_rs_words_font(&*of(p).cast()).cast::<Font>()))]),
            (c"SetTextColor", vec![overload(|p: P, color: u32| done(block(of(p)).paint(color)))]),
            (c"GetTextColor", vec![overload(|p: P| f64::from(block(of(p)).color))]),
            (c"SetTextComplexMode", vec![overload(|p: P, on: bool| done(block(of(p)).be_complex(on)))]),
            (c"SetTextAlignment", vec![overload(|p: P, to: Choice| done(block(of(p)).align = to.0 as u32))]),
            (c"SetVTextAlignment", vec![overload(|p: P, to: Choice| done(block(of(p)).align_vertically = to.0 as u32))]),
            (c"SetEllipsis", vec![overload(|p: P, on: bool| done(block(of(p)).end_with_dots(on)))]),
            (c"SetTextOffset", vec![overload(|p: P, x: f32, y: f32| done(block(of(p)).offset = Vec2::new(x, y)))]),
            (c"GetTextWidth", vec![overload(|p: P, per_line: bool| native::face::xr_rs_words_width(&*of(p).cast(), per_line))]),
            (c"GetTextHeight", vec![overload(|p: P, per_line: bool| native::face::xr_rs_words_height(&mut *of(p).cast(), per_line))]),
            (c"GetTextSize", vec![overload(|p: P, width_per_line: bool, height_per_line: bool| {
                New(Vec2::new(native::face::xr_rs_words_width(&*of(p).cast(), width_per_line), native::face::xr_rs_words_height(&mut *of(p).cast(), height_per_line)))
            })]),
        ])
        .register(l, None);
}
