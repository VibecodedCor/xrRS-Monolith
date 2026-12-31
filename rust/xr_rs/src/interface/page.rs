//! What windows are made with. A window of the game is a Rust struct that holds its [`Control`]s: `build` makes
//! them from a [`Layout`] file, later functions fill them in. This is the only place that knows how to ask the
//! C++ controls, which stay as they are for scripts: [`Calls`], filled by `xr_rs_page.cpp`.
//!
//! A control belongs to its parent if it was made as [`Owner::Parent`], else to an [`Owned`].

#![allow(clippy::missing_safety_doc)]

use super::native;
use super::own::{Held, Own};
use super::screen;
use super::shared::Rc;
use super::window_tree::Face;
use super::xml;
use crate::configs;
use crate::line_edit::World;
use crate::math::{Rect, Vec2};
use crate::text_and_console::xml_files::{words_in, XmlFile};
use crate::text_and_console::xml_tree::Node;
use core::ffi::{c_char, c_void, CStr};
use core::mem::ManuallyDrop;
use core::ptr::null;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

/// `CUIXml`: a layout file
pub type File = *mut XmlFile;
/// `CGameFont`
pub type Font = *mut c_void;
pub type Name = *const c_char;

/// `XrRsPageKind`: the class of a control. Those that `CUIXmlInit` can read.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `CUIWindow`: only a place for others
    Window,
    /// `CUIStatic`: a picture with a text
    Static,
    /// `CUITextWnd`
    Text,
    /// `CUIFrameWindow`
    Frame,
    /// `CUIDoubleProgressBar`: a value and one to compare it with
    Bars,
    /// `CUIScrollView`: a list that scrolls
    List,
    /// `CUI3tButton`
    Button,
    /// `CUIEditBox`: to type in
    Edit,
    /// `CUIFrameLineWnd`
    Line,
    /// `CUIProgressBar`
    Bar,
    /// `UIHint`: a text in a frame, which hides without a text. It knows its place when it is drawn.
    Hint,
    /// `CUIProgressShape`: a round scale
    Scale,
    /// `CUICheckButton`
    Check,
    /// `CUIScrollBar`, upright. No layout file has it.
    ScrollBar,
    /// A `Window` that is in no other one and drawn after all of them, by itself. Only with an [`super::own::Own`]
    Dragged,
    /// `CUIColorAnimConrollerContainer`: a `Window` whose colors all come and go together. Only with an [`super::own::Own`]
    Fading,
    /// A `List` with a scroll bar whose knob always has the same size
    FixedList,
    /// `CUIListBox`: a `List` of `Row`s
    ListBox,
    /// `CUIListBoxItem`
    Row,
    /// `CUIPropertiesBox`: a menu that opens where the cursor is
    PopUp,
    /// `CUIScrollArrowButton`, only for [`super::tab_button`]
    Arrow,
    /// `CUIButton`, for what a `Button` does without its looks
    PlainButton,
    /// `CUIDialogWnd` that also works while the game is paused. Only with an [`super::own::Own`]
    Dialog,

    // ---- Of the engine and of scripts, no window of Rust is made of them ----
    /// `CUICustomEdit`: an `Edit` whose background is its own picture
    TextField,
    /// `CUIComboBox`
    Combo,
    /// `CUITrackBar`
    TrackBar,
    /// `CUICustomSpin`
    Spin,
    SpinWhole,
    SpinFloat,
    SpinNames,
    /// `CUITabControl`
    Tabs,
    /// `CUITabButton`
    Tab,
    /// `CUIRadioButton`
    Radio,
    /// `CUIMessageBox`
    MessageBox,
    /// `CUIAnimatedStatic`
    Animated,
    /// `CUISleepStatic`
    Sleep,
    /// `CUIListBoxItemMsgChain`: a `Row` that tells others that it was clicked
    MessageRow,
    /// `CUIFixedScrollBar`
    FixedBar,
    /// `CUI3dStatic`
    Model,
}

/// `IBState`: how a control looks
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Enabled,
    Disabled,
    Highlighted,
    Touched,
}

/// `XrRsPageMessage`: what controls tell each other. Those of `EUIMessages` that Rust sends
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    BoxOk,
    BoxYes,
    BoxNo,
    BoxCancel,
    BoxCopy,
    BoxQuitWindows,
    BoxQuitGame,
}

/// `XrRsPageCalls`
#[repr(C)]
pub struct Calls {
    // ---- layout files ----
    pub(super) read: unsafe extern "C-unwind" fn(File, path: Name, index: i32, Kind, Face),
    /// `InitAutoStaticGroup`: controls that nobody has to know
    pub(super) read_extras: unsafe extern "C-unwind" fn(File, path: Name, Face),
    pub(super) font: unsafe extern "C-unwind" fn(File, path: Name, color: &mut u32) -> Font,
    pub(super) color: unsafe extern "C-unwind" fn(File, path: Name, missing: u32) -> u32,

