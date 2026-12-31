//! Numbers and directions squeezed into 8 or 16 bits, as saved games, network packets and
//! animations have them. From `net_utils.h`, `FS.h` and `_compressed_normal.cpp`.

use super::scalar::i_floor;
use super::{angle, Vec3, EPS_S, PI_MUL_2};
use std::sync::LazyLock;

/// `w_float_q16`: a number from `min` to `max` in 16 bits. Others wrap around.
#[inline]
pub fn q16(a: f32, min: f32, max: f32) -> u16 {
    i_floor((a - min) / (max - min) * 65535.0 + 0.5) as u16
}
/// `r_float_q16`
#[inline]
pub fn from_q16(val: u16, min: f32, max: f32) -> f32 {
    (val as f32 * (max - min)) / 65535.0 + min
}
/// `w_float_q8`: a number from `min` to `max` in 8 bits. Others wrap around.
#[inline]
pub fn q8(a: f32, min: f32, max: f32) -> u8 {
    i_floor((a - min) / (max - min) * 255.0 + 0.5) as u8
}
/// `r_float_q8`. 255 does not quite give `max`, as in C++.
#[inline]
pub fn from_q8(val: u8, min: f32, max: f32) -> f32 {
    (val as f32 / 255.0001) * (max - min) + min
}
/// `w_angle16`
#[inline]
pub fn angle16(a: f32) -> u16 {
    q16(angle::normalize(a), 0.0, PI_MUL_2)
}
/// `r_angle16`
#[inline]
pub fn from_angle16(val: u16) -> f32 {
    from_q16(val, 0.0, PI_MUL_2)
}
/// `w_angle8`
#[inline]
pub fn angle8(a: f32) -> u8 {
    q8(angle::normalize(a), 0.0, PI_MUL_2)
}
/// `r_angle8`
#[inline]
pub fn from_angle8(val: u8) -> f32 {
    from_q8(val, 0.0, PI_MUL_2)
}

const X_SIGN: u16 = 0x8000;
const Y_SIGN: u16 = 0x4000;
const Z_SIGN: u16 = 0x2000;

/// `pvCompress`, `w_dir`: the direction of a vector in 16 bits, 3 for the signs and 13 for the
/// place on one eighth of a sphere. The vector does not have to be a unit vector.
pub fn dir(v: Vec3) -> u16 {
    let sign = |x: f32, bit: u16| if x < 0.0 { bit } else { 0 };
    let signs = sign(v.x, X_SIGN) | sign(v.y, Y_SIGN) | sign(v.z, Z_SIGN);
    let positive = |x: f32| if x < 0.0 { x.abs() } else { x };
    let (x, y, z) = (positive(v.x), positive(v.y), positive(v.z));
    let w = 126.0 / (x + y + z);
    let (mut xbits, mut ybits) = (i_floor(x * w), i_floor(y * w));
    if xbits >= 64 {
        xbits = 127i32.wrapping_sub(xbits);
        ybits = 127i32.wrapping_sub(ybits);
    }
    signs | xbits.wrapping_shl(7) as u16 | ybits as u16
}
/// Where on the eighth of a sphere, before it is made one long.
fn place(bits: usize) -> [f32; 3] {
    let mut x = (bits & 0x1f80) as i32 >> 7;
    let mut y = bits as i32 & 0x7f;
    if x + y >= 127 {
        x = 127 - x;
        y = 127 - y;
    }
    [x as f32, y as f32, (126 - x - y) as f32]
}
/// `pvUVAdjustment`: what makes each place one long. Working it out each time takes more than twice as long.
static SCALES: LazyLock<[f32; 0x2000]> = LazyLock::new(|| {
    core::array::from_fn(|bits| {
        let [x, y, z] = place(bits);
        1.0 / (y * y + z * z + x * x).sqrt()
    })
});
/// `pvDecompress`, `r_dir`: a unit vector.
#[inline]
pub fn from_dir(bits: u16) -> Vec3 {
    let [x, y, z] = place(bits as usize);
    let scale = SCALES[bits as usize & 0x1fff];
    // None is below nothing yet, so the sign is just set.
    let signed = |a: f32, bit: u16, to: u32| f32::from_bits((scale * a).to_bits() | ((bits & bit) as u32) << to);
    Vec3::new(signed(x, X_SIGN, 16), signed(y, Y_SIGN, 17), signed(z, Z_SIGN, 18))
}
/// `w_sdir`: a vector as direction and length.
pub fn sdir(v: Vec3) -> (u16, f32) {
    let length = v.magnitude();
    if length > EPS_S {
        (dir(v.div(length)), length)
    } else {
        (dir(Vec3::new(0.0, 0.0, 1.0)), 0.0)
    }
}
/// `r_sdir`
pub fn from_sdir(bits: u16, length: f32) -> Vec3 {
    from_dir(bits).mul(length)
}
