//! The scripts (`.s`) of the renderer's own Lua: each file is a table with the functions that make its shaders.

use super::bind::call::call_script;
use super::bind::offer::{free, known, offer_to_all, overload, Answer, New, Nothing, Text};
use super::bind::whole::Whole;
use super::engine::c_text;
use super::lua::{self, Lua, State};
use crate::file_system::game;
use crate::graphics::blenders::recorder::*;
use crate::graphics::blenders::{state, Element};
use crate::graphics::engine::engine;
use core::ffi::{c_char, c_int, CStr};

/// The names between the dots. None if nothing comes after the last one.
fn parts(space: &[u8]) -> impl Iterator<Item = Option<&[u8]>> {
    let mut parts = space.split(|&c| c == b'.').peekable();
    core::iter::from_fn(move || {
        let part = parts.next()?;
        Some((!part.is_empty() || parts.peek().is_some()).then_some(part))
    })
}

/// If the script `space` (names with a dot in them are tables in tables) has a function with this name
unsafe fn has(lua: &Lua, l: *mut State, space: &[u8], name: &[u8]) -> bool {
    let top = (lua.gettop)(l);
    (lua.pushvalue)(l, lua::GLOBALS);
    for part in parts(space) {
        if !part.is_some_and(|part| lua.rawget_name(l, part) == lua::TABLE) {
            (lua.settop)(l, top);
            return false;
        }
    }
    let has = lua.rawget_name(l, name) == lua::FUNCTION;
    (lua.settop)(l, top);
    has
}

/// Puts the table `space` on the stack and makes what is missing of it. The error text if something else has its name.
unsafe fn make_space(lua: &Lua, l: *mut State, space: &[u8]) -> Result<(), &'static [u8]> {
    (lua.pushvalue)(l, lua::GLOBALS);
    for part in parts(space) {
        let Some(part) = part else { return Err(b" is incorrect!") };
        lua.push(l, part);
        (lua.gettable)(l, -2);
        match (lua.kind)(l, -1) {
            lua::TABLE => {}
            lua::NIL => {
                lua.pop(l, 1);
                (lua.createtable)(l, 0, 0);
                lua.push(l, part);
                (lua.pushvalue)(l, -2);
                (lua.settable)(l, -4);
            }
            _ => return Err(b" is already being used by the non-table object!"),
        }
        (lua.remove)(l, -2);
    }
    Ok(())
}

/// Every pair of the table at `from`, with the key and the value on the stack. `use_it` leaves both there.
unsafe fn each(lua: &Lua, l: *mut State, from: c_int, mut use_it: impl FnMut()) {
    (lua.pushnil)(l);
    while (lua.next)(l, from) != 0 {
        use_it();
        lua.pop(l, 1);
    }
}

/// Runs a script. What it adds to the globals is put in the table with its name, and is no global any more. What it
/// gives another value stays one.
unsafe fn load(lua: &Lua, l: *mut State, path: &CStr, space: &[u8], text: &[u8], log: Log) {
    let say = |parts: &[&[u8]]| log(c_text(parts).as_ptr());
    let top = (lua.gettop)(l);
    if let Err(wrong) = make_space(lua, l, space) {
        say(&[b"! [LUA] the namespace name ", space, wrong]);
        return (lua.settop)(l, top);
    }
    let (own, before) = (top + 1, top + 2);
    (lua.createtable)(l, 0, 0);
    each(lua, l, lua::GLOBALS, || {
        (lua.pushvalue)(l, -2);
        (lua.pushvalue)(l, -2);
        (lua.rawset)(l, before);
    });
    let all = [b"local this = ", space, b"\n", text].concat();
    let name = c_text(&[b"@", path.to_bytes()]);
    // Nobody hears of a script that is no Lua
    if (lua.loadbuffer)(l, all.as_ptr().cast(), all.len(), name.as_ptr()) == 0 {
        if (lua.pcall)(l, 0, 0, 0) != 0 {
            say(&[lua.text(l, -1).unwrap_or(b"")]);
        } else {
            each(lua, l, lua::GLOBALS, || {
                (lua.pushvalue)(l, -2);
                (lua.rawget)(l, before);
                let is_new = (lua.kind)(l, -1) == lua::NIL;
                lua.pop(l, 1);
                if is_new {
                    (lua.pushvalue)(l, -2);
                    (lua.pushnil)(l);
                    (lua.settable)(l, lua::GLOBALS);
                    (lua.pushvalue)(l, -2);
                    (lua.pushvalue)(l, -2);
                    (lua.settable)(l, own);
                }
            });
        }
    }
    (lua.settop)(l, top);
}

pub type Log = unsafe extern "C-unwind" fn(*const c_char);

