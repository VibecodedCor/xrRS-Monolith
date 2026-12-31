//! Controls as the elements of a layout file say (`CUIXmlInit`). [`super::xml`] reads the attributes, this goes through the elements
//! and tells the controls, which are C++: [`Calls`], filled by `UIXmlInit.cpp`. Layout files of mods lean on every detail here,
//! also on what is odd.

#![allow(clippy::missing_safety_doc)]

use super::window_tree::Face;
use super::xml::{self, Node as _};
use crate::math::Vec2;
use crate::text_and_console::xml_files::XmlFile;
use crate::text_and_console::xml_tree::{Kind as NodeKind, Node};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard};

type Name = *const c_char;
/// `CUILines`
type Lines = *mut c_void;
/// `CGameFont`
type Font = *mut c_void;

/// `XrRsLayoutKind`: the class of a control
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Window,
    Static,
    Static3d,
    Text,
    Check,
    Spin,
    Button,
    ProgressBar,
    ProgressShape,
    Tabs,
    FrameLine,
    FrameWindow,
    EditBox,
    Animated,
    ScrollView,
    ListBox,
    TrackBar,
    ComboBox,
    /// These three are read as buttons.
    TabButton,
    RadioButton,
    Arrow,
}

/// `XrRsLayoutState`: of a button. The others only know the first two.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Enabled,
    Disabled,
    Touched,
    Highlighted,
}

/// `XrRsLayoutCalls`. A `Kind` is there where classes differ. Names can be null if that is said.
#[repr(C)]
pub struct Calls {
    /// The game ends here. All three can be shown.
    pub(super) stop: unsafe extern "C-unwind" fn(why: Name, what: Name, file: Name),
    /// A control that the one it is attached to deletes
    pub(super) make: unsafe extern "C-unwind" fn(Kind) -> Face,
    pub(super) attach: unsafe extern "C-unwind" fn(parent: Face, Face),
    pub(super) font: unsafe extern "C-unwind" fn(i32) -> Font,

    // ---- all windows ----
    pub(super) window: unsafe extern "C-unwind" fn(Face, centered: bool, &xml::Place),
    /// May be null.
    pub(super) name: unsafe extern "C-unwind" fn(Face, Name),

    // ---- what several kinds have ----
    pub(super) lines: unsafe extern "C-unwind" fn(Kind, Face) -> Lines,
    /// `font`: 0 ends the game. `text` may be null.
    pub(super) text: unsafe extern "C-unwind" fn(Lines, &xml::Text, color: u32, font: i32, text: Name),
    /// `texture` and `shader` may be null.
    pub(super) texture: unsafe extern "C-unwind" fn(Kind, Face, texture: Name, shader: Name, &xml::Texture, color: u32),
    pub(super) state_color: unsafe extern "C-unwind" fn(Kind, Face, State, u32),
    /// `depend` may be null, else `depends` is what it says.
    pub(super) option: unsafe extern "C-unwind" fn(Kind, Face, entry: Name, group: Name, depend: Name, depends: i32),