    // ---- windows ----
    pub(super) make: unsafe extern "C-unwind" fn(Kind) -> Face,
    /// The same, but it asks `held` what to do, and frees it. See [`super::own`]
    pub(super) make_own: unsafe extern "C-unwind" fn(Kind, held: *mut Held) -> Face,
    /// What such a control would do by itself
    pub(super) base_show: unsafe extern "C-unwind" fn(Kind, Face, bool),
    pub(super) base_draw: unsafe extern "C-unwind" fn(Kind, Face),
    pub(super) base_update: unsafe extern "C-unwind" fn(Kind, Face),
    pub(super) base_mouse: unsafe extern "C-unwind" fn(Kind, Face, x: f32, y: f32, action: i32) -> bool,
    pub(super) base_double_click: unsafe extern "C-unwind" fn(Kind, Face) -> bool,
    pub(super) base_focus: unsafe extern "C-unwind" fn(Kind, Face, received: bool),
    pub(super) base_hear: unsafe extern "C-unwind" fn(Kind, Face, from: Face, what: i32, data: *mut c_void),
    pub(super) base_scroll: unsafe extern "C-unwind" fn(Kind, Face, wheel: i32),
    /// `action`: -1 if it is still held
    pub(super) base_key: unsafe extern "C-unwind" fn(Kind, Face, key: i32, action: i32) -> bool,
    pub(super) base_press: unsafe extern "C-unwind" fn(Kind, Face, button: i32) -> bool,
    pub(super) base_enable: unsafe extern "C-unwind" fn(Kind, Face, bool),
    pub(super) base_stretch: unsafe extern "C-unwind" fn(Kind, Face, is_height: bool, f32),
    pub(super) base_reset: unsafe extern "C-unwind" fn(Kind, Face),
    /// What a `List`, `ListBox`, `Row` or `PopUp` was made with
    pub(super) held: unsafe extern "C-unwind" fn(Kind, Face) -> *const Held,
    /// The same if it is a `Row`, else null
    pub(super) held_row: unsafe extern "C-unwind" fn(Face) -> *const Held,
    pub(super) make_row: unsafe extern "C-unwind" fn(height: f32) -> Face,
    pub(super) drop: unsafe extern "C-unwind" fn(Face),
    pub(super) set_owner: unsafe extern "C-unwind" fn(Face, by_parent: bool),
    pub(super) attach: unsafe extern "C-unwind" fn(parent: Face, Face),
    pub(super) detach: unsafe extern "C-unwind" fn(parent: Face, Face),
    pub(super) detach_all: unsafe extern "C-unwind" fn(Face),
    /// All that the mouse does goes to `Face`, or no longer.
    pub(super) capture: unsafe extern "C-unwind" fn(parent: Face, Face, on: bool),
    /// The same for the keyboard
    pub(super) capture_keys: unsafe extern "C-unwind" fn(parent: Face, Face, on: bool),
    pub(super) show: unsafe extern "C-unwind" fn(Face, bool),
    pub(super) enable: unsafe extern "C-unwind" fn(Face, bool),
    pub(super) place: unsafe extern "C-unwind" fn(Face, &Vec2),
    pub(super) resize: unsafe extern "C-unwind" fn(Face, &Vec2),
    /// Its place is that of its middle.
    pub(super) center: unsafe extern "C-unwind" fn(Face),
    /// `SetWidth` or `SetHeight`, which some classes hear of
    pub(super) stretch: unsafe extern "C-unwind" fn(Face, is_height: bool, f32),
    /// The first `Static` with this name, itself or in it. None if another control has the name before
    pub(super) find_static: unsafe extern "C-unwind" fn(Face, name: Name) -> Face,
    pub(super) draw: unsafe extern "C-unwind" fn(Face),
    pub(super) update: unsafe extern "C-unwind" fn(Face),
    pub(super) reset_children: unsafe extern "C-unwind" fn(Face),
    pub(super) show_children: unsafe extern "C-unwind" fn(Face, bool),
    /// Who hears what the window has to tell
    pub(super) target: unsafe extern "C-unwind" fn(Face) -> Face,
    pub(super) set_target: unsafe extern "C-unwind" fn(Face, target: Face),
    /// `from` may be null.
    pub(super) send: unsafe extern "C-unwind" fn(to: Face, from: Face, Message),
    /// The same with a number of `EUIMessages`
    pub(super) tell: unsafe extern "C-unwind" fn(to: Face, from: Face, what: i32, data: *mut c_void),
    pub(super) name: unsafe extern "C-unwind" fn(Face, Name),
    /// Nobody else changes what is in it, or goes through it, until it is unlocked as often.
    pub(super) lock: unsafe extern "C-unwind" fn(Face),
    pub(super) unlock: unsafe extern "C-unwind" fn(Face),
    /// `SetSelected` and `GetSelected`, of `CUISelectable`
    pub(super) choose: unsafe extern "C-unwind" fn(Face, bool),
    pub(super) is_chosen: unsafe extern "C-unwind" fn(Face) -> bool,
    /// The one of a `List` and no other
    pub(super) choose_in_list: unsafe extern "C-unwind" fn(list: Face, Face),

    // ---- texts, of `Static` and `Text`, the first two also of `Edit`, the second of `Hint` ----
    pub(super) words_in: unsafe extern "C-unwind" fn(Kind, Face) -> Name,
    /// `is_name`: of a text in the table of texts
    pub(super) text: unsafe extern "C-unwind" fn(Kind, Face, Name, is_name: bool),
    pub(super) text_color: unsafe extern "C-unwind" fn(Kind, Face, u32),
    pub(super) text_offset: unsafe extern "C-unwind" fn(Kind, Face, &Vec2),
    pub(super) text_font: unsafe extern "C-unwind" fn(Kind, Face, Font),
    pub(super) font_in: unsafe extern "C-unwind" fn(Kind, Face) -> Font,
    pub(super) color_in: unsafe extern "C-unwind" fn(Kind, Face) -> u32,
    /// In the middle between top and bottom
    pub(super) text_in_middle: unsafe extern "C-unwind" fn(Kind, Face),
    pub(super) text_wraps: unsafe extern "C-unwind" fn(Kind, Face, bool),
    pub(super) text_is_secret: unsafe extern "C-unwind" fn(Kind, Face) -> bool,
    /// Adds to a place how far the text is away from the corner of its window.
    pub(super) text_starts: unsafe extern "C-unwind" fn(Kind, Face, &mut Vec2),
    /// Several lines, and colors within the text
    pub(super) text_is_complex: unsafe extern "C-unwind" fn(Kind, Face, bool),
    pub(super) grow_to_text: unsafe extern "C-unwind" fn(Kind, Face),
    pub(super) fit_width: unsafe extern "C-unwind" fn(Kind, Face),
    /// Only the alpha, all the time. Null: no more
    pub(super) text_blink: unsafe extern "C-unwind" fn(Face, Name),
    /// Its colors blink again from the start. Also of `Bar`
    pub(super) blink_again: unsafe extern "C-unwind" fn(Kind, Face),

