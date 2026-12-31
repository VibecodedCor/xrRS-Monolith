//! The packet reader/writer, ported from `NET_Packet` in `src/xrCore/net_utils.h` and
//! `src/xrCore/NET_utils.cpp`, with the helpers it leans on: `iFloor`/`iCeil`
//! (`_bitwise.h`), `angle_normalize` (`vector.h`) and the 16-bit unit vector packing
//! (`_compressed_normal.cpp`).
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt`
//! (keep the notice, no commercial use).
//!
//! Every spawn packet, every saved object and every network event of the game is laid
//! out with these primitives, so they are the bottom of the game data formats.
//!
//! [`NetPacket`] has the memory layout of the C++ `NET_Packet` (`#pragma pack(1)`:
//! 16384 data bytes, then `count`, `r_pos`, `timeReceive`), so the functions at the end
//! of this file work directly on the engine's own packets.
//!
//! Kept exactly as in the C++:
//! * reads do not look at `count`: reading past the written part returns whatever
//!   bytes are in the buffer (the engine checks this only in debug builds);
//! * `w_seek` changes only bytes that are written already;
//! * the quantised floats, angles and directions use the same single-precision steps
//!   in the same order, and `iFloor` keeps its behaviour for huge values, infinities
//!   and NaN (shift counts wrap at 32, as on x86).
//!
//! Differences that callers can rely on:
//! * nothing reads or writes outside the 16 KB buffer. Where the C++ would run off the
//!   end (a read, a `w_seek`, or a string with no terminator before the end of the
//!   buffer) the call fails with [`PacketError::OutOfBuffer`] and changes nothing;
//! * a write that does not fit fails with [`PacketError::WriteOverflow`], where the
//!   engine stops with "NET_Packet overflow". A call made of several writes
//!   (`w_sdir`, `w_matrix`) keeps the parts that fitted, as the C++ does.

use crate::math::{pack, Vec3};

/// `NET_PacketSizeLimit`
pub const NET_PACKET_SIZE_LIMIT: usize = 16 * 1024;
const LIMIT: u32 = NET_PACKET_SIZE_LIMIT as u32;

/// `PI_MUL_2`
pub const PI_MUL_2: f32 = 6.283_185_307_179_586_476_925_286_766_559_0_f32;
/// `EPS_S`
pub const EPS_S: f32 = 0.000_000_1_f32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketError {
    /// The write does not fit in the 16 KB packet (`R_ASSERT2` "NET_Packet overflow" in the C++).
    WriteOverflow,
    /// The call would touch memory outside the packet buffer (undefined in the C++).
    OutOfBuffer,
    /// `r_stringZ_s`: the string does not fit the caller's buffer (`R_ASSERT2` "buffer overrun").
    StringTooLong,
}

impl core::fmt::Display for PacketError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PacketError::WriteOverflow => "NET_Packet overflow: write exceeds 16 KB packet limit",
            PacketError::OutOfBuffer => "NET_Packet: access outside the packet buffer",
            PacketError::StringTooLong => "NET_Packet: buffer overrun",
        })
    }
}

impl std::error::Error for PacketError {}

pub type Result<T> = core::result::Result<T, PacketError>;

// ---- helpers from _bitwise.h and vector.h ---------------------------------------------

/// `iFloor` from `_bitwise.h`: floor by bit tricks. Shift counts wrap at 32, which is
/// what the compiled C++ does on x86.
pub fn i_floor(x: f32) -> i32 {
    let mut a = x.to_bits() as i32;
    let mut exponent = (127 + 31) - ((a >> 23) & 0xFF);
    let mut r = (((a as u32) << 8) | (1u32 << 31)).wrapping_shr(exponent as u32) as i32;
    exponent += 31 - 127;
    let imask = ((1i32.wrapping_shl(exponent as u32).wrapping_sub(1) >> 8) & a == 0) as i32;
    exponent -= (31 - 127) + 32;
    exponent >>= 31;
    a >>= 31;
    r = r.wrapping_sub(imask & a);
    r &= exponent;
    r ^= a;
    r
}