    // ---- one kind ----
    pub(super) picture: unsafe extern "C-unwind" fn(Kind, Face, &xml::Static, offset: &Vec2, color_motion: Name, motion: Name, hint: Name),
    pub(super) text_only: unsafe extern "C-unwind" fn(Face, &xml::Static, color_motion: Name),
    pub(super) check: unsafe extern "C-unwind" fn(Face, texture: Name),
    pub(super) spin: unsafe extern "C-unwind" fn(Face),
    pub(super) button: unsafe extern "C-unwind" fn(Face, &xml::Button),
    pub(super) button_made: unsafe extern "C-unwind" fn(Face),
    /// `None` as the state: one texture for all
    pub(super) button_texture: unsafe extern "C-unwind" fn(Face, state: i32, Name),
    pub(super) button_texture_on: unsafe extern "C-unwind" fn(Face),
    /// The offset of its picture, sounds, keys and hint. All but the offset may be null.
    pub(super) button_rest: unsafe extern "C-unwind" fn(Face, offset: &Vec2, sounds: &[Name; 2], keys: &[Name; 2], hint: Name),
    pub(super) bar: unsafe extern "C-unwind" fn(Face, centered: bool, &xml::Place, &xml::ProgressBar),
    pub(super) bar_part: unsafe extern "C-unwind" fn(Face, is_background: bool) -> Face,
    pub(super) bar_part_made: unsafe extern "C-unwind" fn(Face, is_background: bool),
    pub(super) bar_colors: unsafe extern "C-unwind" fn(Face, least: u32, middle: u32, most: u32),
    pub(super) shape: unsafe extern "C-unwind" fn(Face, &xml::ProgressShape),
    pub(super) line: unsafe extern "C-unwind" fn(Face, centered: bool, color: u32),
    /// `texture` may be null.
    pub(super) line_made: unsafe extern "C-unwind" fn(Face, texture: Name, &xml::Place, is_level: bool),
    pub(super) edit_made: unsafe extern "C-unwind" fn(Face),
    pub(super) edit: unsafe extern "C-unwind" fn(Face, &xml::Edit),
    pub(super) animated: unsafe extern "C-unwind" fn(Face, &xml::Animated),
    pub(super) list: unsafe extern "C-unwind" fn(Face, &xml::ScrollView, bar: Name),
    pub(super) list_text: unsafe extern "C-unwind" fn(Face, text: Face),
    pub(super) list_box: unsafe extern "C-unwind" fn(Face, color: u32, Font, &xml::ListBox),
    pub(super) track_bar: unsafe extern "C-unwind" fn(Face, is_float: bool),
    pub(super) track_bar_made: unsafe extern "C-unwind" fn(Face, &xml::TrackBar),
    pub(super) combo: unsafe extern "C-unwind" fn(Face, length: i32),
    pub(super) combo_made: unsafe extern "C-unwind" fn(Face),
    pub(super) combo_scroll: unsafe extern "C-unwind" fn(Face, always: bool),
    pub(super) combo_list: unsafe extern "C-unwind" fn(Face, Font, color: u32),
    pub(super) tab_icons: unsafe extern "C-unwind" fn(Face, &xml::Icons),
    /// `icon` may be null.
    pub(super) tab: unsafe extern "C-unwind" fn(Face, button: Face, id: Name, icon: Name, file: Name),
    /// Takes it or deletes it.
    pub(super) tab_arrow: unsafe extern "C-unwind" fn(Face, side: c_int, arrow: Face, element: Name, file: Name),
}

static CALLS: AtomicPtr<Calls> = AtomicPtr::new(core::ptr::null_mut());

/// The engine tells its functions once, before there is a window.
#[no_mangle]
pub extern "C" fn xr_rs_layout_calls(calls: &'static Calls) {
    CALLS.store(core::ptr::from_ref(calls).cast_mut(), Ordering::Release);
}

fn ask() -> &'static Calls {
    // SAFETY: only xr_rs_layout_calls puts something there, and that stays
    unsafe { CALLS.load(Ordering::Acquire).as_ref() }.expect("layout files are read before the engine is there")
}

// ---- colors with a name ----

static COLORS: Mutex<Option<HashMap<CString, u32>>> = Mutex::new(None);

fn colors() -> MutexGuard<'static, Option<HashMap<CString, u32>>> {
    COLORS.lock().unwrap_or_else(|e| e.into_inner())
}

/// `color_defs.xml`, once
pub unsafe fn need_colors() {
    if colors().is_none() {
        read_colors(XmlFile::open(c"ui", c"color_defs.xml").top());
    }
}
unsafe fn read_colors(root: *const Node) {
    let root = Element(root);
    let of = Some(root.child(c"colors")).filter(|e| e.is_there()).unwrap_or(root);
    let count = of.children(c"color").count();
    let read = root.children(c"color").take(count).map(|e| (CStr::from_ptr(e.name(c"name", c"")).into(), xml::color(&e, 0))).collect();
    *colors() = Some(read);
}

#[no_mangle]
pub extern "C" fn xr_rs_layout_forget_colors() {
    *colors() = None;
}

#[no_mangle]
pub unsafe extern "C" fn xr_rs_layout_set_color(name: Name, color: u32) {
    colors().get_or_insert_with(HashMap::new).insert(CStr::from_ptr(name).into(), color);
}