    // ---- pictures, of `Static` ----
    pub(super) picture: unsafe extern "C-unwind" fn(Face, Name),
    /// `texture`: null for the one with all icons
    pub(super) picture_from: unsafe extern "C-unwind" fn(Face, texture: Name),
    /// This part, as large as the control
    pub(super) picture_part: unsafe extern "C-unwind" fn(Face, &Rect),
    pub(super) picture_size: unsafe extern "C-unwind" fn(Face, &Vec2),
    pub(super) show_picture: unsafe extern "C-unwind" fn(Face, bool),
    pub(super) has_picture: unsafe extern "C-unwind" fn(Face) -> bool,
    pub(super) picture_offset: unsafe extern "C-unwind" fn(Face, &Vec2),
    /// As large as the control, or as it is
    pub(super) stretch_picture: unsafe extern "C-unwind" fn(Face, bool),
    /// Fills the control, and what is too much is cut off.
    pub(super) cover_with_picture: unsafe extern "C-unwind" fn(Face),
    /// To this angle
    pub(super) turn: unsafe extern "C-unwind" fn(Face, f32),
    /// Lies on its side at this angle, turned around its lower left corner, or stands again
    pub(super) lay: unsafe extern "C-unwind" fn(Face, on: bool, angle: f32),
    pub(super) tint: unsafe extern "C-unwind" fn(Face, color: u32),
    /// Makes it come and go, over and over, as this animation says
    pub(super) blink: unsafe extern "C-unwind" fn(Face, animation: Name),

    // ---- `Line`, `Row` and `Frame`, only the first for `Frame` ----
    pub(super) frame_picture: unsafe extern "C-unwind" fn(Kind, Face, Name),
    /// Also of `Frame`
    pub(super) frame_tint: unsafe extern "C-unwind" fn(Kind, Face, color: u32),
    /// The pictures at its ends keep their shape.
    pub(super) frame_keeps_ends: unsafe extern "C-unwind" fn(Face),
    /// Or it stands
    pub(super) frame_lies: unsafe extern "C-unwind" fn(Face, bool),
    /// The line alone, even if it is hidden
    pub(super) frame_draw: unsafe extern "C-unwind" fn(Face),

    // ---- `Bar` and `Bars` ----
    pub(super) bar: unsafe extern "C-unwind" fn(Face, f32),
    pub(super) bars: unsafe extern "C-unwind" fn(Face, now: f32, other: f32),
    /// Takes parts of its look away
    pub(super) bar_without: unsafe extern "C-unwind" fn(Face, background: bool, gradient: bool),

    // ---- `List` ----
    pub(super) list_clear: unsafe extern "C-unwind" fn(Face),
    pub(super) list_add: unsafe extern "C-unwind" fn(Face, Face),
    /// It is not deleted, unless it belongs to the list.
    pub(super) list_remove: unsafe extern "C-unwind" fn(Face, Face),
    pub(super) list_to_begin: unsafe extern "C-unwind" fn(Face),
    pub(super) list_to_end: unsafe extern "C-unwind" fn(Face),
    /// The height of all that is in it
    pub(super) list_inner_height: unsafe extern "C-unwind" fn(Face) -> f32,
    pub(super) list_child_width: unsafe extern "C-unwind" fn(Face) -> f32,
    pub(super) list_at: unsafe extern "C-unwind" fn(Face) -> i32,
    pub(super) list_to: unsafe extern "C-unwind" fn(Face, i32),
    /// A turn of the wheel
    pub(super) list_step: unsafe extern "C-unwind" fn(Face, forwards: bool),
    /// The least that it can move
    pub(super) list_nudge: unsafe extern "C-unwind" fn(Face, forwards: bool),
    /// Something in it has another size now.
    pub(super) list_changed: unsafe extern "C-unwind" fn(Face),
    /// The window with all that is in it
    pub(super) list_inside: unsafe extern "C-unwind" fn(Face) -> Face,

    // ---- `ScrollBar` ----
    pub(super) scroll_init: unsafe extern "C-unwind" fn(Face, at: &Vec2, length: f32),
    /// Back to the begin of the range from 0 to `most`
    pub(super) scroll_range: unsafe extern "C-unwind" fn(Face, shown: bool, most: i32, step: i32),
    pub(super) scroll_at: unsafe extern "C-unwind" fn(Face) -> i32,
    pub(super) scroll_step: unsafe extern "C-unwind" fn(Face, forwards: bool),

    // ---- `Edit` ----
    /// Where the tab key leads
    pub(super) next_to_type: unsafe extern "C-unwind" fn(Face, next: Face),
    pub(super) type_here: unsafe extern "C-unwind" fn(Face, bool),

    // ---- `Button` and `Check` ----
    /// Its text's as long as nothing happens with it
    pub(super) button_color: unsafe extern "C-unwind" fn(Face, u32),
    /// Neither pressed nor checked, or as it is then
    pub(super) press: unsafe extern "C-unwind" fn(Face, bool),
    pub(super) is_pressed: unsafe extern "C-unwind" fn(Face) -> bool,
    pub(super) is_released: unsafe extern "C-unwind" fn(Face) -> bool,
    /// With the size of its picture
    pub(super) button_init: unsafe extern "C-unwind" fn(Face, at: &Vec2, size: &Vec2),
    /// The pictures for all looks: the name goes without the letter of the look.
    pub(super) button_picture: unsafe extern "C-unwind" fn(Face, Name),
    pub(super) button_look: unsafe extern "C-unwind" fn(Face, Look),
    /// For the cursor, or for a click
    pub(super) button_sound: unsafe extern "C-unwind" fn(Face, for_click: bool),
    /// Shown when the cursor rests on it. The name of a text
    pub(super) button_hint: unsafe extern "C-unwind" fn(Face, name: Name),
}

#[derive(Clone, Copy, Default)]
pub struct Clock {
    /// Milliseconds
    pub now: u32,
    pub frame: u32,
    /// Also counts while the game is paused
    pub real: u32,
    /// The time since the last frame
    pub step: u32,
}