/// `iCeil` from `_bitwise.h`.
pub fn i_ceil(x: f32) -> i32 {
    let mut a = x.to_bits() as i32;
    let mut exponent = (127 + 31) - ((a >> 23) & 0xFF);
    let mut r = (((a as u32) << 8) | (1u32 << 31)).wrapping_shr(exponent as u32) as i32;
    exponent += 31 - 127;
    let imask = ((1i32.wrapping_shl(exponent as u32).wrapping_sub(1) >> 8) & a == 0) as i32;
    exponent -= (31 - 127) + 32;
    exponent >>= 31;
    a = !(a.wrapping_sub(1) >> 31);
    r = r.wrapping_sub(imask & a);
    r &= exponent;
    r ^= a;
    r.wrapping_neg()
}

/// `angle_normalize_always` from `vector.h`: any angle to 0..2PI.
pub fn angle_normalize_always(a: f32) -> f32 {
    let div = a / PI_MUL_2;
    let rnd = if div > 0.0 { i_floor(div) } else { i_ceil(div) };
    let mut frac = div - rnd as f32;
    if frac < 0.0 {
        frac += 1.0;
    }
    frac * PI_MUL_2
}

/// `angle_normalize` from `vector.h`.
pub fn angle_normalize(a: f32) -> f32 {
    if a >= 0.0 && a <= PI_MUL_2 {
        a
    } else {
        angle_normalize_always(a)
    }
}

// ---- _compressed_normal.cpp -----------------------------------------------------------

/// A number between `min` and `max` in 16 bits
pub fn pack16(v: f32, min: f32, max: f32) -> u16 {
    i_floor((v - min) / (max - min) * 65535.0 + 0.5) as u16
}

pub fn pack8(v: f32, min: f32, max: f32) -> u8 {
    i_floor((v - min) / (max - min) * 255.0 + 0.5) as u8
}

pub fn unpack16(v: u16, min: f32, max: f32) -> f32 {
    f32::from(v) * (max - min) / 65535.0 + min
}

/// Not quite the way back from [`pack8`]: `max` comes out a little smaller.
pub fn unpack8(v: u8, min: f32, max: f32) -> f32 {
    f32::from(v) / 255.0001 * (max - min) + min
}

/// `pvCompress`: a direction packed into 16 bits (3 sign bits, 6 + 7 bits of position).
pub fn pv_compress(vec: [f32; 3]) -> u16 {
    pack::dir(Vec3::new(vec[0], vec[1], vec[2]))
}

/// `pvDecompress`
#[inline]
pub fn pv_decompress(m: u16) -> [f32; 3] {
    let v = pack::from_dir(m);
    [v.x, v.y, v.z]
}

// ---- NET_Packet -----------------------------------------------------------------------

/// `NET_Packet`, with the same memory layout as the C++ class.
#[repr(C, packed)]
pub struct NetPacket {
    /// `B.data`
    pub data: [u8; NET_PACKET_SIZE_LIMIT],
    /// `B.count`: bytes written
    pub count: u32,
    /// read position
    pub r_pos: u32,
    /// `timeReceive`
    pub time_receive: u32,
}

/// `Fmatrix` as the packet sees it: rows i, j, k, c with their fourth members.
pub type Matrix = [[f32; 4]; 4];

fn terminated_len(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&b| b == 0)
}

impl NetPacket {
    /// An empty packet with a zeroed buffer, on the heap (it is 16 KB).
    /// The C++ constructor leaves everything uninitialised.
    pub fn new() -> Box<NetPacket> {
        // SAFETY: all-zero bytes are a valid NetPacket.
        unsafe { Box::<NetPacket>::new_zeroed().assume_init() }
    }

    /// `construct`: fills the packet with `bytes`.
    pub fn construct(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > NET_PACKET_SIZE_LIMIT {
            return Err(PacketError::OutOfBuffer);
        }
        self.data[..bytes.len()].copy_from_slice(bytes);
        self.count = bytes.len() as u32;
        Ok(())
    }