/// # Safety
/// `l` is a Lua that luabind was opened for, the texts end with a zero and `text` has `size` bytes.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_script_load(
    l: *mut State,
    path: *const c_char,
    space: *const c_char,
    text: *const u8,
    size: usize,
    log: Log,
) {
    let text = if size == 0 { &[] } else { core::slice::from_raw_parts(text, size) };
    load(lua::lua(), l, CStr::from_ptr(path), CStr::from_ptr(space).to_bytes(), text, log);
}

/// If the script `space` has a function with this name
///
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_script_has(l: *mut State, space: *const c_char, name: *const c_char) -> bool {
    has(lua::lua(), l, CStr::from_ptr(space).to_bytes(), CStr::from_ptr(name).to_bytes())
}

/// The same for library.rs
pub unsafe fn has_function(l: *mut State, script: &CStr, name: &CStr) -> bool {
    has(lua::lua(), l, script.to_bytes(), name.to_bytes())
}

// ---- What scripts tell the recorder with -------------------------------------------------------------------------

/// `_compiler`
#[derive(Clone, Copy)]
struct Compiler(*mut Recorder<'static>);
/// `_dx10sampler`: one of the pass that was begun last. `MAX` if its shaders do not have it
#[derive(Clone, Copy)]
struct Sampler(*mut Recorder<'static>, u32);
/// `_dx10options`
#[derive(Clone, Copy)]
struct Options(#[allow(dead_code)] u8);
/// These only have numbers.
struct Blend;
struct Compare;
struct Stencil;
known!(Compiler Sampler Options Blend Compare Stencil);

type C = *mut Compiler;

unsafe fn element<'a>(c: C) -> &'a mut Element {
    xr_rs_recorder_element(&mut *(*c).0)
}
unsafe fn set(c: C, what: u32, value: u32) {
    xr_rs_recorder_state(&mut *(*c).0, what, value);
}
unsafe fn begin(c: C, vertex: Text, geometry: Text, pixel: Text) {
    xr_rs_recorder_pass(&mut *(*c).0, vertex.0, geometry.0, pixel.0);
}
unsafe fn colors(c: C, red: bool, green: bool, blue: bool, alpha: bool) {
    xr_rs_recorder_colors(&mut *(*c).0, red as u32 | (green as u32) << 1 | (blue as u32) << 2 | (alpha as u32) << 3);
}

unsafe fn register(l: *mut State) {
    offer_to_all(l, &[(c"log", free(|text: Text| {
        let text = if text.0.is_null() { c"" } else { CStr::from_ptr(text.0) };
        engine().say([b"[LUA] ", text.to_bytes()].concat());
        Nothing
    }))]);
    Whole::<Options>::new(c"_dx10options")
        .functions(vec![
            (c"dx10_msaa_alphatest_atoc", vec![overload(|_: *mut Options| engine().options().dx10_msaa_alphatest == 1)]),
            (c"getLevel", vec![overload(|_: *mut Options| {
                let level = (engine().level)();
                Text(if level.is_null() { c"NULL MAP".as_ptr() } else { level })
            })]),
        ])
        .register(l, None);
    Whole::<Sampler>::new(c"_dx10sampler")
        .functions(vec![(c"clamp", vec![overload(|s: *mut Sampler| {
            if (*s).1 != u32::MAX {
                xr_rs_recorder_clamp(&mut *(*s).0, (*s).1);
            }
        })])])
        .register(l, None);
    Whole::<Compiler>::new(c"_compiler")
        .made_by(|from: Compiler| from)
        .functions(vec![
            (
                c"begin",
                vec![
                    overload(|c: C, vertex: Text, pixel: Text| begin(c, vertex, Text(core::ptr::null()), pixel)),
                    overload(|c: C, vertex: Text, geometry: Text, pixel: Text| begin(c, vertex, geometry, pixel)),
                ],
            ),
            (c"sorting", vec![overload(|c: C, priority: i32, strict: bool| {
                element(c).priority = priority as u32;
                element(c).strict = strict.into();
            })]),
            (c"emissive", vec![overload(|c: C, on: bool| element(c).emissive = on.into())]),
            (c"distort", vec![overload(|c: C, on: bool| element(c).distort = on.into())]),
            (c"wmark", vec![overload(|c: C, on: bool| element(c).wallmark = on.into())]),
            (c"scopelense", vec![overload(|c: C, part: u32| element(c).lens = part)]),
            (c"afterupscaling", vec![overload(|c: C, on: bool| element(c).after_upscaling = on.into())]),
            (c"fog", vec![overload(|c: C, on: bool| {
                set(c, state::LIGHTING, 0);
                set(c, state::FOG, on.into());
            })]),
            (c"zb", vec![overload(|c: C, test: bool, write: bool| xr_rs_recorder_depth(&mut *(*c).0, test, write))]),
            (c"blend", vec![overload(|c: C, on: bool, from: u32, to: u32| xr_rs_recorder_blend(&mut *(*c).0, on, from, to))]),
            (c"aref", vec![overload(|c: C, on: bool, alpha: u32| xr_rs_recorder_holes(&mut *(*c).0, on, alpha))]),
            (c"dx10color_write_enable", vec![overload(|c: C, r: bool, g: bool, b: bool, a: bool| colors(c, r, g, b, a))]),
            (c"color_write_enable", vec![overload(|c: C, r: bool, g: bool, b: bool, a: bool| colors(c, r, g, b, a))]),
            (c"dx10texture", vec![overload(|c: C, name: Text, picture: Text| xr_rs_recorder_texture(&mut *(*c).0, name.0, picture.0))]),
            (c"dx10stencil", vec![overload(|c: C, on: bool, compare: u32, read: u32, write: u32, fail: u32, pass: u32, depth_fail: u32| {
                xr_rs_recorder_stencil(&mut *(*c).0, on, &[compare, read, write, fail, pass, depth_fail])
            })]),
            (c"dx10stencil_ref", vec![overload(|c: C, value: u32| set(c, state::STENCIL_REFERENCE, value))]),
            (c"dx10cullmode", vec![overload(|c: C, value: u32| set(c, state::CULL, value))]),
            (c"dx10atoc", vec![overload(|c: C, on: bool| set(c, state::COVERAGE, on.into()))]),
            (c"dx10zfunc", vec![overload(|c: C, value: u32| set(c, state::DEPTH, value))]),
            (c"dx10sampler", vec![overload(|c: C, name: Text| New(Sampler((*c).0, xr_rs_recorder_sampler(&mut *(*c).0, name.0))))]),
            (c"dx10Options", vec![overload(|_: C| New(Options(0)))]),
        ])
        .register(l, None);
    // As Direct3D 9 has them
    let blends = [c"zero", c"one", c"srccolor", c"invsrccolor", c"srcalpha", c"invsrcalpha", c"destalpha", c"invdestalpha", c"destcolor", c"invdestcolor", c"srcalphasat"];
    let compares = [c"never", c"less", c"equal", c"lessequal", c"greater", c"notequal", c"greaterequal", c"always"];
    let stencils = [c"keep", c"zero", c"replace", c"incrsat", c"decrsat", c"invert", c"incr", c"decr"];
    Whole::<Blend>::new(c"blend").constants(&from_one(&blends)).register(l, None);
    Whole::<Compare>::new(c"cmp_func").constants(&from_one(&compares)).register(l, None);
    Whole::<Stencil>::new(c"stencil_op").constants(&from_one(&stencils)).register(l, None);
}
fn from_one(names: &[&'static CStr]) -> Vec<(&'static CStr, c_int)> {
    names.iter().copied().zip(1..).collect()
}

/// A Lua with all the scripts of the renderer. Null if there is no memory for it
pub unsafe fn open() -> *mut State {
    let engine = engine();
    let l = (engine.open_lua)();
    if l.is_null() {
        engine.say("! ERROR : Cannot initialize LUA VM!");
        return l;
    }
    register(l);
    let files = game::files();
    let folder = files.path_in(c"$game_shaders$", b"r3\\");
    for file in files.list(&folder, b"*.s") {
        let Some(name) = file.strip_suffix(b".s").filter(|name| !name.contains(&b'\\')) else { continue };
        let path = [&folder as &[u8], &file].concat();
        let Some(text) = files.open(&path) else { engine.stop([b"cannot open " as &[u8], &path].concat()); continue };
        load(lua::lua(), l, &c_text(&[&path]), if name.is_empty() { b"_G" } else { name }, &text, engine.log);
    }
    l
}

/// Lets a function of a script tell the recorder. An error in it ends the game.
pub unsafe fn run(l: *mut State, script: &CStr, function: &CStr, recorder: *mut Recorder, pictures: &[*const c_char; 3]) {
    let lua = lua::lua();
    let top = (lua.gettop)(l);
    (lua.pushvalue)(l, lua::GLOBALS);
    for part in parts(script.to_bytes()).flatten() {
        lua.rawget_name(l, part);
    }
    lua.rawget_name(l, function.to_bytes());
    New(Compiler(recorder.cast())).give(l);
    pictures.iter().for_each(|&picture| (lua.pushstring)(l, picture));
    call_script(l, 4, 0);
    (lua.settop)(l, top);
}