static CALLS: AtomicPtr<Calls> = AtomicPtr::new(core::ptr::null_mut());

/// The engine tells its functions once, before there is a window.
#[no_mangle]
pub extern "C" fn xr_rs_page_calls(calls: &'static Calls) {
    CALLS.store(core::ptr::from_ref(calls).cast_mut(), Ordering::Release);
}

pub(super) fn ask() -> &'static Calls {
    // SAFETY: only xr_rs_page_calls puts something there, and that stays
    unsafe { CALLS.load(Ordering::Acquire).as_ref() }.expect("windows are made before the engine is there")
}

/// The text of the game, or an empty one for null. It must not be kept.
pub unsafe fn said<'a>(text: Name) -> &'a CStr {
    if text.is_null() {
        c""
    } else {
        CStr::from_ptr(text)
    }
}

/// A text from pieces, as long as the engine's buffer of `room` bytes had room for it
pub fn joined(pieces: &[&[u8]], room: usize) -> CString {
    let mut all = pieces.concat();
    all.truncate(room - 1);
    CString::new(all).expect("texts of the game have no zero inside")
}

/// A path in a layout file
fn path(parts: &[&CStr]) -> CString {
    CString::new(parts.iter().map(|p| p.to_bytes()).collect::<Vec<_>>().join(&b':')).expect("no zero inside")
}

// ---- layout files ----

/// An element of a file, or null
pub(super) unsafe fn node(file: File, path: Name, index: i32) -> *const Node {
    (*file).node(CStr::from_ptr(path), index)
}
/// Paths begin at `root` from now on, or at that of the file if it is null. Returns the one until now
pub(super) unsafe fn root_at(file: File, root: *const Node) -> *const Node {
    (*file).choose(root)
}

/// A layout file that is being read. Paths begin at its root, which may be moved into an element.
pub struct Layout(File);

/// An element, or none
#[derive(Clone, Copy)]
pub struct Element(*const Node);

/// Files that stay open, by their names
struct Kept(Vec<(CString, Layout)>);
// SAFETY: windows are made by one thread at a time.
unsafe impl Send for Kept {}
static KEPT: Mutex<Kept> = Mutex::new(Kept(Vec::new()));

/// A layout file that is read only the first time
pub unsafe fn kept(name: &CStr) -> ManuallyDrop<Layout> {
    let known = || KEPT.lock().unwrap_or_else(PoisonError::into_inner).0.iter().find(|(known, _)| **known == *name).map(|(_, layout)| layout.0);
    let file = known().unwrap_or_else(|| {
        // Scripts have a word in it, so nothing is locked.
        let layout = Layout::open(name);
        let file = layout.0;
        KEPT.lock().unwrap_or_else(PoisonError::into_inner).0.push((name.to_owned(), layout));
        file
    });
    Layout::lent(file)
}
/// It is read again the next time.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_layout_forget(name: Name) {
    let name = said(name);
    KEPT.lock().unwrap_or_else(PoisonError::into_inner).0.retain(|(known, _)| **known != *name);
}

impl Layout {
    /// Not an element: with it as the root, paths begin at that of the file.
    pub const ROOT: Element = Element(null());

    pub unsafe fn open(name: &CStr) -> Layout {
        super::layout::need_colors();
        Layout(Box::into_raw(Box::new(XmlFile::open(c"ui", name))))
    }
    /// A file that somebody else opened and closes
    pub fn lent(file: File) -> ManuallyDrop<Layout> {
        ManuallyDrop::new(Layout(file))
    }
    /// The same, which is closed here
    pub fn taken(file: File) -> Layout {
        Layout(file)
    }
    pub fn file(&self) -> File {
        self.0
    }
    /// The root of now. None: that of the file
    pub unsafe fn root(&self) -> Element {
        Element((*self.0).chosen())
    }
    pub unsafe fn set_root(&self, to: Element) {
        root_at(self.0, to.0);
    }
    pub unsafe fn element(&self, path: &CStr) -> Element {
        self.element_at(path, 0)
    }
    /// One of several with the same name
    pub unsafe fn element_at(&self, path: &CStr, index: i32) -> Element {
        Element((*self.0).node(path, index))
    }
    pub unsafe fn has_at(&self, path: &CStr, index: i32) -> bool {
        !self.element_at(path, index).0.is_null()
    }
    pub unsafe fn has(&self, path: &CStr) -> bool {
        !self.element(path).0.is_null()
    }
    /// The same for a path that goes on within an element
    pub unsafe fn has_in(&self, base: &CStr, name: &CStr) -> bool {
        self.has(&path(&[base, name]))
    }
    /// All elements with this name in one
    pub unsafe fn all_in(&self, element: Element, name: &CStr) -> Vec<Element> {
        if element.0.is_null() {
            return Vec::new();
        }
        self.within(element, || (0..).map(|i| self.element_at(name, i)).take_while(|e| !e.0.is_null()).collect())
    }
    /// Reads with this element as the root. Without it, the root is that of the file.
    pub unsafe fn within<R>(&self, element: Element, read: impl FnOnce() -> R) -> R {
        let old = root_at(self.0, element.0);
        let r = read();
        root_at(self.0, old);
        r
    }
    /// The text in an element. `None` if there is no element or nothing in it
    pub unsafe fn words(&self, path: &CStr) -> Option<&CStr> {
        self.words_of(self.element(path))
    }
    /// The same for an element that is already found
    pub unsafe fn words_of(&self, element: Element) -> Option<&CStr> {
        let words = words_in(element.0);
        (!words.is_null()).then(|| CStr::from_ptr(words))
    }
    pub unsafe fn font(&self, path: &CStr) -> (Font, u32) {
        let mut color = 0;
        ((ask().font)(self.0, path.as_ptr(), &mut color), color)
    }
    pub unsafe fn color(&self, path: &CStr, missing: u32) -> u32 {
        (ask().color)(self.0, path.as_ptr(), missing)
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        // SAFETY: open made it
        drop(unsafe { Box::from_raw(self.0) });
    }
}

