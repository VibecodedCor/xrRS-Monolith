//! The windows themselves: what a window is ([`Body`]) and what it does when nobody has said otherwise. From `UIWindow.cpp`,
//! `UIStatic.cpp`, `UILines.cpp`, `UIFrameWindow.cpp`, `UIFrameLineWnd.cpp`, `UIProgressBar.cpp`, `UIProgressShape.cpp`, `UIHint.cpp`,
//! `UIAnimatedStatic.cpp`, `UILanimController.cpp`, `UIDialogWnd.cpp` and the controls above them in `src/xrGame/ui`.
//!
//! A window has a [`Node`](super::window_tree::Node) and a [`Body`]. Each function is asked of the last [`Own`] that the window has, which can
//! hand it on to the one before, and at the end to what windows of its kind do. All of them are made here ([`make`]) and end here
//! ([`delete`]); for C++ `CUIWindow` is only a name for where they are.
//!
//! [`words`] is its text, [`picture`] what it shows, [`table`] what [`super::page`] and the others call, [`reading`] what layout
//! files say, and [`face`] what C++ calls.
//!
//! Any function of the game or of another window may delete or change windows. So nothing here holds a reference into a body over
//! such a call.

#![allow(clippy::missing_safety_doc)]

pub mod face;
pub mod map_face;
mod picture;
mod reading;
pub(crate) mod table;
pub(crate) use table::connect;
mod words;

use super::model_icon;
use super::gauges::{Gauge, Scale};
use super::hints::{self, Whose};
use super::lights::{self, Light};
use super::message_box::{self, MessageBox};
use super::open_dialogs::Dialogs;
use super::own::{Base, Held, Own, What};
use super::{game_windows, main_menu};
use super::page::{self, clock, Control, File, Font, Kind, Name};
use super::screen::{self, OnTop};
use super::shared::Turns;
use super::window::place_hint;
use super::window_tree::{self as tree, Attached, Event, Face, Then};
use super::{button, check_box, combo_box, edit_box, list_box, pop_up, scroll, spin, tab_button, tab_row, track_bar};
use crate::handles::Sound;
use crate::math::{Rect, Vec2};
use crate::rules::pictures::{Film, Night};
use crate::scripts::bind::weak::Weak;
use crate::scripts::calls::Script;
use crate::text_and_console::settings;
use crate::text_and_console::xml_tree::Node;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering};
pub use picture::Shader;
use picture::{BarPicture, FramePicture, Picture};
use std::ffi::CString;
use words::Words;

fn say(parts: &[&[u8]]) {
    settings::say(parts.concat());
}

pub(crate) use crate::things::settings;
pub(crate) use crate::typing::keyboard;
/// All lines of texts are made again, as the screen is another one.
pub fn screen_changed() {
    words::screen_changed();
}
/// `InitTextureEx` of a `Static`
pub unsafe fn load_picture(w: Face, name: &CStr, shader: &CStr) {
    picture::load(w, name.as_ptr(), Some(shader.as_ptr()));
}
/// The raw `ref_shader` of a picture, or null
pub unsafe fn shader_of(w: Face) -> *mut c_void {
    picture(w).shader.raw()
}
/// The part of its texture that a picture shows
pub unsafe fn picture_part(w: Face) -> Rect {
    picture(w).pic.texture
}
pub unsafe fn has_picture(w: Face) -> bool {
    (*body(w)).picture.is_some()
}
pub unsafe fn name_of(w: Face) -> Name {
    name(w).as_ptr()
}
/// What a control of this kind draws, whatever is derived from it
pub unsafe fn draw_as_kind(w: Face) {
    here::draw(w);
}
/// Of the picture of a `Static`
pub unsafe fn tint(w: Face) -> u32 {
    picture(w).pic.color
}
/// Of a list that scrolls, what can be seen of it
pub unsafe fn list_seen(w: Face) -> Option<Rect> {
    is(kind(w), Kind::List).then(|| {
        let mut to = Rect::default();
        scroll::xr_rs_list_visible(held(w), w, &mut to);
        to
    })
}
pub unsafe fn update(w: Face) {
    top::update(w);
}
/// When all others are drawn
pub unsafe fn draw_above(w: Face) {
    let above = if kind(w) == Kind::Combo { combo_box::xr_rs_combo_above(held(w)) } else { w };
    if !above.is_none() {
        top::draw(above);
    }
}
/// The cursor stays where it is when the dialog opens.
pub unsafe fn keep_cursor(w: Face) {
    dialog(w).centers_cursor = false;
}

/// A dialog. `XrRsDialogAllows` is its first part, which scripts change.
#[repr(C)]
pub struct Dialog {
    pub(crate) works_in_pause: bool,
    /// The player may move.
    pub(crate) moves: bool,
    pub(crate) has_cursor: bool,
    pub(crate) centers_cursor: bool,
    /// Those that it is among while it is open, or null
    pub(super) holder: *const Dialogs,
}

/// `UIHint`
struct Hint {
    frame: Face,
    text: Face,
    is_seen: bool,
    border: f32,
}