    /// The written part of the packet.
    pub fn bytes(&self) -> &[u8] {
        let n = (self.count as usize).min(NET_PACKET_SIZE_LIMIT);
        &self.data[..n]
    }

    // ---- writing ----

    pub fn write_start(&mut self) {
        self.count = 0;
    }

    pub fn w_begin(&mut self, kind: u16) -> Result<()> {
        self.count = 0;
        self.w_u16(kind)
    }

    /// `w`: appends bytes.
    pub fn w(&mut self, p: &[u8]) -> Result<()> {
        let count = self.count;
        if p.len() > NET_PACKET_SIZE_LIMIT || count > LIMIT - p.len() as u32 {
            return Err(PacketError::WriteOverflow);
        }
        self.data[count as usize..count as usize + p.len()].copy_from_slice(p);
        self.count = count + p.len() as u32;
        Ok(())
    }

    /// `w_seek`: overwrites bytes at `pos` without moving the write position. Only what is written already: scripts can name any place.
    pub fn w_seek(&mut self, pos: u32, p: &[u8]) -> Result<()> {
        if (self.count as usize).checked_sub(p.len()).is_none_or(|last| pos as usize > last) {
            return Err(PacketError::OutOfBuffer);
        }
        self.data[pos as usize..pos as usize + p.len()].copy_from_slice(p);
        Ok(())
    }

    pub fn w_tell(&self) -> u32 {
        self.count
    }

    pub fn w_float(&mut self, a: f32) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_vec3(&mut self, a: [f32; 3]) -> Result<()> {
        let mut b = [0u8; 12];
        for i in 0..3 {
            b[i * 4..i * 4 + 4].copy_from_slice(&a[i].to_le_bytes());
        }
        self.w(&b)
    }
    pub fn w_vec4(&mut self, a: [f32; 4]) -> Result<()> {
        let mut b = [0u8; 16];
        for i in 0..4 {
            b[i * 4..i * 4 + 4].copy_from_slice(&a[i].to_le_bytes());
        }
        self.w(&b)
    }
    pub fn w_u64(&mut self, a: u64) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_s64(&mut self, a: i64) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_u32(&mut self, a: u32) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_s32(&mut self, a: i32) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_u16(&mut self, a: u16) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_s16(&mut self, a: i16) -> Result<()> {
        self.w(&a.to_le_bytes())
    }
    pub fn w_u8(&mut self, a: u8) -> Result<()> {
        self.w(&[a])
    }
    pub fn w_s8(&mut self, a: i8) -> Result<()> {
        self.w(&[a as u8])
    }

    /// A float between `min` and `max` in 16 bits.
    pub fn w_float_q16(&mut self, a: f32, min: f32, max: f32) -> Result<()> {
        self.w_u16(pack16(a, min, max))
    }

    /// A float between `min` and `max` in 8 bits.
    pub fn w_float_q8(&mut self, a: f32, min: f32, max: f32) -> Result<()> {
        self.w_u8(pack8(a, min, max))
    }

    pub fn w_angle16(&mut self, a: f32) -> Result<()> {
        self.w_float_q16(angle_normalize(a), 0.0, PI_MUL_2)
    }
    pub fn w_angle8(&mut self, a: f32) -> Result<()> {
        self.w_float_q8(angle_normalize(a), 0.0, PI_MUL_2)
    }

    /// A unit direction in 16 bits.
    pub fn w_dir(&mut self, d: [f32; 3]) -> Result<()> {
        self.w_u16(pv_compress(d))
    }

    /// A direction with its length: 16 bits of direction, then the length as a float.
    pub fn w_sdir(&mut self, d: [f32; 3]) -> Result<()> {
        let mut mag = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let c = if mag > EPS_S {
            [d[0] / mag, d[1] / mag, d[2] / mag]
        } else {
            mag = 0.0;
            [0.0, 0.0, 1.0]
        };
        self.w_dir(c)?;
        self.w_float(mag)
    }