impl Element {
    pub unsafe fn of(node: *const Node) -> Element {
        Element(node)
    }
    pub fn node(self) -> *const Node {
        self.0
    }
    pub fn none() -> Element {
        Element(core::ptr::null())
    }
    pub fn is_none(self) -> bool {
        self.0.is_null()
    }
}

impl xml::Node for Element {
    fn attribute(&self, name: &CStr) -> Option<&[u8]> {
        // SAFETY: the nodes live as long as the file is open, and nobody keeps an element longer
        unsafe {
            let node = self.0.as_ref()?;
            let found = (0..node.attribute_count as usize).map(|i| &*node.attributes.add(i)).find(|a| CStr::from_ptr(a.name) == name)?;
            (!found.value.is_null()).then(|| CStr::from_ptr(found.value).to_bytes())
        }
    }
}

// ---- controls ----

/// A control of the engine. It is only an address: whoever holds it knows that the control lives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    kind: Kind,
    face: Face,
}

/// All of these need a control that lives.
impl Control {
    /// A window that the engine has made
    pub fn of(kind: Kind, face: Face) -> Control {
        Control { kind, face }
    }
    /// In `parent`, which deletes it too
    pub unsafe fn new(kind: Kind, parent: Control) -> Control {
        let c = Control { kind, face: (ask().make)(kind) };
        (ask().attach)(parent.face, c.face);
        (ask().set_owner)(c.face, true);
        c
    }
    /// In no window yet. The one it is put into deletes it.
    pub unsafe fn alone(kind: Kind) -> Control {
        Owned::new(kind).to_parent()
    }
    /// In `parent`, and as the layout file has it
    pub unsafe fn from(layout: &Layout, path: &CStr, kind: Kind, parent: Control) -> Control {
        let c = Control::new(kind, parent);
        c.read(layout, path);
        c
    }
    /// The same if the file has it
    pub unsafe fn if_there(layout: &Layout, path: &CStr, kind: Kind, parent: Control) -> Option<Control> {
        if layout.has(path) {
            Some(Control::from(layout, path, kind, parent))
        } else {
            None
        }
    }
    pub unsafe fn read(self, layout: &Layout, path: &CStr) {
        self.read_at(layout, path, 0);
    }
    /// As one of several elements with the same name
    pub unsafe fn read_at(self, layout: &Layout, path: &CStr, index: i32) {
        (ask().read)(layout.0, path.as_ptr(), index, self.kind, self.face);
    }
    /// The same for a path that goes on within an element
    pub unsafe fn read_in(self, layout: &Layout, base: &CStr, name: &CStr) {
        self.read(layout, &path(&[base, name]));
    }
    pub unsafe fn read_extras(self, layout: &Layout, path: &CStr) {
        (ask().read_extras)(layout.0, path.as_ptr(), self.face);
    }

    pub fn kind(self) -> Kind {
        self.kind
    }
    pub fn face(self) -> Face {
        self.face
    }
    pub unsafe fn attach(self, child: Control) {
        (ask().attach)(self.face, child.face);
    }
    /// Whoever it is attached to deletes it.
    pub unsafe fn belongs_to_parent(self) {
        (ask().set_owner)(self.face, true);
    }
    pub unsafe fn detach(self, child: Control) {
        (ask().detach)(self.face, child.face);
    }
    /// All that the mouse does goes to `child`, or no longer.
    pub unsafe fn capture(self, child: Control, on: bool) {
        (ask().capture)(self.face, child.face, on);
    }
    /// The same for the keyboard
    pub unsafe fn capture_keys(self, child: Control, on: bool) {
        (ask().capture_keys)(self.face, child.face, on);
    }
    pub unsafe fn detach_all(self) {
        (ask().detach_all)(self.face);
    }
    pub unsafe fn show(self, shown: bool) {
        (ask().show)(self.face, shown);
    }
    pub unsafe fn is_shown(self) -> bool {
        self.face.is_shown()
    }
    pub unsafe fn enable(self, on: bool) {
        (ask().enable)(self.face, on);
    }
    /// A `Static` with this name: itself or one in it
    pub unsafe fn find_static(self, name: &CStr) -> Option<Control> {
        let face = (ask().find_static)(self.face, name.as_ptr());
        (!face.is_none()).then_some(Control { kind: Kind::Static, face })
    }
    pub unsafe fn draw(self) {
        (ask().draw)(self.face);
    }
    pub unsafe fn update(self) {
        (ask().update)(self.face);
    }
    pub unsafe fn reset_children(self) {
        (ask().reset_children)(self.face);
    }
    pub unsafe fn show_children(self, shown: bool) {
        (ask().show_children)(self.face, shown);
    }
    pub unsafe fn pos(self) -> Vec2 {
        self.face.pos()
    }
    pub unsafe fn size(self) -> Vec2 {
        self.face.size()
    }
    /// So that it is all in `area`. `left`: where the window begins that it is in
    pub unsafe fn place_at_cursor(self, area: &Rect, border: f32, left: f32) {
        super::native::fit_in_rect(self.face, area, border, left);
    }
    pub unsafe fn place(self, at: Vec2) {
        (ask().place)(self.face, &at);
    }
    /// Only up or down
    pub unsafe fn place_y(self, y: f32) {
        self.place(Vec2::new(self.pos().x, y));
    }
    pub unsafe fn resize(self, size: Vec2) {
        (ask().resize)(self.face, &size);
    }
    /// Its place is that of its middle.
    pub unsafe fn center(self) {
        (ask().center)(self.face);
    }
    pub unsafe fn set_width(self, width: f32) {
        (ask().stretch)(self.face, false, width);
    }
    pub unsafe fn set_height(self, height: f32) {
        (ask().stretch)(self.face, true, height);
    }

