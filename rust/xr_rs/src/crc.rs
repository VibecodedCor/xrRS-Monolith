//! Checksums, ported from `src/xrCore/crc32.cpp`.
//!
//! The engine has two different checksums behind one `crc32()` name, chosen
//! by CPU feature at run time, and both are kept exactly as they are:
//!
//! * without SSE4.2: standard CRC-32 (IEEE 802.3, as in zip and PNG);
//! * with SSE4.2: CRC-32C (Castagnoli) using the CPU instruction, started at
//!   `!0` and returned **without** the usual final inversion.
//!
//! Values end up in files the game keeps (for example shader caches), so the
//! quirks are part of the format and must not be "fixed" here.

const fn make_table(reflected_poly: u32) -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ reflected_poly } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

/// CRC-32 (IEEE), polynomial 0x04C11DB7, bit-reflected.
static IEEE_TABLE: [u32; 256] = make_table(0xEDB8_8320);
/// CRC-32C (Castagnoli), polynomial 0x1EDC6F41, bit-reflected.
static CASTAGNOLI_TABLE: [u32; 256] = make_table(0x82F6_3B78);

#[inline]
fn update(table: &[u32; 256], mut state: u32, data: &[u8]) -> u32 {
    for &b in data {
        state = (state >> 8) ^ table[((state ^ b as u32) & 0xFF) as usize];
    }
    state
}

/// `crc32(P, len, starting_crc)` on a CPU without SSE4.2.
/// `starting_crc` is 0 for the two-argument form.
pub fn crc32_ieee(data: &[u8], starting_crc: u32) -> u32 {
    !update(&IEEE_TABLE, !starting_crc, data)
}

/// `path_crc32`: CRC-32 (IEEE) of a path, skipping `/` and `\`.
pub fn path_crc32(path: &[u8]) -> u32 {
    let mut state = !0u32;
    for &b in path {
        if b != b'/' && b != b'\\' {
            state = (state >> 8) ^ IEEE_TABLE[((state ^ b as u32) & 0xFF) as usize];
        }
    }
    !state
}

/// CRC-32C state update in portable code. No inversion on the way in or out.
pub fn crc32c_raw_soft(data: &[u8], state: u32) -> u32 {
    update(&CASTAGNOLI_TABLE, state, data)
}

/// CRC-32C state update with the SSE4.2 instruction, in the same 8/4/2/1
/// byte steps as the C++ `crc32_sse42`.
///
/// # Safety
/// The CPU must support SSE4.2.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
pub unsafe fn crc32c_raw_sse42(data: &[u8], state: u32) -> u32 {
    use core::arch::x86_64::{_mm_crc32_u16, _mm_crc32_u32, _mm_crc32_u64, _mm_crc32_u8};

    let mut crc = state;
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        let v = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        crc = _mm_crc32_u64(crc as u64, v) as u32;
    }
    let mut rest = chunks.remainder();
    if rest.len() >= 4 {
        crc = _mm_crc32_u32(crc, u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]));
        rest = &rest[4..];
    }
    if rest.len() >= 2 {
        crc = _mm_crc32_u16(crc, u16::from_le_bytes([rest[0], rest[1]]));
        rest = &rest[2..];
    }
    if let Some(&b) = rest.first() {
        crc = _mm_crc32_u8(crc, b);
    }
    crc
}

/// CRC-32C state update: the CPU instruction when there is one, portable
/// code otherwise. Both give the same result.
///
/// The engine's SSE4.2 `crc32(P, len)` is `crc32c_raw(data, !0)` and its
/// `crc32(P, len, starting_crc)` is `crc32c_raw(data, !starting_crc)`.
pub fn crc32c_raw(data: &[u8], state: u32) -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("sse4.2") {
            // SAFETY: SSE4.2 was just detected.
            return unsafe { crc32c_raw_sse42(data, state) };
        }
    }
    crc32c_raw_soft(data, state)
}

/// `crc32(P, len, starting_crc)`. Files name their data by these numbers, so which of the two checksums a processor gets may not change.
pub fn checksum(data: &[u8], start: u32) -> u32 {
    if std::is_x86_feature_detected!("sse4.2") {
        crc32c_raw(data, !start)
    } else {
        crc32_ieee(data, start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHECK: &[u8] = b"123456789";

    /// Small deterministic generator, so tests need no extra crates.
    fn bytes(seed: u64, len: usize) -> Vec<u8> {
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn ieee_matches_the_published_check_value() {
        assert_eq!(crc32_ieee(CHECK, 0), 0xCBF4_3926);
        assert_eq!(crc32_ieee(b"", 0), 0);
    }

    #[test]
    fn castagnoli_matches_the_published_check_value() {
        // Published CRC-32C check value is 0xE3069283, after final inversion.
        assert_eq!(!crc32c_raw_soft(CHECK, !0), 0xE306_9283);
        assert_eq!(!crc32c_raw(CHECK, !0), 0xE306_9283);
        // What the engine's SSE4.2 crc32("123456789") returns: not inverted.
        assert_eq!(crc32c_raw(CHECK, !0), 0x1CF9_6D7C);
    }

    #[test]
    fn tables_match_the_cpp_generator() {
        // Port of generate_crc32_lookup_table() from crc32.cpp.
        fn reflect(mut r: u32, ch: u32) -> u32 {
            let mut value = 0u32;
            for i in 1..=ch {
                if r & 1 != 0 {
                    value |= 1 << (ch - i);
                }
                r >>= 1;
            }
            value
        }
        for i in 0..256u32 {
            let mut t = reflect(i, 8) << 24;
            for _ in 0..8 {
                t = (t << 1) ^ if t & (1 << 31) != 0 { 0x04C1_1DB7 } else { 0 };
            }
            assert_eq!(IEEE_TABLE[i as usize], reflect(t, 32), "entry {i}");
        }
    }

    #[test]
    fn ieee_chaining_equals_one_pass() {
        for seed in 0..200u64 {
            let data = bytes(seed, (seed as usize * 7) % 300);
            for split in [0, 1, data.len() / 2, data.len()] {
                let split = split.min(data.len());
                let first = crc32_ieee(&data[..split], 0);
                assert_eq!(crc32_ieee(&data[split..], first), crc32_ieee(&data, 0));
            }
        }
    }

    #[test]
    fn hardware_and_portable_castagnoli_agree() {
        for seed in 0..500u64 {
            let len = (seed as usize * 13) % 257;
            let data = bytes(seed, len + 3);
            // Unaligned starts and every tail length.
            for off in 0..3 {
                let d = &data[off..off + len];
                let state = (seed as u32).wrapping_mul(0x85EB_CA6B);
                assert_eq!(crc32c_raw(d, state), crc32c_raw_soft(d, state));
                assert_eq!(crc32c_raw(d, !0), crc32c_raw_soft(d, !0));
            }
        }
    }

    #[test]
    fn path_crc_ignores_slashes_only() {
        assert_eq!(path_crc32(b"gamedata\\configs/system.ltx"), crc32_ieee(b"gamedataconfigssystem.ltx", 0));
        assert_eq!(path_crc32(b"///\\"), crc32_ieee(b"", 0));
        assert_ne!(path_crc32(b"a.b"), path_crc32(b"ab"));
    }
}