/// Whether there is one with this name of `len` letters
#[no_mangle]
pub unsafe extern "C" fn xr_rs_layout_color(name: *const u8, len: usize, to: &mut u32) -> bool {
    let name = CString::new(core::slice::from_raw_parts(name, len)).unwrap_or_default();
    let found = colors().as_ref().and_then(|all| all.get(&name).copied());
    *to = found.unwrap_or(*to);
    found.is_some()
}

// ---- elements ----

/// An element of the file, or none. The nodes live as long as the file is open, which is longer than all here.
#[derive(Clone, Copy)]
pub(super) struct Element(pub(super) *const Node);

impl Element {
    fn is_there(self) -> bool {
        !self.0.is_null()
    }
    fn nodes(self) -> impl Iterator<Item = Element> {
        // SAFETY: see above
        let first = unsafe { self.0.as_ref() }.map_or(null(), |n| n.first_child);
        core::iter::successors(Some(first).filter(|n| !n.is_null()), |&n| Some(unsafe { (*n).next }).filter(|n| !n.is_null())).map(Element)
    }
    fn value(self) -> &'static CStr {
        // SAFETY: never null for a node that is there
        unsafe { CStr::from_ptr((*self.0).value) }
    }
    pub(super) fn children(self, name: &CStr) -> impl Iterator<Item = Element> + '_ {
        self.nodes().filter(move |n| n.value() == name)
    }
    /// The first one with this name, or none
    fn child(self, name: &CStr) -> Element {
        let first = self.children(name).next();
        first.unwrap_or(Element(null()))
    }
    /// The text in it, or null
    fn words(self) -> Name {
        self.nodes().next().filter(|n| unsafe { (*n.0).kind } == NodeKind::Text).map_or(null(), |n| n.value().as_ptr())
    }
    /// The same, but null for an empty one
    fn told(self) -> Name {
        let words = self.words();
        if words.is_null() || unsafe { *words } == 0 {
            null()
        } else {
            words
        }
    }
    /// The text of an attribute, for a control
    fn name(self, attribute: &CStr, missing: &'static CStr) -> Name {
        Some(self.name_if_there(attribute)).filter(|n| !n.is_null()).unwrap_or(missing.as_ptr())
    }
    fn name_if_there(self, attribute: &CStr) -> Name {
        self.find(attribute).map_or(null(), CStr::as_ptr)
    }
    pub(super) fn find(self, attribute: &CStr) -> Option<&'static CStr> {
        // SAFETY: as above. A value that is null counts as missing.
        unsafe {
            let node = self.0.as_ref()?;
            let found = (0..node.attribute_count as usize).map(|i| &*node.attributes.add(i)).find(|a| CStr::from_ptr(a.name) == attribute)?;
            (!found.value.is_null()).then(|| CStr::from_ptr(found.value))
        }
    }
}

impl xml::Node for Element {
    fn attribute(&self, name: &CStr) -> Option<&[u8]> {
        self.find(name).map(CStr::to_bytes)
    }
}

/// Where a control is in the file
#[derive(Clone, Copy)]
struct Spot {
    element: Element,
    /// The first element with the same path. Whether there is a texture is asked there.
    first: Element,
}

impl Spot {
    /// The one with this number among children with this name
    fn nth(root: Element, name: &CStr, index: usize) -> Spot {
        let element = root.children(name).nth(index).unwrap_or(Element(null()));
        Spot { element, first: root.child(name) }
    }
}

/// The color in an element, by name or in numbers. `missing` is for red, green and blue.
fn color(e: Element, missing: i32) -> u32 {
    match e.find(c"color") {
        Some(name) => colors().as_ref().and_then(|all| all.get(name).copied()).unwrap_or(0),
        None => xml::color(&e, missing),
    }
}

const STATES: [(State, &CStr, &CStr); 4] = [
    (State::Enabled, c"e", c"texture_e"),
    (State::Disabled, c"d", c"texture_d"),
    (State::Touched, c"t", c"texture_t"),
    (State::Highlighted, c"h", c"texture_h"),
];

/// A layout file that is being read
#[repr(C)]
pub struct File {
    /// Of the file, or an element that somebody made the root
    root: *const Node,
    name: Name,
}

