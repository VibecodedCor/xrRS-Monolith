//! The list in the options where keys are bound: groups of commands from `ui_keybinding.xml`, each with a field for its key and one for
//! a second key. Scripts ask for it by its place in their own layout file and only hold the window.

#![allow(clippy::missing_safety_doc)]

use super::check_box::key_box;
use super::page::{Control, File, Kind, Layout};
use super::window_tree::Face;
use super::xml::Node as _;
use crate::math::Vec2;
use core::ffi::{c_char, CStr};
use std::ffi::CString;

/// An attribute of the element at the root, or an empty text
unsafe fn attribute(list: &Layout, of: &CStr, index: i32, name: &CStr) -> CString {
    CString::new(list.element_at(of, index).attribute(name).unwrap_or_default()).expect("texts of a file have no zero inside")
}

unsafe fn build(window: Control, layout: &Layout, path: &CStr) {
    let heads = [c"header_1", c"header_2", c"header_3"].map(|name| (Control::new(Kind::Line, window), name));
    let frame = Control::new(Kind::Frame, window);
    window.read(layout, path);
    let list = Control::new(Kind::List, window);
    list.read_in(layout, path, c"scroll_view");
    frame.read_in(layout, path, c"frame");
    for (head, name) in heads {
        head.read_in(layout, path, name);
    }

    let line = |kind: &CStr, name: &CStr| {
        let line = Control::alone(Kind::Static);
        line.read_in(layout, path, kind);
        line.named_text(name);
        list.list_add(line);
        line
    };
    let commands = Layout::open(c"ui_keybinding.xml");
    for group in (0..).take_while(|&i| commands.has_at(c"group", i)) {
        line(c"scroll_view:item_group", &attribute(&commands, c"group", group, c"name"));
        commands.within(commands.element_at(c"group", group), || {
            for i in (0..).take_while(|&i| commands.has_at(c"command", i)) {
                let line = line(c"scroll_view:item_key", &attribute(&commands, c"command", i, c"id"));
                let command = attribute(&commands, c"command", i, c"exe");
                for ((head, _), is_first) in heads[1..].iter().zip([true, false]) {
                    let size = Vec2::new(head.size().x - 3.0, line.size().y);
                    line.attach(key_box(is_first, Vec2::new(head.pos().x, 0.0), size, &command));
                }
            }
        });
    }
}

/// Puts the list into an empty `window`. `path`: its place in the layout file that is open
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_key_list_build(window: Face, layout: File, path: *const c_char) {
    build(Control::of(Kind::Window, window), &Layout::lent(layout), CStr::from_ptr(path));
}
