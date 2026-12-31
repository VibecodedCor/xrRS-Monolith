//! `CScriptXmlInit`: a layout file that a script reads, and the controls that it makes as the file says.

use super::bind::offer::{known, overload, Nothing, Pointer, Text, There};
use super::bind::whole::Whole;
use super::controls::{self, Bar, Check, Choice, Field, FloatSpin, List, MapInfo, NameSpin, Rows, Slider, Tabs, ThreeLooks, Vision, Wheel, WholeSpin};
use super::lua::State;
use super::windows::{done, face, Frame, Hint, Line, Model, Picture, Plain, Window, Words};
use crate::interface::key_list::xr_rs_key_list_build;
use crate::interface::own::What;
use crate::interface::{map_info, menu_wheel, native};
use crate::interface::page::{said, Control, Element, File, Kind, Layout, Name};
use crate::interface::scroll::xr_rs_list_add;
use crate::interface::window_tree::Face;
use crate::interface::xml::Node as _;
use crate::math::Vec2;
use crate::text_and_console::xml_files::{attribute_of, count_in, find_with, with_attribute, words_in, XmlFile};
use crate::text_and_console::xml_tree::Node;
use core::ffi::CStr;
use std::ffi::CString;

/// `CScriptXmlInit`
struct Reader {
    file: File,
    /// Closes it.
    layout: Layout,
}
known!(Reader = "CScriptXmlInit@");

impl Reader {
    unsafe fn new() -> Reader {
        let file = Box::into_raw(Box::new(XmlFile::empty()));
        Reader { file, layout: Layout::taken(file) }
    }
    /// `folder`: below that of the settings
    unsafe fn load(&self, folder: &CStr, name: Text) {
        // The element that a script went to is gone with the file of before.
        (*self.file).choose(core::ptr::null());
        (*self.file).load(folder, said(name.0));
    }
    unsafe fn node(&self, path: There<Text>, index: i32) -> *const Node {
        self.layout.element_at(said(path.0 .0), index).node()
    }
    /// Paths begin at `node` from now on. False if there is none: nothing changes.
    unsafe fn go_to(&self, node: *const Node) -> bool {
        if !node.is_null() {
            self.layout.set_root(Element::of(node));
        }
        !node.is_null()
    }
    unsafe fn start(&self) -> *const Node {
        (*self.file).root()
    }
    unsafe fn make<T: Window>(&self, kind: Kind, path: Text, parent: Pointer<Plain>) -> Pointer<T> {
        let made = if T::WHAT == What::Plain { native::make(kind) } else { T::make() };
        let (path, w) = (said(path.0), Control::of(kind, made));
        match T::WHAT {
            What::Wheel => menu_wheel::read(made, &self.layout, path),
            What::MapInfo => {
                w.read(&self.layout, path);
                map_info::place(made, w.pos(), w.size());
            }
            _ => w.read(&self.layout, path),
        }
        put(made, parent);
        Pointer(made.as_ptr().cast())
    }
    /// A window that is dark but for what is seen through binoculars
    unsafe fn vision(&self, path: Text, parent: Pointer<Plain>) -> Result<Pointer<Vision>, String> {
        let corners = join(said(path.0), c"corners");
        let missing = |path: &CStr| format!("XML node not found {}", path.to_string_lossy());
        let at = self.layout.element(&corners);
        if at.is_none() {
            return Err(missing(&corners));
        }
        let size = Vec2::new(at.float(c"width", 0.0), at.float(c"height", 0.0));
        let mut pictures = [Text(core::ptr::null()); 4];
        for (picture, corner) in pictures.iter_mut().zip([c"lt", c"rt", c"lb", c"rb"]) {
            let path = join(&corners, corner);
            *picture = Text(self.layout.words(&path).ok_or_else(|| missing(&path))?.as_ptr());
        }
        let made = controls::new_vision(&pictures, size);
        Control::of(Kind::Window, face(made)).read(&self.layout, said(path.0));
        put(face(made), parent);
        Ok(Pointer(made))
    }
}

fn join(path: &CStr, name: &CStr) -> CString {
    CString::new([path.to_bytes(), b":", name.to_bytes()].concat()).expect("no zero inside")
}

/// Into its parent, which owns it from now on, if there is one
unsafe fn put(window: Face, parent: Pointer<Plain>) {
    if parent.0.is_null() {
        return;
    }
    window.set_owned(true);
    if !List::is(face(parent.0)) {
        Control::of(Kind::Window, face(parent.0)).attach(Control::of(Kind::Window, window));
    } else {
        xr_rs_list_add(native::held(face(parent.0)), window, true);
    }
}

/// "" for what is not there
fn or_empty(text: Name) -> Text {
    Text(if text.is_null() { c"".as_ptr() } else { text })
}

