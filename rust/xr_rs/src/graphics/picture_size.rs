//! Pictures in another size, for the map of a level. Port of the part of `xrImage_Resampler.cpp` that is in use, which
//! follows "Filtered Image Rescaling" by Dale Schumacher.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::color::{get_a, get_b, get_g, get_r};
use crate::math::crt::sinf;
use crate::math::scalar::i_floor;

/// How much a pixel counts that is so far away
fn filter(t: f32) -> f32 {
    fn sinc(x: f32) -> f32 {
        let x = x * 3.1415926;
        if x != 0.0 { sinf(x) / x } else { 1.0 }
    }
    let t = t.abs();
    if t < REACH { sinc(t) * sinc(t / REACH) } else { 0.0 }
}
/// Those further away do not count
const REACH: f32 = 3.0;

/// For each of `to` new pixels, which old ones of `from` it is made of, and how much of each
fn parts(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = to as f32 / from as f32;
    // smaller pictures take in more of the old pixels
    let wide = if scale < 1.0 { Some(1.0 / scale) } else { None };
    let reach = if scale < 1.0 { REACH / scale } else { REACH };
    let last = from as i32 - 1;
    let of = |i: usize| {
        let center = i as f32 / scale;
        let (first, end) = ((center - reach).ceil() as i32, (center + reach).floor() as i32);
        let part = |j: i32| {
            let away = center - j as f32;
            let weight = wide.map_or_else(|| filter(away), |wide| filter(away / wide) / wide);
            // past the edge the picture is seen in a mirror
            let n = if j < 0 { -j } else if j > last { last + 1 - j + last } else { j };
            (n.clamp(0, last) as usize, weight)
        };
        (first..=end).map(part).collect()
    };
    (0..to).map(of).collect()
}

fn mix(parts: &[(usize, f32)], pixel: impl Fn(usize) -> u32) -> u32 {
    let mut sum = [0.0f32; 4];
    for &(at, weight) in parts {
        let p = pixel(at);
        for (sum, c) in sum.iter_mut().zip([get_a(p), get_r(p), get_g(p), get_b(p)]) {
            *sum += weight * c as f32;
        }
    }
    sum[0] += 0.5;
    sum.iter().fold(0, |all, &c| all << 8 | i_floor(c + 0.5).clamp(0, 255) as u32)
}

/// `imf_Process` with `imf_lanczos3`: first in width, then in height
pub fn resize(to: &mut [u32], (tw, th): (usize, usize), from: &[u32], (fw, fh): (usize, usize)) {
    let wide = parts(fw, tw);
    let between: Vec<u32> = from.chunks_exact(fw).flat_map(|row| wide.iter().map(|p| mix(p, |i| row[i]))).collect();
    let high = parts(fh, th);
    for (row, parts) in to.chunks_exact_mut(tw).zip(&high) {
        for (x, pixel) in row.iter_mut().enumerate() {
            *pixel = mix(parts, |y| between[y * tw + x]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_color() {
        let mut to = [0; 30];
        resize(&mut to, (5, 6), &[0x80_40_C0_20; 12], (3, 4));
        // The parts do not add up to 1 exactly
        assert!(to.iter().all(|p| p.to_le_bytes().iter().zip([0x20, 0xC0, 0x40, 0x80]).all(|(a, b)| a.abs_diff(b) < 8)));
    }
}