/// A bar with what fills it and what is behind that
struct Bar {
    gauge: Gauge,
    filling: Face,
    back: Face,
}

/// Two bars, for a value and one to compare it with, and how the first is painted if it is less or more
struct Bars {
    all: [Face; 2],
    colors: [u32; 2],
}

/// The picture that `CUISleepStatic` shows where the day begins again
#[derive(Default)]
struct Sleep {
    picture: Picture,
}

/// What only some kinds have
enum Part {
    None,
    Frame(FramePicture),
    Line(BarPicture),
    Bar(Bar),
    Bars(Bars),
    Hint(Hint),
    Scale { scale: Scale, has_text: bool },
    Dialog(Dialog),
    Film(Film),
    Sleep(Sleep),
    MessageBox(*mut MessageBox),
}

/// All of a window that is not in its node
pub struct Body {
    kind: Kind,
    /// The object that a script has made of it, if a script has made it and can replace its functions
    script: Script,
    is_chosen: bool,
    name: Option<CString>,
    /// Who goes through its children or changes them
    turns: Turns,
    /// Who answers for it: as classes that are derived from each other. The last one is asked first.
    owns: Vec<*mut Held>,
    /// Of a `Static`
    picture: Option<Box<Picture>>,
    /// Of `Text`, and of a `Static` as soon as somebody asks for it
    words: Option<Box<Words>>,
    /// Paints it
    light: Light,
    /// Turns and stretches it, from the size that it had
    swing: Light,
    swing_size: Vec2,
    part: Box<Part>,
    /// For the cursor, and for a click
    sounds: [Option<Sound>; 2],
    /// It gets a turn after all other windows.
    on_top: Option<OnTop>,
}

/// What is at the place of a window. `CUIWindow`
#[repr(C)]
struct Memory {
    _spare: usize,
    node: tree::Node,
    body: *mut Body,
}

impl Memory {
    fn new() -> Memory {
        Memory { _spare: 0, node: tree::Node::new(), body: null_mut() }
    }
}

const BODY_AT: usize = core::mem::offset_of!(Memory, body);
const _: () = assert!(core::mem::offset_of!(Memory, node) == 8 && BODY_AT == 168);

/// How a kind is derived from another
fn parent(kind: Kind) -> Option<Kind> {
    use Kind::*;
    Some(match kind {
        Window => return None,
        Static | Text | Frame | Bars | List | Line | Bar | Hint | ScrollBar | Dragged | Fading | Dialog | Combo | TrackBar | Spin | Tabs => Window,
        PlainButton | TextField | Scale | MessageBox | Animated | Sleep | Model => Static,
        Button => PlainButton,
        Check | Tab => Button,
        Arrow | Radio => Tab,
        Edit => TextField,
        FixedList | ListBox => List,
        Row => Line,
        MessageRow => Row,
        PopUp => Frame,
        SpinWhole | SpinFloat | SpinNames => Spin,
        FixedBar => ScrollBar,
    })
}
/// `kind` is `of`, or derived from it.
fn is(kind: Kind, of: Kind) -> bool {
    core::iter::successors(Some(kind), |&k| parent(k)).any(|k| k == of)
}

/// The body of a window. Only for windows that the game has, not for those of a test.
unsafe fn body(w: Face) -> *mut Body {
    *w.as_ptr().byte_add(BODY_AT).cast::<*mut Body>()
}
unsafe fn kind(w: Face) -> Kind {
    (*body(w)).kind
}
/// Null: it has none, or one that is empty
unsafe fn name<'a>(w: Face) -> &'a CStr {
    (*body(w)).name.as_deref().unwrap_or(c"")
}
unsafe fn said_name(text: Name) -> Option<CString> {
    (!text.is_null()).then(|| CStr::from_ptr(text).to_owned())
}
unsafe fn turn<'a>(w: Face) -> super::shared::Turn<'a> {
    (*body(w)).turns.take()
}
/// The picture of a `Static`
unsafe fn picture<'a>(w: Face) -> &'a mut Picture {
    (*body(w)).picture.as_mut().expect("a window without a picture was asked for it")
}
unsafe fn part<'a>(w: Face) -> &'a mut Part {
    &mut (*body(w)).part
}
macro_rules! parts {
    ($($name:ident: $part:ident($of:ty)),*) => {
        $(unsafe fn $name<'a>(w: Face) -> &'a mut $of {
            match part(w) {
                Part::$part(it) => it,
                _ => panic!("another kind of window was asked for its {}", stringify!($name)),
            }
        })*
    };
}
parts!(frame: Frame(FramePicture), line: Line(BarPicture), bar: Bar(Bar), bars: Bars(Bars), hint: Hint(Hint), dialog: Dialog(Dialog), film: Film(Film), message: MessageBox(*mut MessageBox));

/// What answers for it as the last one, or null
pub unsafe fn held(w: Face) -> *mut Held {
    (*body(w)).owns.last().copied().unwrap_or(null_mut())
}
/// What makes a button of it, below what makes a tab or a box of that
unsafe fn held_button(w: Face) -> *mut Held {
    (*body(w)).owns.first().copied().unwrap_or(null_mut())
}

