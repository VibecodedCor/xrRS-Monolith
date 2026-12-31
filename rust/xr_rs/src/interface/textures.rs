//! The list of pictures that have a name: each is a part of a file (`ui/textures_descr` in the game's settings). From
//! `UITextureMaster.cpp` in `src/xrGame/ui`, which keeps the shaders of these files.
#![allow(clippy::missing_safety_doc)]

use super::layout::Element;
use super::xml::Node as _;
use crate::math::Rect;
use crate::file_system::game::files;
use crate::text_and_console::xml_files::XmlFile;
use crate::text_and_console::xml_tree::Node;
use core::ffi::{c_char, CStr};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{PoisonError, RwLock};

struct Part {
    file: CString,
    rect: Rect,
    border: [i32; 4],
}

static LIST: RwLock<Option<HashMap<CString, Part>>> = RwLock::new(None);

/// How many texels are a border: left, top, right, bottom
pub fn border(name: &CStr) -> [i32; 4] {
    LIST.read().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(|list| Some(list.get(name)?.border)).unwrap_or_default()
}

fn part(file: &CStr, e: &Element) -> Part {
    let from = |name| e.float(name, 0.0);
    let (x, width, y, height) = (from(c"x"), from(c"width"), from(c"y"), from(c"height"));
    let rect = Rect { x1: x, y1: y, x2: width + x, y2: height + y };
    let border = [c"border_l", c"border_t", c"border_r", c"border_b"].map(|name| i32::from(e.int(name, 0) as i16));
    Part { file: file.into(), rect, border }
}

/// The lists of all pictures
pub unsafe fn read_all() {
    for path in files().list(b"$game_config$", b"ui\\textures_descr\\*.xml") {
        let name = path.rsplit(|&c| c == b'\\').next().unwrap_or_default();
        let name = CString::new(name).expect("names of files have no zero");
        read(XmlFile::open(c"ui\\textures_descr", &name).top());
    }
}
/// Adds those of one file. Of several with the same name the last one counts.
unsafe fn read(root: *const Node) {
    let mut list = LIST.write().unwrap_or_else(PoisonError::into_inner);
    let list = list.get_or_insert_default();
    for file in Element(root).children(c"file") {
        let name = file.find(c"name").unwrap_or_default();
        for e in file.children(c"texture") {
            list.insert(e.find(c"id").unwrap_or_default().into(), part(name, &e));
        }
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_textures_clear() {
    *LIST.write().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The name of the file, which stays until the list changes, and what of it to show. Null and nothing for other names
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_find(name: *const c_char, rect: &mut Rect) -> *const c_char {
    let list = LIST.read().unwrap_or_else(PoisonError::into_inner);
    let found = if name.is_null() { None } else { list.as_ref().and_then(|list| list.get(CStr::from_ptr(name))) };
    *rect = found.map_or(Rect { x1: 0.0, y1: 0.0, x2: 0.0, y2: 0.0 }, |part| part.rect);
    found.map_or(core::ptr::null(), |part| part.file.as_ptr())
}
