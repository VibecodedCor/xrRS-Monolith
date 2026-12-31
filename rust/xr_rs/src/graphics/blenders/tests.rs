//! Every effect and material was compared with the C++ while there was one. Here is only what did not need it.

use super::recorder::{Detail, Done, Found, Host, PICTURE};
use super::*;
use std::ffi::c_void;
use std::ptr::null;

/// What was said, one line each, for every element
#[derive(Default)]
struct Said {
    elements: Vec<Vec<String>>,
    now: Vec<String>,
}
unsafe fn say(said: *mut c_void, line: String) {
    (*said.cast::<Said>()).now.push(line);
}
unsafe fn name(s: *const c_char) -> String {
    text(s).map_or("-".into(), |s| s.to_string_lossy().into_owned())
}
unsafe extern "C-unwind" fn nothing(_: *mut c_void) {}
unsafe extern "C-unwind" fn shader(said: *mut c_void, kind: u32, shader: *const c_char) {
    let shader = name(shader);
    if shader != "null" {
        say(said, format!("{} {shader}", kind as u8 as char));
    }
}
unsafe extern "C-unwind" fn compile_with(_: *mut c_void, _: u32) {}
/// The shaders have all pictures and no samplers.
unsafe extern "C-unwind" fn find(said: *mut c_void, asked: *const c_char, found: *mut Found) -> u32 {
    let asked = name(asked);
    if asked.starts_with("smp") {
        return 0;
    }
    *found = Found { kind: PICTURE, place: 7, ..Found::default() };
    say(said, asked);
    1
}
unsafe extern "C-unwind" fn finish(said: *mut c_void, _: &Done) {
    say(said, "end".into());
}
unsafe extern "C-unwind" fn element(said: *mut c_void, _: u32, _: &Element) {
    let said = &mut *said.cast::<Said>();
    let now = std::mem::take(&mut said.now);
    said.elements.push(now);
}
unsafe extern "C-unwind" fn no_detail(_: *mut c_void, _: *const c_char, _: *mut Detail) -> u32 {
    0
}
unsafe extern "C-unwind" fn no(_: *mut c_void, _: *const c_char) -> u32 {
    0
}
unsafe extern "C-unwind" fn no_bump(_: *mut c_void, _: *const c_char) -> *const c_char {
    null()
}
unsafe extern "C-unwind" fn has_script(_: *mut c_void, script: *const c_char, function: *const c_char) -> u32 {
    (name(script) == "a_script" && ["normal", "l_spot"].contains(&&*name(function))).into()
}
unsafe extern "C-unwind" fn script(said: *mut c_void, _: *const c_char, function: *const c_char, r: *mut c_void, pictures: &[*const c_char; 3]) {
    say(said, format!("{} {} {} {}", name(function), name(pictures[0]), name(pictures[1]), name(pictures[2])));
    let r = &mut *r.cast::<Recorder>();
    for shader in [c"one", c"two"] {
        recorder::xr_rs_recorder_pass(r, shader.as_ptr(), null(), shader.as_ptr());
    }
}
unsafe extern "C-unwind" fn fatal(what: *const c_char) {
    panic!("{}", name(what));
}

fn made(options: u32, make: impl FnOnce(&Host)) -> Vec<Vec<String>> {
    let mut said = Said::default();
    let pictures = [c"wall\\brick".as_ptr()];
    let host = Host {
        to: (&raw mut said).cast(),
        begin: nothing,
        shader,
        compile_with,
        find,
        fog: nothing,
        finish,
        element,
        water: nothing,
        detail: no_detail,
        usage: no,
        steep: no,
        bump: no_bump,
        detail_bump: no_bump,
        has_file: no,
        has_script,
        script,
        fatal,
        pictures: pictures.as_ptr(),
        picture_count: 1,
        options,
    };
    make(&host);
    said.elements
}

/// A part of `shaders.xr`: the general properties, and `more`
fn part(kind: &[u8; 8], version: u16, more: &[(u32, &[u8])]) -> Vec<u8> {
    let mut data: Vec<u8> = kind.iter().rev().copied().collect();
    data.extend([0; 128 + 32 + 4]);
    data.extend(version.to_le_bytes());
    data.extend([0; 2]);
    let mut name = [0; 64];
    name[..6].copy_from_slice(b"$base0");
    let general: [(u32, &[u8]); 6] =
        [(0, b""), (4, &[1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0]), (6, &[0; 4]), (0, b""), (3, &name), (1, &[0; 64])];
    for (kind, value) in general.iter().chain(more) {
        data.extend(kind.to_le_bytes());
        data.extend(b"Name\0");
        data.extend(*value);
    }
    data
}

#[test]
fn a_wall_is_drawn_near_far_and_for_shadows() {
    let data = part(b"V       ", 0, &[]);
    let mut problem = 9;
    let wall = unsafe { materials::xr_rs_material_read(data.as_ptr(), data.len() as u32, &mut problem) };
    assert_eq!(problem, 0);
    let all = made(0, |host| recorder::xr_rs_shader_from_material(host, unsafe { &*wall }));
    assert_eq!(all[0][..3], ["p deffer_base_flat", "v deffer_base_flat", "s_base"]);
    assert_eq!(all[2], ["p dumb", "v shadow_direct_base", "s_base", "end"]);
    assert!(all.len() == 6 && all[3].is_empty());
    unsafe { materials::xr_rs_material_delete(wall) };
}

#[test]
fn a_damaged_or_unknown_material_is_none() {
    let mut problem = 9;
    let mut read = |data: &[u8]| {
        let material = unsafe { materials::xr_rs_material_read(data.as_ptr(), data.len() as u32, &mut problem) };
        assert!(material.is_null());
        problem
    };
    // Not a kind of this renderer, and the shadows of the old one, which are left out without a word
    assert_eq!(read(&part(b"BLUR    ", 0, &[])), 2);
    assert_eq!(read(&part(b"SH_WORLD", 0, &[])), 0);
    // It ends before the kind of triangles.
    assert_eq!(read(&part(b"V       ", 1, &[])), 1);
    // More names than there are bytes
    assert_eq!(read(&part(b"V       ", 1, &[(7, &[0, 0, 0, 0, 255, 255, 255, 255])])), 1);
    // Another property
    assert_eq!(read(&part(b"D_STILL ", 0, &[(4, &[0; 12])])), 1);
    assert_eq!(read(b"V"), 1);
}

#[test]
fn a_script_is_asked_for_each_element_that_it_has() {
    let all = made(0, |host| unsafe { recorder::xr_rs_shader_from_script(host, c"a_script".as_ptr()) });
    let element = |function: &str| [&*format!("{function} wall\\brick null null"), "p one", "v one", "end", "p two", "v two", "end"].map(String::from);
    assert_eq!(all, [element("normal"), element("normal"), element("l_spot")]);
}

#[test]
fn only_effects_that_there_are() {
    assert_eq!(made(0, |host| assert_eq!(recorder::xr_rs_shader_from_effect(host, 0, -1), 1)).len(), 6);
    assert!(made(0, |host| assert_eq!(recorder::xr_rs_shader_from_effect(host, 60, -1), 0)).is_empty());
}
