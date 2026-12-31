//! Files and parts of them that scripts read value by value (`reader`), a class of Rust whose objects are the engine's `IReader`, and
//! `r_file_as_string`. Before: `script_reader_script.cpp`.

use super::bind::offer::{free, known, offer_to_all, overload, Answer, Nothing, Out, Text};
use super::bind::whole::Whole;
use super::lua::{lua, State};
use crate::file_system::{game::files, read_ffi::xr_rs_read_text};
use crate::math::{pack, Vec3};
use crate::net_packet::{unpack16, unpack8};
use core::ffi::{c_char, CStr};
use core::ptr::null;

/// `IReader`
#[repr(C)]
pub struct Reader {
    _functions: usize,
    _last_chunk: u32,
    data: *const u8,
    at: i32,
    size: i32,
    _next_chunk: i32,
    /// From `data` to the end of the file, if that is more than `size`
    room: i32,
}
known!(Reader = "IReader@");
type R = *mut Reader;

/// The next bytes, also from behind the end of a chunk, as in C++. Behind the end of the file are zeros; C++ gave what lay there.
pub unsafe fn read<const N: usize>(r: R) -> [u8; N] {
    let r = &mut *r;
    let mut bytes = [0; N];
    if let (Ok(at), Ok(size)) = (usize::try_from(r.at), usize::try_from(r.size.max(r.room))) {
        if at < size {
            core::ptr::copy_nonoverlapping(r.data.add(at), bytes.as_mut_ptr(), N.min(size - at));
        }
    }
    r.at = r.at.wrapping_add(N as i32);
    bytes
}

/// Everything behind this place, up to the end of the chunk
pub(crate) unsafe fn left<'a>(r: R) -> &'a [u8] {
    let r = &*r;
    match (usize::try_from(r.at), usize::try_from(r.size)) {
        (Ok(at), Ok(size)) if at < size => core::slice::from_raw_parts(r.data.add(at), size - at),
        _ => &[],
    }
}
pub(crate) unsafe fn skip(r: R, bytes: i32) {
    (*r).at += bytes;
}

unsafe fn float(r: R) -> f32 {
    f32::from_le_bytes(read(r))
}

unsafe fn number16(r: R) -> u16 {
    u16::from_le_bytes(read(r))
}

/// Up to the next zero, or to the end of the file. The text lies in the file until Lua has made its own of it.
unsafe fn text(r: R) -> &'static [u8] {
    let (mut start, mut length) = (null::<c_char>(), 0);
    xr_rs_read_text((*r).data, (*r).size.max((*r).room), &raw mut (*r).at, &mut start, &mut length);
    core::slice::from_raw_parts(start.cast(), length as usize)
}

/// All that is in a file of this name
struct File(Text);

impl Answer for File {
    unsafe fn give(self, l: *mut State) -> i32 {
        let Self(name) = self;
        let path = if name.0.is_null() { &b""[..] } else { CStr::from_ptr(name.0).to_bytes() };
        let file = files().exists(None, path).then(|| files().open(path)).flatten();
        let Some(file) = file else {
            let lua = lua();
            lua.push(l, b"Not found file: ");
            lua.push(l, if name.0.is_null() { b"(null)" } else { path });
            (lua.concat)(l, 2);
            return (lua.error)(l);
        };
        lua().push(l, &file);
        1
    }
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_readers(l: *mut State) {
    Whole::<Reader>::new(c"reader")
        .functions(vec![
            (c"r_seek", vec![overload(|r: R, to: i32| {
                (*r).at = to;
                Nothing
            })]),
            (c"r_tell", vec![overload(|r: R| f64::from((*r).at))]),
            (c"r_vec3", vec![overload(|r: R, to: Out<Vec3>| {
                *to.0 = Vec3::new(float(r), float(r), float(r));
                Nothing
            })]),
            (c"r_bool", vec![overload(|r: R| read::<1>(r) != [0])]),
            (c"r_float", vec![overload(|r: R| float(r))]),
            (c"r_u64", vec![overload(|r: R| u64::from_le_bytes(read(r)) as f64)]),
            (c"r_s64", vec![overload(|r: R| i64::from_le_bytes(read(r)) as f64)]),
            (c"r_u32", vec![overload(|r: R| f64::from(u32::from_le_bytes(read(r))))]),
            (c"r_s32", vec![overload(|r: R| f64::from(i32::from_le_bytes(read(r))))]),
            (c"r_u16", vec![overload(|r: R| f64::from(number16(r)))]),
            (c"r_s16", vec![overload(|r: R| f64::from(i16::from_le_bytes(read(r))))]),
            (c"r_u8", vec![overload(|r: R| f64::from(u8::from_le_bytes(read(r))))]),
            (c"r_s8", vec![overload(|r: R| f64::from(i8::from_le_bytes(read(r))))]),
            (c"r_float_q16", vec![overload(|r: R, min: f32, max: f32| unpack16(number16(r), min, max))]),
            (c"r_float_q8", vec![overload(|r: R, min: f32, max: f32| unpack8(read::<1>(r)[0], min, max))]),
            (c"r_angle16", vec![overload(|r: R| unpack16(number16(r), 0.0, core::f32::consts::TAU))]),
            (c"r_angle8", vec![overload(|r: R| unpack8(read::<1>(r)[0], 0.0, core::f32::consts::TAU))]),
            (c"r_dir", vec![overload(|r: R, to: Out<Vec3>| {
                *to.0 = pack::from_dir(number16(r));
                Nothing
            })]),
            // A direction with a length
            (c"r_sdir", vec![overload(|r: R, to: Out<Vec3>| {
                let dir = pack::from_dir(number16(r));
                *to.0 = dir * float(r);
                Nothing
            })]),
            (c"r_stringZ", vec![overload(|r: R| text(r))]),
            (c"r_elapsed", vec![overload(|r: R| f64::from((*r).size.wrapping_sub((*r).at)))]),
            (c"r_advance", vec![overload(|r: R, by: i32| {
                (*r).at = (*r).at.wrapping_add(by);
                Nothing
            })]),
            (c"r_eof", vec![overload(|r: R| (*r).size.wrapping_sub((*r).at) <= 0)]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"r_file_as_string", free(|name: Text| File(name)))]);
}
