//! What scripts write into packets and read from them, `net_packet`. States of objects are saved and loaded this way, value by value.
//! The class is Rust's, with the memory of the engine's `NET_Packet`.

use super::bind::offer::{free, known, offer_to_all, overload, New, Nothing, Out, Pointer, Text, There};
use super::bind::whole::Whole;
use super::lua::State;
use crate::math::{Matrix, Vec3};
use crate::net_packet::{NetPacket, PacketError};
use core::ffi::CStr;

/// `ClientID`: who a packet is from or for
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq)]
struct Client(u32);
known!(NetPacket = "NET_Packet@", Client = "ClientID@");
type P = *mut NetPacket;

/// What a script is told. Before, the game ended, or read and wrote what lay behind the packet.
struct Fault(&'static str);

impl AsRef<[u8]> for Fault {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl From<PacketError> for Fault {
    fn from(error: PacketError) -> Self {
        Self(match error {
            PacketError::WriteOverflow => "NET_Packet overflow: write exceeds 16 KB packet limit",
            PacketError::OutOfBuffer => "NET_Packet: read behind the end of the packet's 16 KB",
            PacketError::StringTooLong => "NET_Packet: text too long",
        })
    }
}

fn written(done: Result<(), PacketError>) -> Result<Nothing, Fault> {
    done?;
    Ok(Nothing)
}

fn number<T: Into<f64>>(read: Result<T, PacketError>) -> Result<f64, Fault> {
    Ok(read?.into())
}

unsafe fn write_text(p: P, text: Text) -> Result<Nothing, Fault> {
    if text.0.is_null() {
        return Err(Fault("w_stringZ: a text is missing"));
    }
    written((*p).w_string_z(CStr::from_ptr(text.0).to_bytes()))
}

/// The text lies in the packet until Lua has made its own of it.
unsafe fn read_text(p: P) -> Result<&'static [u8], Fault> {
    let from = (*p).r_tell();
    (*p).skip_string_z()?;
    let length = (*p).r_tell() - from - 1;
    Ok(core::slice::from_raw_parts((&raw const (*p).data).cast::<u8>().add(from as usize), length as usize))
}

/// Tells an object of the script what it is. The packet stays where it is if that fails.
fn fill<T, U: Into<T>>(out: Out<T>, read: Result<U, PacketError>) -> Result<Nothing, Fault> {
    let read = read?.into();
    // SAFETY: the object is there while the function runs.
    unsafe { *out.0 = read };
    Ok(Nothing)
}

fn vector([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_packets(l: *mut State) {
    offer_to_all(l, &[(c"script_server_object_version", free(|| f64::from(crate::alife::game::script_version())))]);
    Whole::<Client>::new(c"ClientID")
        .made_by(|| Client(0))
        .functions(vec![
            (c"value", vec![overload(|c: *const Client| f64::from((*c).0))]),
            (c"set", vec![overload(|c: &mut Client, id: u32| {
                c.0 = id;
                Nothing
            })]),
            (c"__eq", vec![overload(|c: *const Client, other: Client| *c == other)]),
        ])
        .register(l, None);
    Whole::<NetPacket>::new(c"net_packet")
        // 16 KB, which would lie on the stack otherwise
        .made_there_by(|| Box::into_raw(NetPacket::new()))
        .functions(vec![
            (c"w_begin", vec![overload(|p: P, kind: u16| written((*p).w_begin(kind)))]),
            (c"w_tell", vec![overload(|p: P| f64::from((*p).w_tell()))]),
            (c"w_vec3", vec![overload(|p: P, v: Vec3| written((*p).w_vec3([v.x, v.y, v.z])))]),
            (c"w_float", vec![overload(|p: P, a: f32| written((*p).w_float(a)))]),
            (c"w_u64", vec![overload(|p: P, a: u64| written((*p).w_u64(a)))]),
            (c"w_s64", vec![overload(|p: P, a: i64| written((*p).w_s64(a)))]),
            (c"w_u32", vec![overload(|p: P, a: u32| written((*p).w_u32(a)))]),
            (c"w_s32", vec![overload(|p: P, a: i32| written((*p).w_s32(a)))]),
            (c"w_u16", vec![overload(|p: P, a: u16| written((*p).w_u16(a)))]),
            (c"w_s16", vec![overload(|p: P, a: i16| written((*p).w_s16(a)))]),
            (c"w_u8", vec![overload(|p: P, a: u8| written((*p).w_u8(a)))]),
            (c"w_bool", vec![overload(|p: P, a: bool| written((*p).w_u8(a as u8)))]),
            (c"w_float_q16", vec![overload(|p: P, a: f32, min: f32, max: f32| written((*p).w_float_q16(a, min, max)))]),
            (c"w_float_q8", vec![overload(|p: P, a: f32, min: f32, max: f32| written((*p).w_float_q8(a, min, max)))]),
            (c"w_angle16", vec![overload(|p: P, a: f32| written((*p).w_angle16(a)))]),
            (c"w_angle8", vec![overload(|p: P, a: f32| written((*p).w_angle8(a)))]),
            (c"w_dir", vec![overload(|p: P, v: Vec3| written((*p).w_dir([v.x, v.y, v.z])))]),
            (c"w_sdir", vec![overload(|p: P, v: Vec3| written((*p).w_sdir([v.x, v.y, v.z])))]),
            (c"w_stringZ", vec![overload(|p: P, text: Text| write_text(p, text))]),
            // What the script believes to be the kind is not looked at.
            (c"r_begin", vec![overload(|p: P, _kind: u16| f64::from((*p).r_begin().1))]),
            (
                c"r_seek",
                vec![overload(|p: P, to: u32| {
                    (*p).r_seek(to);
                    Nothing
                })],
            ),
            (c"r_tell", vec![overload(|p: P| f64::from((*p).r_tell()))]),
            (
                c"r_vec3",
                vec![overload(|p: P| -> Result<_, Fault> {
                    let [x, y, z] = (*p).r_vec3()?;
                    Ok(New(Vec3::new(x, y, z)))
                })],
            ),
            (c"r_bool", vec![overload(|p: P| -> Result<bool, Fault> { Ok((*p).r_u8()? != 0) })]),
            (c"r_float", vec![overload(|p: P| number((*p).r_float()))]),
            (c"r_u64", vec![overload(|p: P| -> Result<f64, Fault> { Ok((*p).r_u64()? as f64) })]),
            (c"r_s64", vec![overload(|p: P| -> Result<f64, Fault> { Ok((*p).r_s64()? as f64) })]),
            (c"r_u32", vec![overload(|p: P| number((*p).r_u32()))]),
            (c"r_s32", vec![overload(|p: P| number((*p).r_s32()))]),
            (c"r_u16", vec![overload(|p: P| number((*p).r_u16()))]),
            (c"r_s16", vec![overload(|p: P| number((*p).r_s16()))]),
            (c"r_u8", vec![overload(|p: P| number((*p).r_u8()))]),
            (c"r_s8", vec![overload(|p: P| number((*p).r_s8()))]),
            (c"r_stringZ", vec![overload(|p: P| read_text(p))]),
            (c"r_elapsed", vec![overload(|p: P| f64::from((*p).r_elapsed()))]),
            (
                c"r_advance",
                vec![overload(|p: P, size: u32| {
                    (*p).r_advance(size);
                    Nothing
                })],
            ),
            (c"r_eof", vec![overload(|p: P| (*p).r_eof())]),
            (c"w_matrix", vec![overload(|p: P, m: There<Pointer<Matrix>>| {
                let Matrix { i, j, k, c, .. } = *m.0 .0;
                written((*p).w_matrix(&[i, j, k, c].map(|row| [row.x, row.y, row.z, 0.0])))
            })]),
            (c"w_clientID", vec![overload(|p: P, c: There<Pointer<Client>>| written((*p).w_client_id((*c.0 .0).0)))]),
            // Where a chunk begins, for the function that closes it. C++ wanted to fill a number that the script brings along, so scripts
            // could not call it. The same is true of `r_float_q16` and the three below.
            (c"w_chunk_open8", vec![overload(|p: P| number((*p).w_chunk_open8()))]),
            (c"w_chunk_close8", vec![overload(|p: P, from: u32| written((*p).w_chunk_close8(from)))]),
            (c"w_chunk_open16", vec![overload(|p: P| number((*p).w_chunk_open16()))]),
            (c"w_chunk_close16", vec![overload(|p: P, from: u32| written((*p).w_chunk_close16(from)))]),
            (c"r_float_q16", vec![overload(|p: P, min: f32, max: f32| number((*p).r_float_q16(min, max)))]),
            (c"r_float_q8", vec![overload(|p: P, min: f32, max: f32| number((*p).r_float_q8(min, max)))]),
            (c"r_angle16", vec![overload(|p: P| number((*p).r_angle16()))]),
            (c"r_angle8", vec![overload(|p: P| number((*p).r_angle8()))]),
            (c"r_dir", vec![overload(|p: P, to: Out<Vec3>| fill(to, (*p).r_dir().map(vector)))]),
            (c"r_sdir", vec![overload(|p: P, to: Out<Vec3>| fill(to, (*p).r_sdir().map(vector)))]),
            (c"r_matrix", vec![overload(|p: P, to: Out<Matrix>| {
                fill(to, (*p).r_matrix().map(|m| {
                    let [i, j, k, c] = m.map(|[x, y, z, _]| Vec3::new(x, y, z));
                    Matrix { i, j, k, c, ..Matrix::IDENTITY }
                }))
            })]),
            (c"r_clientID", vec![overload(|p: P| -> Result<_, Fault> { Ok(New(Client((*p).r_client_id()?))) })]),
        ])
        .register(l, None);
}