    /// The window that hears what this one has to tell
    pub unsafe fn target(self) -> Control {
        Control::of(Kind::Window, (ask().target)(self.face))
    }
    pub unsafe fn set_target(self, target: Control) {
        (ask().set_target)(self.face, target.face);
    }
    pub unsafe fn hear(self, from: Option<Control>, what: Message) {
        (ask().send)(self.face, from.map_or(Face::NONE, |c| c.face), what);
    }

    pub unsafe fn tell(self, from: Control, what: i32, data: *mut c_void) {
        (ask().tell)(self.face, from.face, what, data);
    }
    /// The same from one that may be missing
    pub unsafe fn tell_from(self, from: Option<Control>, what: i32, data: *mut c_void) {
        (ask().tell)(self.face, from.map_or(Face::NONE, |c| c.face), what, data);
    }
    /// Tells it to whoever hears this control, if there is one.
    pub unsafe fn tell_target(self, what: i32, data: *mut c_void) {
        let to = self.target();
        if !to.face.is_none() {
            to.tell(self, what, data);
        }
    }
    /// A dialog opens over the game or its menu.
    pub unsafe fn open_dialog(self, hides_display: bool) {
        super::open_dialogs::open(self.face, hides_display);
    }
    pub unsafe fn close_dialog(self) {
        super::open_dialogs::close(self.face);
    }
    /// The cursor stays where it is when the dialog opens.
    pub unsafe fn keep_cursor(self) {
        native::keep_cursor(self.face);
    }
    /// The control that it is in, or none
    pub unsafe fn parent(self) -> Option<Control> {
        let parent = self.face.parent();
        (!parent.is_none()).then_some(Control::of(Kind::Window, parent))
    }
    pub unsafe fn set_name(self, name: &CStr) {
        (ask().name)(self.face, name.as_ptr());
    }
    /// Nobody else changes or goes through what is in it as long as this is there.
    pub unsafe fn lock(self) -> Lock {
        (ask().lock)(self.face);
        Lock(self.face)
    }
    /// What it was made with. `T` has to fit its kind.
    pub unsafe fn own<T: Own>(self) -> Rc<T> {
        Held::own((ask().held)(self.kind, self.face))
    }

    /// `IsChild`
    pub unsafe fn has(self, child: Face) -> bool {
        self.face.is_child(child)
    }
    /// What answers for it
    pub unsafe fn held(self) -> *mut Held {
        (ask().held)(self.kind, self.face).cast_mut()
    }

    /// Its text, until it changes. May be null
    pub unsafe fn words(self) -> Name {
        (ask().words_in)(self.kind, self.face)
    }
    pub unsafe fn text(self, text: &CStr) {
        (ask().text)(self.kind, self.face, text.as_ptr(), false);
    }
    /// The text of this name
    pub unsafe fn named_text(self, name: &CStr) {
        (ask().text)(self.kind, self.face, name.as_ptr(), true);
    }
    pub unsafe fn text_color(self, color: u32) {
        (ask().text_color)(self.kind, self.face, color);
    }
    pub unsafe fn text_offset(self, by: Vec2) {
        (ask().text_offset)(self.kind, self.face, &by);
    }
    pub unsafe fn text_font(self, font: Font) {
        (ask().text_font)(self.kind, self.face, font);
    }
    pub unsafe fn text_is_complex(self, on: bool) {
        (ask().text_is_complex)(self.kind, self.face, on);
    }
    pub unsafe fn grow_to_text(self) {
        (ask().grow_to_text)(self.kind, self.face);
    }
    pub unsafe fn text_font_now(self) -> Font {
        (ask().font_in)(self.kind, self.face)
    }
    pub unsafe fn text_color_now(self) -> u32 {
        (ask().color_in)(self.kind, self.face)
    }
    pub unsafe fn text_in_middle(self) {
        (ask().text_in_middle)(self.kind, self.face);
    }
    pub unsafe fn text_is_secret(self) -> bool {
        (ask().text_is_secret)(self.kind, self.face)
    }
    /// Where the text begins, if the corner of the window is at `corner`
    pub unsafe fn text_starts(self, mut corner: Vec2) -> Vec2 {
        (ask().text_starts)(self.kind, self.face, &mut corner);
        corner
    }
    pub unsafe fn text_wraps(self, on: bool) {
        (ask().text_wraps)(self.kind, self.face, on);
    }
    /// As wide as its text
    pub unsafe fn fit_width(self) {
        (ask().fit_width)(self.kind, self.face);
    }
    /// Only its alpha, all the time
    pub unsafe fn text_blink(self, animation: Option<&CStr>) {
        (ask().text_blink)(self.face, animation.map_or(null(), CStr::as_ptr));
    }
    pub unsafe fn blink_again(self) {
        (ask().blink_again)(self.kind, self.face);
    }

    pub unsafe fn picture(self, name: &CStr) {
        (ask().picture)(self.face, name.as_ptr());
    }
    /// A part of a texture, or of the one with all icons, as large as the control
    pub unsafe fn icon(self, texture: Option<&CStr>, part: Rect) {
        self.picture_from(texture);
        self.picture_part(part);
        self.show_picture(true);
    }
    pub unsafe fn picture_from(self, texture: Option<&CStr>) {
        (ask().picture_from)(self.face, texture.map_or(null(), CStr::as_ptr));
    }
    pub unsafe fn picture_part(self, part: Rect) {
        (ask().picture_part)(self.face, &part);
    }
    pub unsafe fn tint(self, color: u32) {
        (ask().tint)(self.face, color);
    }
    pub unsafe fn blink(self, animation: &CStr) {
        (ask().blink)(self.face, animation.as_ptr());
    }
    pub unsafe fn picture_size(self, size: Vec2) {
        (ask().picture_size)(self.face, &size);
    }
    pub unsafe fn show_picture(self, shown: bool) {
        (ask().show_picture)(self.face, shown);
    }
    pub unsafe fn has_picture(self) -> bool {
        (ask().has_picture)(self.face)
    }
    pub unsafe fn picture_offset(self, by: Vec2) {
        (ask().picture_offset)(self.face, &by);
    }
    pub unsafe fn stretch_picture(self, on: bool) {
        (ask().stretch_picture)(self.face, on);
    }
    pub unsafe fn cover_with_picture(self) {
        (ask().cover_with_picture)(self.face);
    }
    pub unsafe fn turn(self, angle: f32) {
        (ask().turn)(self.face, angle);
    }