// ---- who is asked ----

type Who = (super::shared::Rc<dyn Own>, Base);

unsafe fn who(held: *mut Held, w: Face) -> Who {
    ((*held).1.clone(), Base::of(Control::of(Kind::Window, w), (*held).0))
}
unsafe fn last(w: Face) -> Option<Who> {
    (*body(w)).owns.last().map(|&held| who(held, w))
}
/// What the one that is derived from `kind` calls `inherited`, or the kind itself
unsafe fn below(kind: Kind, w: Face) -> Result<Who, Kind> {
    let owns = &(*body(w)).owns;
    match owns.iter().position(|&held| (*held).0 == kind) {
        Some(i) if i > 0 => Ok(who(owns[i - 1], w)),
        _ => Err(kind),
    }
}
/// For each function: `top` asks the window, `here` is the same without the signature that the tree has, and `base` what an [`Own`] calls so.
macro_rules! asked {
    ($($name:ident($($arg:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        mod here { use super::*; $(pub unsafe fn $name(w: Face, $($arg: $t),*) $(-> $r)? {
            match last(w) { Some((own, base)) => own.$name(base, $($arg),*), None => plain::$name(kind(w), w, $($arg),*) }
        })* }
        mod base { use super::*; $(pub unsafe fn $name(kind: Kind, w: Face, $($arg: $t),*) $(-> $r)? {
            match below(kind, w) { Ok((own, base)) => own.$name(base, $($arg),*), Err(kind) => plain::$name(kind, w, $($arg),*) }
        })* }
    };
}
asked! {
    show(shown: bool);
    enable(on: bool);
    draw();
    update();
    mouse(at: Vec2, action: i32) -> bool;
    double_click() -> bool;
    focus(received: bool);
    hear(from: Face, what: i32, data: *mut c_void);
    scroll(wheel: i32);
    key(key: i32, action: i32) -> bool;
    held_key(key: i32) -> bool;
    press(button: i32) -> bool;
    stretch(is_height: bool, length: f32);
    reset();
}
mod top {
    use super::*;
    pub unsafe fn show(w: Face, shown: bool) {
        here::show(w, shown)
    }
    pub unsafe fn enable(w: Face, on: bool) {
        here::enable(w, on)
    }
    pub unsafe fn reset(w: Face) {
        here::reset(w)
    }
    pub unsafe extern "C-unwind" fn draw(w: Face) {
        here::draw(w)
    }
    pub unsafe extern "C-unwind" fn update(w: Face) {
        here::update(w)
    }
    pub unsafe extern "C-unwind" fn mouse(w: Face, x: f32, y: f32, action: i32) -> i32 {
        here::mouse(w, Vec2::new(x, y), action) as i32
    }
    pub unsafe extern "C-unwind" fn event(w: Face, event: Event, what: i32) -> i32 {
        super::event(w, event, what) as i32
    }
    pub unsafe extern "C-unwind" fn moved(w: Face, x: f32, y: f32) {
        super::moved(w, Vec2::new(x, y))
    }
    pub unsafe extern "C-unwind" fn focus(w: Face, received: i32) {
        here::focus(w, received != 0)
    }
    pub unsafe extern "C-unwind" fn key(w: Face, key: i32, action: i32) -> i32 {
        super::any_key(w, key, action) as i32
    }
    pub unsafe extern "C-unwind" fn message(w: Face, from: Face, message: i32, data: *mut c_void) {
        here::hear(w, from, message, data)
    }
    pub unsafe extern "C-unwind" fn delete(w: Face) {
        super::delete(w)
    }
    pub unsafe extern "C-unwind" fn cursor(to: &mut Vec2) {
        *to = page::cursor();
    }
}
/// How the tree asks its windows
static TREE: tree::Calls = tree::Calls {
    cursor: top::cursor,
    draw: top::draw,
    update: top::update,
    mouse: top::mouse,
    event: top::event,
    moved: top::moved,
    focus: top::focus,
    key: top::key,
    message: top::message,
    delete: top::delete,
};

/// An action of a key that is still held
const STILL_HELD: i32 = -1;

unsafe fn any_key(w: Face, key: i32, action: i32) -> bool {
    if action == STILL_HELD { here::held_key(w, key) } else { here::key(w, key, action) }
}
unsafe fn event(w: Face, event: Event, what: i32) -> bool {
    match event {
        Event::Move => false,
        Event::Wheel => {
            here::scroll(w, what);
            false
        }
        Event::Down => here::press(w, super::own::LEFT_BUTTON + what),
        Event::DoubleClick => here::double_click(w),
    }
}
unsafe fn moved(w: Face, by: Vec2) {
    if let Some((own, base)) = last(w) {
        own.moved(base, by);
    }
}

// ---- what windows do ----

/// What a class of C++ did for its kind, without any [`Own`]
mod plain {
    use super::*;

    pub unsafe fn show(kind: Kind, w: Face, shown: bool) {
        if !(w.is_locked_hidden() && shown) {
            w.set_shown(shown);
            top::enable(w, shown);
        }
        if kind == Kind::Dialog && shown {
            reset_children(w);
        }
    }
    pub unsafe fn enable(_: Kind, w: Face, on: bool) {
        w.set_enabled(on);
    }
    pub unsafe fn reset(_: Kind, _: Face) {}
    pub unsafe fn scroll(_: Kind, _: Face, _: i32) {}
    pub unsafe fn press(_: Kind, _: Face, _: i32) -> bool {
        false
    }
    pub unsafe fn stretch(_: Kind, w: Face, is_height: bool, length: f32) {
        let old = w.size();
        w.set_size(if is_height { Vec2::new(old.x, length) } else { Vec2::new(length, old.y) });
    }
    pub unsafe fn double_click(_: Kind, w: Face) -> bool {
        w.tell(super::super::own::mouse::DOUBLE_CLICK, &TREE);
        false
    }
    pub unsafe fn focus(kind: Kind, w: Face, received: bool) {
        w.focus(received, if received { clock().now } else { 0 }, &TREE);
        if !received && is(kind, Kind::Static) {
            hints::leave(Whose::Picture, w);
        }
    }
    pub unsafe fn hear(kind: Kind, w: Face, from: Face, what: i32, data: *mut c_void) {
        if kind == Kind::MessageBox && what == super::super::own::button::CLICKED {
            message_box::xr_rs_message_box_click(*message(w), w, from);
        }
        let _turn = turn(w);
        w.message(from, what, data, &TREE);
    }
    pub unsafe fn mouse(_: Kind, w: Face, at: Vec2, mut action: i32) -> bool {
        let clock = clock();
        match w.mouse(at, &mut action, clock.real, clock.frame, &TREE) {
            Then::Refused => false,
            Then::Done => true,
            Then::Children => {
                let _turn = turn(w);
                w.mouse_children(action, &TREE)
            }
        }
    }
    pub unsafe fn key(kind: Kind, w: Face, key: i32, action: i32) -> bool {
        if kind == Kind::Dialog && !takes_keys(w) {
            return false;
        }
        w.key(key, action, &TREE) || {
            let _turn = turn(w);
            w.key_children(key, action, &TREE)
        }
    }
    pub unsafe fn held_key(kind: Kind, w: Face, key: i32) -> bool {
        self::key(kind, w, key, STILL_HELD)
    }

    pub unsafe fn draw(kind: Kind, w: Face) {
        let is = |of| super::is(kind, of);
        if kind == Kind::Sleep {
            picture(w).draw(None);
            if let Part::Sleep(s) = part(w) {
                s.picture.draw(None);
            }
        } else if kind == Kind::Scale {
            picture::draw_scale(w);
        } else if is(Kind::Static) {
            picture::draw_texture(w);
            draw_children(w);
            words::draw_text(w);
        } else if is(Kind::Text) {
            words::draw(w);
        } else if is(Kind::Frame) {
            if frame(w).look.is_shown {
                frame(w).draw(w);
            }
            draw_children(w);
        } else if is(Kind::Line) {
            if line(w).look.is_shown {
                line(w).draw(w);
            }
            draw_children(w);
        } else if is(Kind::Bar) {
            draw_bar(w);
        } else if is(Kind::Hint) {
            if hint(w).is_seen {
                let border = hint(w).border;
                fit_in_rect(w, &SCREEN, border, 0.0);
                draw_children(w);
            }
        } else {
            draw_children(w);
        }
    }
    unsafe fn draw_bar(w: Face) {
        let rect = w.on_screen();
        let (gauge, filling, back) = {
            let Bar { gauge, filling, back } = bar(w);
            (&*gauge, *filling, *back)
        };
        let clip = |to: &Rect, w: Face| screen::clipped(to, || top::draw(w));
        if gauge.has_background {
            clip(&rect, back);
        }
        if let Some(filled) = gauge.filled(rect.lt(), filling.pos(), w.size()) {
            clip(&filled, filling);
        }
    }

    pub unsafe fn update(kind: Kind, w: Face) {
        let is = |of| super::is(kind, of);
        match kind {
            // Nothing else that a picture does
            Kind::Animated => {
                if let Some(part) = film(w).play(clock().real) {
                    picture(w).pic.show_part(part);
                }
            }
            Kind::Sleep => picture::update_sleep(w),
            _ if is(Kind::Static) => {
                update_window(w);
                update_light(w);
                swing(w);
                if w.is_under_cursor() {
                    let words = picture(w).hint.clone();
                    hints::rest(Whose::Picture, w, &words, w.focus_time());
                }
            }
            _ if is(Kind::Text) => {
                assert!(w.children().is_empty(), "a text has other windows in it");
                update_light(w);
                update_window(w);
            }
            _ if is(Kind::Bar) => {
                update_window(w);
                let color = bar(w).gauge.glide((*crate::engine_device::data()).time.delta, w.size()).flatten();
                paint_bar(w, color);
            }
            Kind::Fading => {
                update_window(w);
                update_light(w);
            }
            _ => update_window(w),
        }
    }
}

const SCREEN: Rect = Rect::new(0.0, 0.0, 1024.0, 768.0);

/// Without a picture of its own
pub unsafe fn draw_children(w: Face) {
    if !w.children().is_empty() {
        let _turn = turn(w);
        w.draw(&TREE);
    }
}
/// Whether windows look for the cursor now
unsafe fn has_cursor() -> bool {
    let top = game_windows::now().map_or(Face::NONE, |w| w.dialogs().top());
    screen::xr_rs_cursor_is_shown() || !top.is_none() && !dialog(top).has_cursor
}
unsafe fn update_window(w: Face) {
    if has_cursor() {
        w.look_for_cursor(&TREE);
    }
    if !w.children().is_empty() {
        let _turn = turn(w);
        w.update(&TREE);
    }
    w.delete_detached(&TREE);
}
unsafe fn paint_bar(w: Face, color: Option<u32>) {
    if let Some(color) = color {
        picture(bar(w).filling).pic.color = color;
    }
}
unsafe fn set_bar(w: Face, value: f32, at_once: bool) {
    let color = bar(w).gauge.set(value, at_once, w.size());
    paint_bar(w, color);
}
unsafe fn fit_bar(w: Face) {
    let color = bar(w).gauge.fit(w.size());
    paint_bar(w, color);
}
unsafe fn set_bars(w: Face, now: f32, other: f32) {
    let to = super::hud::compared(now, other);
    let ([first, second], [less, more]) = {
        let it = bars(w);
        (it.all, it.colors)
    };
    let color = match to.how {
        1 => less,
        2 => more,
        _ => picture(bar(second).filling).pic.color,
    };
    picture(bar(first).filling).pic.color = color;
    set_bar(first, to.behind, false);
    set_bar(second, to.front, false);
}

/// The color animation of now
unsafe fn update_light(w: Face) {
    let light = &mut (*body(w)).light;
    let mut color = 0;
    if light.animation.is_null() || !lights::xr_rs_light_paint(light, clock().real, &mut color) {
        return;
    }
    let (flags, only_alpha) = (light.flags, light.flags & lights::ONLY_ALPHA != 0);
    if flags & lights::OF_PICTURE != 0 {
        paint_picture(w, color, only_alpha);
    }
    if flags & lights::OF_TEXT != 0 {
        paint_text(w, color, only_alpha);
    }
}
fn mixed(old: u32, new: u32, only_alpha: bool) -> u32 {
    if only_alpha { crate::math::color::subst_alpha(old, new) } else { new }
}
/// The color of the picture that it is itself, if it is one
unsafe fn tint_of<'a>(w: Face) -> Option<&'a mut u32> {
    let kind = kind(w);
    if is(kind, Kind::Static) {
        Some(&mut picture(w).pic.color)
    } else if is(kind, Kind::Frame) {
        Some(&mut frame(w).look.color)
    } else {
        None
    }
}
unsafe fn paint_picture(w: Face, color: u32, only_alpha: bool) {
    let paint = |w: Face| {
        if let Some(now) = tint_of(w) {
            *now = mixed(*now, color, only_alpha);
        }
    };
    if kind(w) == Kind::Fading {
        let _turn = turn(w);
        w.children().iter().for_each(|&child| paint(child));
    } else if is(kind(w), Kind::Static) {
        paint(w);
    }
}
unsafe fn paint_text(w: Face, color: u32, only_alpha: bool) {
    let kind = kind(w);
    if kind == Kind::Fading {
        let _turn = turn(w);
        w.children().iter().for_each(|&child| paint_text(child, color, only_alpha));
    } else if is(kind, Kind::Static) || is(kind, Kind::Text) {
        let words = words::of(w);
        words.block.paint(mixed(words.block.color, color, only_alpha));
    }
}
/// `SetColorAnimation`
unsafe fn set_light(w: Face, animation: Name, flags: u32, delay: f32) {
    let light = &mut (*body(w)).light;
    lights::xr_rs_light_set(light, animation, flags, delay);
    assert!(light.animation.is_null() || flags & (lights::OF_TEXT | lights::OF_PICTURE) != 0, "a color animation that colors nothing");
}
unsafe fn set_swing(w: Face, animation: Name, is_cyclic: bool) {
    lights::xr_rs_light_set(&mut (*body(w)).swing, animation, if is_cyclic { lights::CYCLIC } else { 0 }, 0.0);
    (*body(w)).swing_size = w.size();
}
unsafe fn swing(w: Face) {
    let light = &mut (*body(w)).swing;
    if light.animation.is_null() {
        return;
    }
    let (mut angle, mut size) = (0.0, 0.0);
    let at_first = (*body(w)).swing_size;
    if lights::xr_rs_light_swing(light, clock().now, &mut angle, &mut size) {
        let look = &mut picture(w).look;
        (look.is_turned, look.angle) = (true, angle);
        resize(w, Vec2::new(at_first.x * size, at_first.y * size));
    } else {
        resize(w, at_first);
    }
}

/// `SetWndSize`
/// What a [`Kind::MessageBox`] has in it
pub unsafe fn message_box_in(w: Face) -> *const MessageBox {
    *message(w)
}
/// From 0 to 1, of a [`Kind::Scale`]
pub unsafe fn set_scale(w: Face, value: f32) {
    if let Part::Scale { scale, .. } = part(w) {
        scale.value = value;
    }
}
unsafe fn resize(w: Face, size: Vec2) {
    let fits = match part(w) {
        Part::Frame(f) => {
            f.look.fit(size, screen::to_screen(Vec2::new(1.0, 1.0)))
        }
        _ => size,
    };
    w.set_size(fits);
    for i in 0.. {
        let Some(&held) = (&(*body(w)).owns).get(i) else { break };
        let (own, base) = who(held, w);
        own.resized(base, size);
    }
}

/// `UIHint::set_text`
unsafe fn set_hint(w: Face, text: Name) {
    let words = super::page::said(text);
    hint(w).is_seen = !words.is_empty();
    if words.is_empty() {
        return;
    }
    let (frame, text) = (hint(w).frame, hint(w).text);
    words::set(text, words);
    words::grow(text);
    resize(frame, Vec2::new(w.size().x, text.size().y + 20.0));
    resize(w, frame.size());
}
/// Where a hint goes, next to the cursor. False: nowhere in there
pub(super) unsafe fn fit_in_rect(w: Face, area: &Rect, border: f32, wide: f32) -> bool {
    let mut cursor = page::cursor();
    if screen::is_wide() {
        cursor.x -= wide;
    }
    let at = place_hint(w.size(), area, border, cursor);
    if let Some(at) = at {
        w.set_pos(at);
    }
    at.is_some()
}

/// `IR_process`
pub(super) unsafe fn takes_keys(w: Face) -> bool {
    let (holder, works_in_pause) = {
        let d = dialog(w);
        (d.holder, d.works_in_pause)
    };
    w.is_enabled() && (!holder.is_null() && (*holder).ignores_pause() || !crate::engine_device::is_paused() || works_in_pause)
}
/// What a dialog is allowed, and among which it is
pub(crate) unsafe fn dialog_of<'a>(w: Face) -> &'a mut Dialog {
    dialog(w)
}
/// Those that a dialog is among while it is open, or null
pub unsafe fn holder(w: Face) -> *const Dialogs {
    dialog(w).holder
}
/// `StopAnyMove`: whether the player stands still while this dialog is open
pub(super) unsafe fn stops_player(w: Face) -> bool {
    let own = held(w).as_ref().and_then(|held| held.1.stops_player());
    own.unwrap_or(!dialog(w).moves)
}
/// What the mouse does to a window at a place in it. Returns if it was for that one, as the next two.
pub(super) unsafe fn mouse(w: Face, at: Vec2, action: i32) -> bool {
    top::mouse(w, at.x, at.y, action) != 0
}
pub(super) unsafe fn reset(w: Face) {
    top::reset(w)
}
pub(super) unsafe fn key(w: Face, key: i32, action: i32) -> bool {
    top::key(w, key, action) != 0
}
pub(super) unsafe fn held_key(w: Face, key: i32) -> bool {
    here::held_key(w, key)
}

// ---- who is in it ----

unsafe fn keeps_parent(w: Face) {
    say(&[b"!CUIWindow::SetParent, ", name(w).to_bytes(), b" element is already attached to ", name(w.parent()).to_bytes()]);
}
unsafe fn attach(w: Face, child: Face) {
    assert!(!child.is_none(), "nothing is attached to a window");
    let attached = {
        let _turn = turn(w);
        w.attach(child)
    };
    match attached {
        Attached::Already => {
            say(&[b"!CUIWindow::AttachChild, ", name(child).to_bytes(), b" child element is already attached to ", name(w).to_bytes()]);
        }
        Attached::ButKeepsParent => keeps_parent(child),
        _ => {}
    }
}
unsafe fn detach(w: Face, child: Face) {
    assert!(!child.is_none(), "nothing is taken out of a window");
    let detached = {
        let _turn = turn(w);
        w.detach(child)
    };
    assert!(detached != Attached::NotHere, "a window is not in the one it is taken out of");
    if detached == Attached::ButKeepsParent {
        keeps_parent(child);
    }
}
unsafe fn detach_all(w: Face) {
    let _turn = turn(w);
    while let Some(&child) = w.children().last() {
        detach(w, child);
    }
}
unsafe fn each_child(w: Face, f: impl Fn(Face)) {
    let _turn = turn(w);
    for i in 0.. {
        let Some(&child) = w.children().get(i) else { break };
        f(child);
    }
}
unsafe fn reset_children(w: Face) {
    each_child(w, |child| top::reset(child));
}
/// `FindChild`. None finds one without a name.
pub(super) unsafe fn find(w: Face, name: Option<&CStr>) -> Option<Face> {
    if (*body(w)).name.as_deref() == name {
        return Some(w);
    }
    let _turn = turn(w);
    w.children().iter().find_map(|&child| find(child, name))
}
unsafe fn set_after_effects(w: Face, on: bool) {
    if on {
        w.set_after_effects(true);
        main_menu::draw_above(w, true);
        top::show(w, false);
    } else if w.has_after_effects() {
        main_menu::draw_above(w, false);
        w.set_after_effects(false);
    }
}
/// Set as soon as a window cuts off what is in it: until then nobody has to look for one.
static CUTS: AtomicBool = AtomicBool::new(false);

unsafe fn set_clipped(w: Face, on: bool) {
    w.set_clipped(on);
    if on {
        CUTS.store(true, Ordering::Relaxed);
    }
}
unsafe fn set_clip(w: Face, to: &Rect) {
    if to.x2 <= to.x1 || to.y2 <= to.y1 {
        let text = format!("!CUIWindow::SetClipRect called with an empty rect [{:.6},{:.6},{:.6},{:.6}]", to.x1, to.y1, to.x2, to.y2);
        say(&[text.as_bytes()]);
        return;
    }
    w.set_clip(*to);
}

/// The clock of the game, in ms
pub fn game_time() -> u64 {
    crate::the_game::clock()
}

// ---- how they come and go ----

/// A new one. `own`: answers for it, or null. `height`: of a row
pub unsafe fn make_with(kind: Kind, own: *mut Held, height: f32) -> Face {
    let w = Face::at(Box::into_raw(Box::new(Memory::new())).cast());
    begin(w, kind, own, height);
    w
}
pub unsafe fn make(kind: Kind) -> Face {
    make_with(kind, null_mut(), 0.0)
}
/// Nobody has it any more.
pub unsafe extern "C-unwind" fn delete(w: Face) {
    end(w);
    drop(Box::from_raw(w.as_ptr().cast::<Memory>()));
}
/// The window is as if it were deleted and another one made, but at the same place, as scripts keep that.
pub unsafe fn begin_anew(w: Face, kind: Kind, own: *mut Held) {
    end(w);
    w.as_ptr().cast::<Memory>().write(Memory::new());
    begin(w, kind, own, 0.0);
}
/// A script has made it, and may put functions in place of those of the window.
pub unsafe fn belongs_to_script(w: Face, me: *mut Weak) {
    (*body(w)).script = Script::new(me);
}
pub unsafe fn script_of<'a>(w: Face) -> &'a Script {
    &(*body(w)).script
}
/// The window as `kind`, or as what that is derived from, does it, whoever answers for it above that
pub unsafe fn below_script(w: Face) -> Base {
    Base::of(Control::of(Kind::Window, w), (*held(w)).0)
}
/// Which class of the game it is, for scripts
pub unsafe fn what(w: Face) -> What {
    held(w).as_ref().map_or(What::Plain, |held| held.1.what())
}
/// It is of this kind, or of one derived from it.
pub unsafe fn is_kind(w: Face, of: Kind) -> bool {
    is(kind(w), of)
}
unsafe fn push(w: Face, held: *mut Held) -> *mut Held {
    (*body(w)).owns.push(held);
    held
}

/// The body of a window that begins to live. `own`: answers for it, or null. `height`: of a row
unsafe fn begin(w: Face, kind: Kind, own: *mut Held, height: f32) {
    let is = |of| self::is(kind, of);
    let part = if is(Kind::Frame) {
        Part::Frame(FramePicture::default())
    } else if is(Kind::Line) {
        Part::Line(BarPicture::default())
    } else {
        match kind {
            Kind::Bar => Part::Bar(Bar { gauge: Gauge::default(), filling: Face::NONE, back: Face::NONE }),
            Kind::Bars => Part::Bars(Bars { all: [Face::NONE; 2], colors: [0; 2] }),
            Kind::Hint => Part::Hint(Hint { frame: Face::NONE, text: Face::NONE, is_seen: false, border: 0.0 }),
            Kind::Scale => Part::Scale { scale: Scale::default(), has_text: false },
            Kind::Dialog => Part::Dialog(Dialog { works_in_pause: false, moves: false, has_cursor: true, centers_cursor: true, holder: core::ptr::null() }),
            Kind::Animated => Part::Film(Film::default()),
            Kind::Sleep => Part::Sleep(Sleep::default()),
            Kind::MessageBox => Part::MessageBox(message_box::xr_rs_message_box_new()),
            _ => Part::None,
        }
    };
    let new = Body {
        kind,
        script: Script::NONE,
        is_chosen: false,
        name: None,
        turns: Turns::default(),
        owns: Vec::new(),
        picture: is(Kind::Static).then(Box::default),
        words: is(Kind::Text).then(Box::default),
        light: Light::default(),
        swing: Light::default(),
        swing_size: Vec2::ZERO,
        part: Box::new(part),
        sounds: [None, None],
        on_top: None,
    };
    w.as_ptr().byte_add(BODY_AT).cast::<*mut Body>().write(Box::into_raw(Box::new(new)));
    w.set_shown(true);
    w.set_enabled(true);
    build(w, kind, height);
    if !own.is_null() {
        push(w, own);
    }
}

unsafe fn build(w: Face, kind: Kind, height: f32) {
    let is = |of| self::is(kind, of);
    if is(Kind::PlainButton) {
        let own = push(w, button::xr_rs_button_new(is(Kind::Button)));
        button::xr_rs_button_build(own, w);
        let words = words::of(w);
        words.block.be_complex(false);
        (words.block.align, words.block.align_vertically) = (words::CENTER, words::MIDDLE);
        picture(w).look.is_shown = !is(Kind::Button);
    }
    match kind {
        Kind::Check => {
            check_box::xr_rs_check_build(push(w, check_box::xr_rs_check_new()), w);
            words::of(w).block.align = words::LEFT;
        }
        Kind::Tab | Kind::Radio | Kind::Arrow => {
            let own = push(w, tab_button::xr_rs_tab_new(kind == Kind::Arrow));
            tab_button::xr_rs_tab_build(own, held_button(w), w);
        }
        Kind::Edit | Kind::TextField => {
            edit_box::xr_rs_edit_build(push(w, edit_box::xr_rs_edit_new()), w);
            let words = words::of(w);
            words.block.align_vertically = words::MIDDLE;
            words.block.be_typed();
        }
        Kind::List | Kind::FixedList | Kind::ListBox => {
            use scroll::ListKind;
            let how = if kind == Kind::List { ListKind::Plain } else if kind == Kind::ListBox { ListKind::Rows } else { ListKind::FixedBar };
            scroll::xr_rs_list_build(push(w, scroll::xr_rs_list_new(how)), w);
        }
        Kind::Row | Kind::MessageRow => {
            list_box::xr_rs_row_build(push(w, list_box::xr_rs_row_new(kind == Kind::MessageRow)), w, height);
        }
        Kind::ScrollBar | Kind::FixedBar => scroll::xr_rs_bar_build(push(w, scroll::xr_rs_bar_new(kind == Kind::FixedBar)), w),
        Kind::PopUp => _ = push(w, pop_up::xr_rs_pop_up_new()),
        Kind::TrackBar => track_bar::xr_rs_track_bar_build(push(w, track_bar::xr_rs_track_bar_new()), w),
        Kind::Spin | Kind::SpinWhole | Kind::SpinFloat | Kind::SpinNames => {
            let shows = if kind == Kind::SpinFloat { spin::Shows::Float } else if kind == Kind::SpinNames { spin::Shows::Names } else { spin::Shows::Whole };
            spin::xr_rs_spin_build(push(w, spin::xr_rs_spin_new(shows)), w);
        }
        Kind::Tabs => tab_row::xr_rs_tabs_build(push(w, tab_row::xr_rs_tabs_new()), w),
        Kind::Combo => {
            combo_box::xr_rs_combo_build(push(w, combo_box::xr_rs_combo_new()), w);
            (*body(w)).on_top = Some(OnTop::new(w.as_ptr(), false));
        }
        Kind::Dragged => (*body(w)).on_top = Some(OnTop::new(w.as_ptr(), true)),
        Kind::Bar => {
            w.set_enabled(false);
            let [back, filling] = [make(Kind::Static), make(Kind::Static)];
            attach(w, back);
            attach(w, filling);
            (bar(w).back, bar(w).filling) = (back, filling);
        }
        Kind::Bars => {
            let all = [make(Kind::Bar), make(Kind::Bar)];
            attach(w, all[0]);
            attach(w, all[1]);
            bars(w).all = all;
        }
        Kind::Dialog => w.set_shown(false),
        Kind::Model => _ = push(w, model_icon::new(w)),
        _ => {}
    }
}

/// The window is about to be deleted.
unsafe fn end(w: Face) {
    let it = body(w);
    (*it).script = Script::NONE;
    while let Some(held) = (*it).owns.pop() {
        drop(Box::from_raw(held));
    }
    (*it).on_top = None;
    let inside = match &*(*it).part {
        Part::Bar(b) => [b.filling, b.back],
        Part::Bars(b) => [b.all[1], b.all[0]],
        _ => [Face::NONE; 2],
    };
    inside.into_iter().filter(|w| !w.is_none()).for_each(|w| top::delete(w));
    match &*(*it).part {
        Part::MessageBox(b) => message_box::xr_rs_message_box_free(*b),
        Part::Dialog(d) if !d.holder.is_null() => (*d.holder).receive_no_more(w),
        _ => {}
    }

    tree::release_mouse(w, true);
    if let Some(windows) = game_windows::now() {
        windows.dialogs().remove(w);
    }
    if !w.parent().is_none() && !w.is_owned() {
        detach(w.parent(), w);
    }
    if !w.children().is_empty() {
        detach_all(w);
    }
    if w.has_after_effects() {
        main_menu::draw_above(w, false);
    }
    w.lives_on();
    w.delete_detached(&TREE);
    drop(Box::from_raw(it));
}