/// All of these need controls that live. Nothing is borrowed while one is told something.
impl File {
    pub(super) fn new(root: *const Node, name: Name) -> File {
        File { root, name }
    }
    /// The game ends, because there is no element with this path.
    pub(super) unsafe fn missing(&self, path: Name) {
        (ask().stop)(c"XML node not found".as_ptr(), path, self.name);
    }
    unsafe fn stop(&self, why: &CStr, what: &CStr) {
        (ask().stop)(why.as_ptr(), what.as_ptr(), self.name);
    }

    /// Font and color. The font is 0 if none is told.
    unsafe fn font(&self, e: Element, missing: i32) -> (i32, u32) {
        let font = xml::font(&e);
        if font < 0 {
            self.stop(c"unknown font", e.find(c"font").unwrap_or_default());
        }
        (font, color(e, missing))
    }

    unsafe fn window(&self, e: Element, w: Face) {
        if !e.is_there() {
            self.stop(c"XML node not found", c"");
        }
        (ask().window)(w, xml::alignment(&e).centered != 0, &xml::place(&e));
        let name = e.child(c"window_name");
        if name.is_there() {
            (ask().name)(w, name.words());
        }
        self.extras(e, w);
    }

    /// `InitAutoStaticGroup`: controls that nobody has to know
    unsafe fn extras(&self, e: Element, parent: Face) {
        const KINDS: [(Kind, &CStr); 3] =
            [(Kind::Static, c"auto_static"), (Kind::FrameLine, c"auto_frameline"), (Kind::FrameWindow, c"auto_framewindow")];
        let mut counts = [0; 3];
        for node in e.nodes() {
            let name = node.value().to_bytes();
            let Some(i) = KINDS.iter().position(|k| k.1.to_bytes().eq_ignore_ascii_case(name)) else { continue };
            let (kind, name) = KINDS[i];
            let w = (ask().make)(kind);
            self.read(kind, Spot::nth(e, name, counts[i]), w);
            let name = CString::new(format!("{}_{}", name.to_string_lossy(), counts[i])).expect("no zero inside");
            (ask().name)(w, name.as_ptr());
            (ask().attach)(parent, w);
            counts[i] += 1;
        }
    }

    unsafe fn text(&self, e: Element, kind: Kind, w: Face) {
        let e = e.child(c"text");
        if e.is_there() {
            self.lines(e, (ask().lines)(kind, w));
        }
    }

    unsafe fn lines(&self, e: Element, lines: Lines) {
        let (font, color) = self.font(e, 0xff);
        (ask().text)(lines, &xml::text(&e), color, font, e.told());
    }

    unsafe fn texture(&self, spot: Spot, kind: Kind, w: Face) {
        let e = spot.element.child(c"texture");
        let (texture, shader) = if spot.first.child(c"texture").is_there() { (e.words(), e.name_if_there(c"shader")) } else { (null(), null()) };
        (ask().texture)(kind, w, texture, shader, &xml::texture(&spot.element, &e), color(e, 0xff));
    }

    unsafe fn picture(&self, spot: Spot, kind: Kind, w: Face) {
        let e = spot.element;
        self.window(e, w);
        self.text(e, kind, w);
        self.texture(spot, kind, w);
        let offset = xml::place(&e.child(c"texture_offset")).pos;
        let motions = [c"light_anim", c"xform_anim"].map(|name| e.name(name, c""));
        (ask().picture)(kind, w, &xml::static_control(&e, false), &offset, motions[0], motions[1], e.name(c"hint", c""));
    }

    unsafe fn state_colors(&self, e: Element, states: usize, kind: Kind, w: Face) {
        let colors = e.child(c"text_color");
        for (state, name, _) in &STATES[..states] {
            let e = colors.child(name);
            if e.is_there() {
                (ask().state_color)(kind, w, *state, color(e, 0));
            }
        }
    }

    unsafe fn option(&self, e: Element, kind: Kind, w: Face) {
        let e = e.child(c"options_item");
        if e.is_there() {
            let depend = e.name_if_there(c"depend");
            (ask().option)(kind, w, e.name(c"entry", c""), e.name(c"group", c""), depend, xml::option_depends(e.text(c"depend")));
        }
    }