/// # Safety
/// `l` is open.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_layouts(l: *mut State) {
    type R = *mut Reader;
    macro_rules! makes {
        ($($name:literal: $class:ty, $kind:ident;)*) => {
            vec![$(($name, vec![overload(|p: R, path: Text, parent: Pointer<Plain>| (*p).make::<$class>(Kind::$kind, path, parent))])),*]
        };
    }
    Whole::<Reader>::new(c"CScriptXmlInit")
        .made_by(|| Reader::new())
        .functions(vec![
            (c"ParseFile", vec![overload(|p: R, name: Text| done((*p).load(c"ui", name)))]),
            (c"ParseDirFile", vec![overload(|p: R, folder: There<Text>, name: Text| done((*p).load(said(folder.0 .0), name)))]),
            (c"NodeExist", vec![overload(|p: R, path: There<Text>, index: i32| !(*p).node(path, index).is_null())]),
            // Without a path, or if there is no such element, those below the one of now
            (c"GetNodesNum", vec![overload(|p: R, path: Text, index: i32, tag: Text| {
                let start = (*p).start();
                let node = if path.0.is_null() { start } else { (*p).node(There(path), index) };
                f64::from(count_in(if node.is_null() { start } else { node }, tag.0))
            })]),
            (c"NavigateToNode", vec![overload(|p: R, path: There<Text>, index: i32| (*p).go_to((*p).node(path, index)))]),
            (c"NavigateToNode_ByAttribute", vec![overload(|p: R, tag: There<Text>, name: There<Text>, value: There<Text>| {
                (*p).go_to(with_attribute((*p).start(), tag.0 .0, name.0 .0, value.0 .0))
            })]),
            (c"NavigateToNode_ByPath", vec![overload(|p: R, path: There<Text>, index: i32, tag: There<Text>, name: There<Text>, value: There<Text>| {
                (*p).go_to(find_with((*p).node(path, index), tag.0 .0, name.0 .0, value.0 .0))
            })]),
            (c"NavigateToRoot", vec![overload(|p: R| {
                (*p).layout.set_root(Element::of((*(*p).file).top()));
                Nothing
            })]),
            (c"ReadValue", vec![overload(|p: R, path: There<Text>, index: i32| or_empty(words_in((*p).node(path, index))))]),
            (c"ReadAttribute", vec![overload(|p: R, path: There<Text>, index: i32, name: There<Text>| {
                or_empty(attribute_of((*p).node(path, index), name.0 .0))
            })]),
            (c"InitWindow", vec![overload(|p: R, path: Text, index: i32, window: There<Pointer<Plain>>| {
                Control::of(Kind::Window, face(window.0 .0)).read_at(&(*p).layout, said(path.0), index);
                Nothing
            })]),
            // It never was put into the parent.
            (c"InitHint", vec![overload(|p: R, path: Text, _parent: Pointer<Plain>| (*p).make::<Hint>(Kind::Hint, path, Pointer(core::ptr::null_mut())))]),
            (c"InitKeyBinding", vec![overload(|p: R, path: Text, parent: Pointer<Plain>| {
                let made = native::make(Kind::Window);
                xr_rs_key_list_build(made, (*p).file, path.0);
                put(made, parent);
                Pointer::<Plain>(made.as_ptr().cast())
            })]),
            (c"InitBinocularsVision", vec![overload(|p: R, path: Text, parent: Pointer<Plain>| (*p).vision(path, parent))]),
        ])
        .functions(makes! {
            c"InitFrame": Frame, Frame;
            c"InitFrameLine": Line, Line;
            c"InitEditBox": Field, Edit;
            c"InitStatic": Picture, Static;
            c"Init3dStatic": Model, Model;
            c"InitTextWnd": Words, Text;
            c"InitAnimStatic": Picture, Animated;
            c"InitSleepStatic": Picture, Sleep;
            c"Init3tButton": ThreeLooks, Button;
            c"InitCheck": Check, Check;
            c"InitSpinNum": WholeSpin, SpinWhole;
            c"InitSpinFlt": FloatSpin, SpinFloat;
            c"InitSpinText": NameSpin, SpinNames;
            c"InitComboBox": Choice, Combo;
            c"InitTab": Tabs, Tabs;
            c"InitMapInfo": MapInfo, Window;
            c"InitTrackBar": Slider, TrackBar;
            // Fields of the games of several players, which are fields like others now
            c"InitCDkey": Field, Edit;
            c"InitMPPlayerName": Field, Edit;
            c"InitMMShniaga": Wheel, Window;
            c"InitScrollView": List, List;
            c"InitListBox": Rows, ListBox;
            c"InitProgressBar": Bar, Bar;
        })
        .register(l, None);
}