    /// `w_stringZ`: the bytes up to the first zero byte (or all of them), then a zero byte.
    pub fn w_string_z(&mut self, s: &[u8]) -> Result<()> {
        let s = &s[..terminated_len(s).unwrap_or(s.len())];
        let count = self.count;
        if s.len() >= NET_PACKET_SIZE_LIMIT || count > LIMIT - (s.len() as u32 + 1) {
            return Err(PacketError::WriteOverflow);
        }
        let at = count as usize;
        self.data[at..at + s.len()].copy_from_slice(s);
        self.data[at + s.len()] = 0;
        self.count = count + s.len() as u32 + 1;
        Ok(())
    }

    /// The first three members of each matrix row.
    pub fn w_matrix(&mut self, m: &Matrix) -> Result<()> {
        for row in m {
            self.w_vec3([row[0], row[1], row[2]])?;
        }
        Ok(())
    }

    pub fn w_client_id(&mut self, id: u32) -> Result<()> {
        self.w_u32(id)
    }

    /// Starts a chunk with a one-byte size; returns the position to close it with.
    pub fn w_chunk_open8(&mut self) -> Result<u32> {
        let position = self.w_tell();
        self.w_u8(0)?;
        Ok(position)
    }

    pub fn w_chunk_close8(&mut self, position: u32) -> Result<()> {
        let size = self.w_tell().wrapping_sub(position).wrapping_sub(1);
        self.w_seek(position, &[size as u8])
    }

    /// Starts a chunk with a two-byte size; returns the position to close it with.
    pub fn w_chunk_open16(&mut self) -> Result<u32> {
        let position = self.w_tell();
        self.w_u16(0)?;
        Ok(position)
    }

    pub fn w_chunk_close16(&mut self, position: u32) -> Result<()> {
        let size = self.w_tell().wrapping_sub(position).wrapping_sub(2);
        self.w_seek(position, &(size as u16).to_le_bytes())
    }

    // ---- reading ----

    pub fn read_start(&mut self) {
        self.r_pos = 0;
    }

    /// Rewinds, reads the message type and returns it with the time of receiving.
    pub fn r_begin(&mut self) -> (u16, u32) {
        self.r_pos = 0;
        let kind = u16::from_le_bytes([self.data[0], self.data[1]]);
        self.r_pos = 2;
        (kind, self.time_receive)
    }

    pub fn r_seek(&mut self, pos: u32) {
        self.r_pos = pos;
    }

    pub fn r_tell(&self) -> u32 {
        self.r_pos
    }

    /// The bytes a read of `len` would return, without moving.
    fn peek(&self, len: usize) -> Result<&[u8]> {
        let pos = self.r_pos;
        if len > NET_PACKET_SIZE_LIMIT || pos > LIMIT - len as u32 {
            return Err(PacketError::OutOfBuffer);
        }
        Ok(&self.data[pos as usize..pos as usize + len])
    }

    /// `r`: reads `p.len()` bytes.
    pub fn r(&mut self, p: &mut [u8]) -> Result<()> {
        p.copy_from_slice(self.peek(p.len())?);
        self.r_pos += p.len() as u32;
        Ok(())
    }