    /// Lies on its side at this angle, or stands
    pub unsafe fn lay(self, on: bool, angle: f32) {
        (ask().lay)(self.face, on, angle);
    }

    pub unsafe fn frame_picture(self, name: &CStr) {
        (ask().frame_picture)(self.kind, self.face, name.as_ptr());
    }
    pub unsafe fn frame_tint(self, color: u32) {
        (ask().frame_tint)(self.kind, self.face, color);
    }
    pub unsafe fn frame_keeps_ends(self) {
        (ask().frame_keeps_ends)(self.face);
    }
    pub unsafe fn frame_lies(self, on: bool) {
        (ask().frame_lies)(self.face, on);
    }
    pub unsafe fn frame_draw(self) {
        (ask().frame_draw)(self.face);
    }

    pub unsafe fn bar(self, value: f32) {
        (ask().bar)(self.face, value);
    }
    pub unsafe fn bars(self, now: f32, other: f32) {
        (ask().bars)(self.face, now, other);
    }
    pub unsafe fn bar_without(self, background: bool, gradient: bool) {
        (ask().bar_without)(self.face, background, gradient);
    }

    pub unsafe fn scroll_init(self, at: Vec2, length: f32) {
        (ask().scroll_init)(self.face, &at, length);
    }
    pub unsafe fn scroll_range(self, shown: bool, most: i32, step: i32) {
        (ask().scroll_range)(self.face, shown, most, step);
    }
    pub unsafe fn scroll_at(self) -> i32 {
        (ask().scroll_at)(self.face)
    }
    pub unsafe fn scroll_step(self, forwards: bool) {
        (ask().scroll_step)(self.face, forwards);
    }

    pub unsafe fn next_to_type(self, next: Control) {
        (ask().next_to_type)(self.face, next.face);
    }
    pub unsafe fn type_here(self, on: bool) {
        (ask().type_here)(self.face, on);
    }

    pub unsafe fn button_color(self, color: u32) {
        (ask().button_color)(self.face, color);
    }
    pub unsafe fn press(self, down: bool) {
        (ask().press)(self.face, down);
    }
    /// It is neither pressed nor was the cursor moved away while it was.
    pub unsafe fn is_released(self) -> bool {
        (ask().is_released)(self.face)
    }
    /// With the size of its picture
    pub unsafe fn button_init(self, at: Vec2, size: Vec2) {
        (ask().button_init)(self.face, &at, &size);
    }
    /// `name`: of the pictures, without the letter for the look
    pub unsafe fn button_picture(self, name: &CStr) {
        (ask().button_picture)(self.face, name.as_ptr());
    }
    pub unsafe fn button_look(self, look: Look) {
        (ask().button_look)(self.face, look);
    }
    pub unsafe fn is_pressed(self) -> bool {
        (ask().is_pressed)(self.face)
    }
    pub unsafe fn button_hint(self, name: &CStr) {
        (ask().button_hint)(self.face, name.as_ptr());
    }

    pub unsafe fn list_at(self) -> i32 {
        (ask().list_at)(self.face)
    }
    pub unsafe fn list_to(self, at: i32) {
        (ask().list_to)(self.face, at);
    }
    pub unsafe fn list_step(self, forwards: bool) {
        (ask().list_step)(self.face, forwards);
    }
    pub unsafe fn list_nudge(self, forwards: bool) {
        (ask().list_nudge)(self.face, forwards);
    }
    pub unsafe fn list_changed(self) {
        (ask().list_changed)(self.face);
    }
    pub unsafe fn list_inside(self) -> Face {
        (ask().list_inside)(self.face)
    }
    pub unsafe fn list_clear(self) {
        (ask().list_clear)(self.face);
    }
    pub unsafe fn list_add(self, child: Control) {
        (ask().list_add)(self.face, child.face);
    }
    pub unsafe fn list_remove(self, child: Control) {
        (ask().list_remove)(self.face, child.face);
    }
    pub unsafe fn list_to_begin(self) {
        (ask().list_to_begin)(self.face);
    }
    pub unsafe fn list_to_end(self) {
        (ask().list_to_end)(self.face);
    }
    pub unsafe fn list_inner_height(self) -> f32 {
        (ask().list_inner_height)(self.face)
    }
    pub unsafe fn list_child_width(self) -> f32 {
        (ask().list_child_width)(self.face)
    }
}

/// See [`Control::lock`]
pub struct Lock(Face);

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: lock locked it, and whoever has the lock knows that the control lives.
        unsafe { (ask().unlock)(self.0) }
    }
}

/// `SetSelected`, of controls that can be chosen in a list
pub unsafe fn choose(face: Face, chosen: bool) {
    (ask().choose)(face, chosen);
}
pub unsafe fn is_chosen(face: Face) -> bool {
    (ask().is_chosen)(face)
}
/// The one of a list and no other
pub unsafe fn choose_in_list(list: Face, chosen: Face) {
    (ask().choose_in_list)(list, chosen);
}
/// A `Row`, which belongs to the window that it is attached to
pub unsafe fn new_row(height: f32) -> Control {
    let row = Control::of(Kind::Row, (ask().make_row)(height));
    row.belongs_to_parent();
    row
}
/// What a row of a list was made with, if it is one
pub unsafe fn row<T: Own>(face: Face) -> Option<Rc<T>> {
    let held = (ask().held_row)(face);
    (!held.is_null()).then(|| Held::own(held))
}

/// A control that no parent deletes, wherever it is attached
pub struct Owned(pub Control);

