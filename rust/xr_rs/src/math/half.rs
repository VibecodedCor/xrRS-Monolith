//! Numbers of 16 bits, as graphics cards keep them: a sign, 5 bits for the size and 10 for the digits.

/// Exact
pub fn from_half(v: u16) -> f32 {
    let (sign, exponent, digits) = ((v as u32 & 0x8000) << 16, v as u32 >> 10 & 31, v as u32 & 1023);
    match (exponent, digits) {
        // Smaller than all with the full number of digits
        (0, _) => f32::from_bits((digits as f32 / 16_777_216.0).to_bits() | sign),
        (31, 0) => f32::from_bits(sign | 0x7F80_0000),
        // Not a number
        (31, _) => f32::from_bits(sign | 0x7FC0_0000 | digits << 13),
        _ => f32::from_bits(sign | (exponent + 112) << 23 | digits << 13),
    }
}
/// The nearest one, and of two that are equally near the one that ends with 0
pub fn to_half(v: f32) -> u16 {
    let (sign, bits) = ((v.to_bits() >> 16 & 0x8000) as u16, v.to_bits() & 0x7FFF_FFFF);
    // `all` without its last `drop` bits
    let round = |all: u32, drop: u32| {
        let (kept, rest, middle) = (all >> drop, all & ((1 << drop) - 1), 1 << (drop - 1));
        kept + (rest > middle || rest == middle && kept & 1 != 0) as u32
    };
    sign | match bits {
        0x7F80_0001.. => 0x7E00 | (bits >> 13 & 1023) as u16,
        // 65520 and more
        0x477F_F000.. => 0x7C00,
        0x3880_0000.. => round(bits - (112 << 23), 13) as u16,
        // Less than half of the smallest
        0..=0x3300_0000 => 0,
        _ => round(bits & 0x7F_FFFF | 0x80_0000, 126 - (bits >> 23)) as u16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::arch::x86_64::*;

    #[target_feature(enable = "f16c")]
    unsafe fn card(v: f32) -> u16 {
        _mm_extract_epi16::<0>(_mm_cvtps_ph::<0>(_mm_set_ss(v))) as u16
    }
    #[target_feature(enable = "f16c")]
    unsafe fn back(v: u16) -> f32 {
        _mm_cvtss_f32(_mm_cvtph_ps(_mm_cvtsi32_si128(v as i32)))
    }
    /// The processor does the same.
    #[test]
    fn as_the_processor() {
        if !is_x86_feature_detected!("f16c") {
            return;
        }
        for v in 0..=u16::MAX {
            let there = from_half(v);
            assert_eq!(there.to_bits(), unsafe { back(v) }.to_bits(), "{v:x}");
            // It, its neighbours, and what is in the middle of two
            for near in [0, 1, 2, 0x0FFF, 0x1000, 0x1001, 0x1FFF] {
                let f = f32::from_bits(there.to_bits().wrapping_add(near));
                assert_eq!(to_half(f), unsafe { card(f) }, "{f:e}");
            }
        }
        for i in 0..2_000_000u32 {
            let f = f32::from_bits(i.wrapping_mul(2_654_435_761));
            assert_eq!(to_half(f), unsafe { card(f) }, "{f:e}");
        }
    }
}