    fn r_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0u8; N];
        self.r(&mut b)?;
        Ok(b)
    }

    pub fn r_eof(&self) -> bool {
        let (r_pos, count) = (self.r_pos, self.count);
        r_pos >= count
    }

    pub fn r_elapsed(&self) -> u32 {
        let (r_pos, count) = (self.r_pos, self.count);
        count.wrapping_sub(r_pos)
    }

    pub fn r_advance(&mut self, size: u32) {
        self.r_pos = self.r_pos.wrapping_add(size);
    }

    pub fn r_vec3(&mut self) -> Result<[f32; 3]> {
        let b: [u8; 12] = self.r_array()?;
        Ok(core::array::from_fn(|i| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])))
    }
    pub fn r_vec4(&mut self) -> Result<[f32; 4]> {
        let b: [u8; 16] = self.r_array()?;
        Ok(core::array::from_fn(|i| f32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])))
    }
    pub fn r_float(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.r_array()?))
    }
    pub fn r_u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.r_array()?))
    }
    pub fn r_s64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.r_array()?))
    }
    pub fn r_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.r_array()?))
    }
    pub fn r_s32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.r_array()?))
    }
    pub fn r_u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.r_array()?))
    }
    pub fn r_s16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.r_array()?))
    }
    pub fn r_u8(&mut self) -> Result<u8> {
        Ok(self.r_array::<1>()?[0])
    }
    pub fn r_s8(&mut self) -> Result<i8> {
        Ok(self.r_array::<1>()?[0] as i8)
    }

    pub fn r_float_q16(&mut self, min: f32, max: f32) -> Result<f32> {
        Ok(unpack16(self.r_u16()?, min, max))
    }

    pub fn r_float_q8(&mut self, min: f32, max: f32) -> Result<f32> {
        Ok(unpack8(self.r_u8()?, min, max))
    }

    pub fn r_angle16(&mut self) -> Result<f32> {
        self.r_float_q16(0.0, PI_MUL_2)
    }
    pub fn r_angle8(&mut self) -> Result<f32> {
        self.r_float_q8(0.0, PI_MUL_2)
    }

    pub fn r_dir(&mut self) -> Result<[f32; 3]> {
        Ok(pv_decompress(self.r_u16()?))
    }

    pub fn r_sdir(&mut self) -> Result<[f32; 3]> {
        self.peek(6)?;
        let t = self.r_u16()?;
        let s = self.r_float()?;
        let a = pv_decompress(t);
        Ok([a[0] * s, a[1] * s, a[2] * s])
    }

    /// Length of the zero-terminated string at the read position, without the zero byte.
    fn string_len(&self) -> Result<usize> {
        let pos = self.r_pos as usize;
        if pos >= NET_PACKET_SIZE_LIMIT {
            return Err(PacketError::OutOfBuffer);
        }
        terminated_len(&self.data[pos..]).ok_or(PacketError::OutOfBuffer)
    }

    /// `r_stringZ`: the string at the read position, without its zero byte.
    pub fn r_string_z(&mut self) -> Result<Vec<u8>> {
        let len = self.string_len()?;
        let pos = self.r_pos as usize;
        let s = self.data[pos..pos + len].to_vec();
        self.r_pos += len as u32 + 1;
        Ok(s)
    }

    pub fn skip_string_z(&mut self) -> Result<()> {
        let len = self.string_len()?;
        self.r_pos += len as u32 + 1;
        Ok(())
    }

    /// `r_stringZ_s`: as `r_string_z`, for a caller whose buffer holds `size` bytes
    /// including the zero byte.
    pub fn r_string_z_s(&mut self, size: u32) -> Result<Vec<u8>> {
        let len = self.string_len()?;
        if len as u64 + 1 > size as u64 {
            return Err(PacketError::StringTooLong);
        }
        self.r_string_z()
    }

    /// Reads the first three members of each row; the fourth are set to 0, 0, 0, 1.
    pub fn r_matrix(&mut self) -> Result<Matrix> {
        self.peek(48)?;
        let mut m = [[0f32; 4]; 4];
        for (i, row) in m.iter_mut().enumerate() {
            let v = self.r_vec3()?;
            *row = [v[0], v[1], v[2], if i == 3 { 1.0 } else { 0.0 }];
        }
        Ok(m)
    }

    pub fn r_client_id(&mut self) -> Result<u32> {
        self.r_u32()
    }
}

// ---- C interface ----------------------------------------------------------------------
//
// Every function takes a pointer to the engine's own NET_Packet. Results: 0 = done,
// -1 = write does not fit (the C++ stops with "NET_Packet overflow"), -2 = the call
// would leave the packet buffer (undefined in the C++), -3 = r_stringZ_s "buffer
// overrun". On -2 and -3 nothing has changed.