impl Owned {
    pub unsafe fn new(kind: Kind) -> Owned {
        Owned(Control { kind, face: (ask().make)(kind) })
    }
    pub unsafe fn from(layout: &Layout, path: &CStr, kind: Kind) -> Owned {
        let c = Owned::new(kind);
        c.0.read(layout, path);
        c
    }
    /// From now on it belongs to whoever gets it.
    pub fn to_owner(self) -> Control {
        let c = self.0;
        core::mem::forget(self);
        c
    }
    /// From now on it belongs to the window it is attached to.
    pub unsafe fn to_parent(self) -> Control {
        let c = self.to_owner();
        (ask().set_owner)(c.face, true);
        c
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: new made it, and nobody else deletes it. It leaves its parent by itself.
        unsafe { (ask().drop)(self.0.face) }
    }
}

/// Puts controls below one another, the first at `top`. Returns where the next one would be.
pub unsafe fn stack(top: f32, gap: f32, controls: impl IntoIterator<Item = Control>) -> f32 {
    let mut at = top;
    for c in controls {
        c.place_y(at);
        at = at + c.size().y + gap;
    }
    at
}

// ---- the game's ----

pub unsafe fn translated<'a>(name: &CStr) -> &'a CStr {
    // One that is not in the table is its own text.
    said(crate::text_and_console::string_table::translated(name).as_ptr())
}

pub fn clock() -> Clock {
    // SAFETY: the device lives as long as the engine
    unsafe {
        let now = &*crate::engine_device::data();
        Clock { now: now.time.global_ms, frame: now.frame, real: now.time_continual, step: now.time.delta_ms }
    }
}

pub use super::screen::{clipped, cursor, cursor_moved, is_wide, narrow, to_screen};

/// The left button of the mouse
pub fn is_button_held() -> bool {
    crate::input::owner::button_held(0)
}

/// Of a text in one line, in the measures of windows
pub unsafe fn text_width(font: Font, text: Name) -> f32 {
    from_screen(crate::text_and_console::text_block::plain_width(said(text), &screen::known(font).font()))
}

/// The same on the screen, as the font counts it, for texts without color tags
pub unsafe fn font_width(font: Font, text: Name) -> f32 {
    screen::font_width(font, said(text))
}
pub fn from_screen(width: f32) -> f32 {
    screen::from_screen(Vec2::new(width, 0.0)).x
}
/// At a place on the screen
pub unsafe fn write(font: Font, at: Vec2, text: &CStr) {
    screen::write(font, at, text);
}
/// Draws what was written with the font until now.
pub unsafe fn flush(font: Font) {
    screen::letters(font).draw();
}
/// What lines of text ask of the keyboard and the clipboard
pub fn keyboard() -> World {
    native::keyboard()
}
/// How long a key is held until it repeats, in seconds
pub fn repeat_after() -> f32 {
    crate::game_settings::g_console_sensitive.get()
}

/// Of a `CUI3tButton`, if it has one: for the cursor, or for a click
pub unsafe fn button_sound(button: Control, for_click: bool) {
    (ask().button_sound)(button.face, for_click);
}

/// As much of a text as fits into the width
pub unsafe fn cut_text(font: Font, text: &[u8], width: f32) -> CString {
    let text = CString::new(text).expect("a text has no zero inside");
    let count = screen::fitting(font, &text, width);
    let mut text = text.into_bytes();
    text.truncate(count);
    CString::new(text).expect("as above")
}
/// The size of a picture that has a name
pub unsafe fn picture_dimensions(name: &CStr) -> Vec2 {
    let mut part = Rect::default();
    super::textures::xr_rs_texture_find(name.as_ptr(), &mut part);
    part.size()
}
pub fn small_font() -> Font {
    screen::font(screen::Which::Letterica16)
}

/// A section of the game's settings
#[derive(Clone, Copy)]
pub struct Settings<'a>(pub &'a CStr);

impl<'a> Settings<'a> {
    pub fn has(self, line: &CStr) -> bool {
        // SAFETY: these only look, and the settings live as long as the game
        unsafe { configs::xr_rs_config_has(native::settings(), self.0.as_ptr(), line.as_ptr()) != 0 }
    }
    /// This and the next two stop the game if there is no such line.
    pub fn text(self, line: &CStr) -> &'a CStr {
        unsafe { said(configs::xr_rs_config_needed(native::settings(), self.0.as_ptr(), line.as_ptr())) }
    }
    pub fn number(self, line: &CStr) -> f32 {
        unsafe { configs::xr_rs_config_float(native::settings(), self.0.as_ptr(), line.as_ptr()) }
    }
    pub fn whole(self, line: &CStr) -> u32 {
        unsafe { configs::xr_rs_config_int(native::settings(), self.0.as_ptr(), line.as_ptr()) as u32 }
    }
    /// `r_bool`, false if there is no such line
    pub fn is_on(self, line: &CStr) -> bool {
        self.has(line) && unsafe { configs::xr_rs_config_is_on(native::settings(), self.0.as_ptr(), line.as_ptr()) }
    }
    /// A color of four numbers from 0 to 1 (`r_fcolor`)
    pub fn fine_color(self, line: &CStr) -> u32 {
        let mut parts = self.text(line).to_bytes().split(|&b| b == b',').map(|part| crate::num::atof(part) as f32);
        let mut next = || ((parts.next().unwrap_or(0.0) * 255.0).floor() as i32).clamp(0, 255) as u32;
        let [r, g, b, a] = [next(), next(), next(), next()];
        crate::math::color::argb(a, r, g, b)
    }
    /// The names of all lines
    pub fn lines(self) -> impl Iterator<Item = &'a CStr> {
        let section = native::settings().section(self.0.to_bytes());
        section.expect("a section of the settings is missing").lines().iter().map(|line| unsafe { said(line.first.c_text()) })
    }
    /// The number if the line is there
    pub fn number_if_there(self, line: &CStr) -> Option<f32> {
        self.has(line).then(|| self.number(line))
    }
}