    unsafe fn button(&self, e: Element, w: Face) {
        (ask().button)(w, &xml::button(&e));
        self.window(e, w);
        (ask().button_made)(w);
        self.text(e, Kind::Button, w);
        self.state_colors(e, 4, Kind::Button, w);

        let texture = e.child(c"texture").told();
        if !texture.is_null() {
            (ask().button_texture)(w, -1, texture);
        } else {
            let mut has_any = false;
            for state in [0, 2, 1, 3] {
                let (state, _, name) = STATES[state];
                let texture = e.child(name).told();
                if !texture.is_null() {
                    (ask().button_texture)(w, state as i32, texture);
                    has_any = true;
                }
            }
            if has_any {
                (ask().button_texture_on)(w);
            }
        }
        let offset = xml::place(&e.child(c"texture_offset")).pos;
        let sounds = [c"sound_h", c"sound_t"].map(|name| e.child(name).told());
        let keys = [c"accel", c"accel_ext"].map(|name| e.name_if_there(name));
        (ask().button_rest)(w, &offset, &sounds, &keys, e.name_if_there(c"hint"));
    }

    unsafe fn list(&self, e: Element, w: Face) {
        self.window(e, w);
        (ask().list)(w, &xml::scroll_view(&e), e.name(c"scroll_profile", c"default"));
        for text in e.children(c"text") {
            let line = (ask().make)(Kind::Text);
            self.lines(text, (ask().lines)(Kind::Text, line));
            (ask().list_text)(w, line);
        }
    }

    unsafe fn bar(&self, spot: Spot, w: Face) -> bool {
        let e = spot.element;
        self.extras(e, w);
        (ask().bar)(w, xml::alignment(&e).centered != 0, &xml::place(&e), &xml::progress_bar(&e));
        for (name, is_background) in [(c"progress", false), (c"background", true)] {
            let part = Spot { element: e.child(name), first: spot.first.child(name) };
            if part.element.is_there() {
                self.picture(part, Kind::Static, (ask().bar_part)(w, is_background));
                (ask().bar_part_made)(w, is_background);
            } else if !is_background {
                return false;
            }
        }
        if e.child(c"min_color").is_there() {
            let [least, middle, most] = [c"min_color", c"middle_color", c"max_color"].map(|name| color(e.child(name), 0xff));
            (ask().bar_colors)(w, least, middle, most);
        }
        true
    }

    unsafe fn tabs(&self, e: Element, w: Face) {
        self.window(e, w);
        self.option(e, Kind::Tabs, w);
        let kind = if e.int(c"radio", 0) != 0 { Kind::RadioButton } else { Kind::TabButton };
        // Where the icon is in every tab and how large it can be. Without it, it is in the middle.
        (ask().tab_icons)(w, &xml::icons(&e.child(c"icon_layout")));
        for tab in e.children(c"button") {
            let button = (ask().make)(kind);
            self.button(tab, button);
            let id = tab.name(c"id", c"");
            if *id == 0 {
                self.stop(c"a tab without an id", c"");
            }
            (ask().tab)(w, button, id, tab.child(c"icon").words(), self.name);
        }
        // Arrows of a skin, if all tabs do not fit
        for (side, name) in [c"arrow_left", c"arrow_right"].into_iter().enumerate() {
            let e = e.child(name);
            if e.is_there() {
                let arrow = (ask().make)(Kind::Arrow);
                self.button(e, arrow);
                (ask().tab_arrow)(w, side as c_int, arrow, name.as_ptr(), self.name);
            }
        }
    }