fn code(r: Result<()>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(PacketError::WriteOverflow) => -1,
        Err(PacketError::OutOfBuffer) => -2,
        Err(PacketError::StringTooLong) => -3,
    }
}

unsafe fn slice<'a>(p: *const u8, len: u32) -> &'a [u8] {
    if p.is_null() || len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, len as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_few_bits() {
        assert_eq!((pack16(1.0, 0.0, 1.0), pack8(0.5, 0.0, 1.0)), (65535, 128));
        assert_eq!(unpack16(65535, -2.0, 2.0), 2.0);
        assert!(unpack8(255, 0.0, 1.0) < 1.0);
    }

    #[test]
    fn layout_matches_the_cpp_class() {
        assert_eq!(core::mem::size_of::<NetPacket>(), 16384 + 12);
        assert_eq!(core::mem::align_of::<NetPacket>(), 1);
        assert_eq!(core::mem::offset_of!(NetPacket, count), 16384);
        assert_eq!(core::mem::offset_of!(NetPacket, r_pos), 16388);
        assert_eq!(core::mem::offset_of!(NetPacket, time_receive), 16392);
    }

    #[test]
    fn floor_and_ceil() {
        for (x, f, c) in [(0.0f32, 0, 0), (0.5, 0, 1), (-0.5, -1, 0), (1.0, 1, 1), (-1.0, -1, -1), (2.75, 2, 3), (-2.75, -3, -2), (65535.5, 65535, 65536)] {
            assert_eq!(i_floor(x), f, "floor {x}");
            assert_eq!(i_ceil(x), c, "ceil {x}");
        }
    }

    #[test]
    fn scalars_round_trip() {
        let mut p = NetPacket::new();
        p.w_begin(7).unwrap();
        p.w_u8(0xAB).unwrap();
        p.w_s16(-2).unwrap();
        p.w_u32(0xDEADBEEF).unwrap();
        p.w_u64(0x0123456789ABCDEF).unwrap();
        p.w_float(1.5).unwrap();
        p.w_string_z(b"stalker").unwrap();
        p.w_vec3([1.0, 2.0, 3.0]).unwrap();
        assert_eq!(&p.bytes()[..3], &[7, 0, 0xAB]);
        assert_eq!(p.r_begin(), (7, 0));
        assert_eq!(p.r_u8().unwrap(), 0xAB);
        assert_eq!(p.r_s16().unwrap(), -2);
        assert_eq!(p.r_u32().unwrap(), 0xDEADBEEF);
        assert_eq!(p.r_u64().unwrap(), 0x0123456789ABCDEF);
        assert_eq!(p.r_float().unwrap(), 1.5);
        assert_eq!(p.r_string_z().unwrap(), b"stalker");
        assert_eq!(p.r_vec3().unwrap(), [1.0, 2.0, 3.0]);
        assert!(p.r_eof());
    }

    #[test]
    fn chunks_and_limits() {
        let mut p = NetPacket::new();
        let pos = p.w_chunk_open16().unwrap();
        p.w_u32(1).unwrap();
        p.w_chunk_close16(pos).unwrap();
        assert_eq!(p.bytes(), &[4, 0, 1, 0, 0, 0]);
        p.write_start();
        p.w(&[1u8; NET_PACKET_SIZE_LIMIT]).unwrap();
        assert_eq!(p.w_u8(1), Err(PacketError::WriteOverflow));
        p.r_seek(LIMIT - 1);
        assert_eq!(p.r_u16(), Err(PacketError::OutOfBuffer));
        assert_eq!(p.r_string_z(), Err(PacketError::OutOfBuffer));
        assert_eq!(p.r_u8().unwrap(), 1);
    }

    #[test]
    fn directions() {
        let d = pv_decompress(pv_compress([0.0, 0.0, 1.0]));
        assert_eq!(d, [0.0, 0.0, 1.0]);
        let d = pv_decompress(pv_compress([-1.0, 0.0, 0.0]));
        assert_eq!(d, [-1.0, 0.0, 0.0]);
    }
}