    /// `false`: a bar without its picture
    unsafe fn read(&self, kind: Kind, spot: Spot, w: Face) -> bool {
        let e = spot.element;
        if !e.is_there() && kind != Kind::TrackBar {
            self.stop(c"XML node not found", c"");
        }
        match kind {
            Kind::Window => self.window(e, w),
            Kind::Static | Kind::Static3d => self.picture(spot, kind, w),
            Kind::Text => {
                self.window(e, w);
                self.text(e, kind, w);
                (ask().text_only)(w, &xml::static_control(&e, true), e.name(c"light_anim", c""));
                if e.child(c"texture").is_there() {
                    self.stop(c"a text cannot have a texture", c"");
                }
            }
            Kind::Check => {
                self.picture(spot, kind, w);
                let texture = e.child(c"texture").words();
                (ask().check)(w, if texture.is_null() { c"ui_checker".as_ptr() } else { texture });
                self.state_colors(e, 4, kind, w);
                self.option(e, kind, w);
            }
            Kind::Spin => {
                self.window(e, w);
                self.option(e, kind, w);
                (ask().spin)(w);
                self.state_colors(e, 2, kind, w);
            }
            Kind::Button | Kind::TabButton | Kind::RadioButton | Kind::Arrow => self.button(e, w),
            Kind::ProgressBar => return self.bar(spot, w),
            Kind::ProgressShape => {
                self.picture(spot, kind, w);
                (ask().shape)(w, &xml::progress_shape(&e));
                for unused in [c"back", c"front"] {
                    if e.child(unused).is_there() {
                        self.stop(c"unused node in a progress shape", unused);
                    }
                }
            }
            Kind::Tabs => self.tabs(e, w),
            Kind::FrameLine => {
                if e.int(c"stretch", 0) != 0 {
                    self.stop(c"a frame line cannot stretch", c"");
                }
                let texture = e.child(c"texture");
                (ask().line)(w, xml::alignment(&e).centered != 0, color(texture, 0xff));
                self.window(e, w);
                (ask().line_made)(w, texture.words(), &xml::place(&e), e.int(c"vertical", 0) == 0);
            }
            Kind::FrameWindow => {
                self.texture(spot, kind, w);
                self.window(e, w);
            }
            Kind::EditBox => {
                self.picture(spot, kind, w);
                (ask().edit_made)(w);
                self.state_colors(e, 1, kind, w);
                (ask().edit)(w, &xml::edit(&e));
                self.texture(spot, kind, w);
                self.option(e, kind, w);
            }
            Kind::Animated => {
                self.picture(spot, kind, w);
                (ask().animated)(w, &xml::animated(&e));
            }
            Kind::ScrollView => self.list(e, w),
            Kind::ListBox => {
                self.list(e, w);
                let (font, color) = self.font(e.child(c"font"), 0xff);
                let menu = Element(self.root).child(c"properties_box").child(c"list");
                (ask().list_box)(w, color, (ask().font)(font), &xml::list_box(&e, &menu));
            }
            Kind::TrackBar => {
                // Place and option are those of the first one with this path.
                let told = xml::track_bar(&e);
                self.window(spot.first, w);
                (ask().track_bar)(w, told.is_float != 0);
                self.option(spot.first, kind, w);
                (ask().track_bar_made)(w, &told);
            }
            Kind::ComboBox => {
                let told = xml::combo_box(&e);
                (ask().combo)(w, told.list_length);
                self.window(e, w);
                (ask().combo_made)(w);
                self.option(e, kind, w);
                (ask().combo_scroll)(w, told.always_show_scroll != 0);
                let (font, color) = self.font(e.child(c"list_font"), 0xff);
                (ask().combo_list)(w, (ask().font)(font), color);
                self.state_colors(e, 2, kind, w);
            }
        }
        true
    }
}

// ---- C interface, declared in `src/xrGame/xr_rs_uixml.h` ----

/// `element` is the one with a path and a number, `first` the first one with that path. Both may be null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_layout_control(file: &File, element: *const Node, first: *const Node, kind: Kind, w: Face) -> bool {
    file.read(kind, Spot { element: Element(element), first: Element(first) }, w)
}

/// Only what the element has besides
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_layout_extras(file: &File, element: *const Node, w: Face) {
    file.extras(Element(element), w);
}

/// Returns the font, or null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_layout_font(file: &File, element: *const Node, to: &mut u32) -> Font {
    let (font, color) = file.font(Element(element), 0xff);
    *to = color;
    if font > 0 {
        (ask().font)(font)
    } else {
        core::ptr::null_mut()
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_layout_element_color(element: *const Node, missing: i32) -> u32 {
    color(Element(element), missing)
}
