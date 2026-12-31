//! The C interface the engine calls. Keep in step with `src/xrCore/xr_rs.h`.
//!
//! Rules for everything here: plain C types only, no panics across the
//! boundary, and a null pointer is allowed when the length is 0.

use crate::crc;

/// # Safety
/// `p` must point to `len` readable bytes, or `len` must be 0.
#[inline]
unsafe fn bytes<'a>(p: *const u8, len: u32) -> &'a [u8] {
    if p.is_null() || len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, len as usize)
    }
}

/// Bumped whenever a function here changes meaning; the C++ side checks it.
pub const XR_RS_ABI_VERSION: u32 = 5;

#[no_mangle]
pub extern "C" fn xr_rs_abi_version() -> u32 {
    XR_RS_ABI_VERSION
}

/// One line, at most 1000 bytes, no zero inside, zero at the end.
fn panic_line(text: &str) -> Vec<u8> {
    let mut line: Vec<u8> = text.bytes().map(|b| if b == b'\n' || b == b'\r' || b == 0 { b' ' } else { b }).take(1000).collect();
    line.push(0);
    line
}

#[cfg(test)]
mod panic_line_tests {
    #[test]
    fn one_line_with_a_zero_at_the_end() {
        let line = super::panic_line("panicked at src/a.rs:1:2:\nindex out of bounds\0x");
        assert_eq!(line, b"panicked at src/a.rs:1:2: index out of bounds x\0");
        assert_eq!(super::panic_line(&"a".repeat(5000)).len(), 1001);
    }
}

/// # Safety
/// `p` must point to `len` readable bytes, or `len` must be 0.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_crc32_ieee(p: *const u8, len: u32, starting_crc: u32) -> u32 {
    crc::crc32_ieee(bytes(p, len), starting_crc)
}

use core::ffi::c_char;

/// The bytes of a C string, without its closing zero.
unsafe fn c_text<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() {
        return &[];
    }
    std::ffi::CStr::from_ptr(text).to_bytes()
}

/// `atoi`. See `num.rs`.
///
/// # Safety
/// `text` is null or a zero-terminated string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_atoi(text: *const c_char) -> i32 {
    crate::num::atoi(c_text(text))
}

/// `atof`.
///
/// # Safety
/// `text` is null or a zero-terminated string.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_atof(text: *const c_char) -> f64 {
    crate::num::atof(c_text(text))
}

/// `sscanf(text, "%f,%f,...", ...)` into `count` floats. Returns how many were read.
///
/// # Safety
/// `text` is null or a zero-terminated string, `out` is null or has room for `count` values.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scan_floats(text: *const c_char, out: *mut f32, count: u32) -> u32 {
    if out.is_null() {
        return 0;
    }
    crate::num::scan_floats(c_text(text), std::slice::from_raw_parts_mut(out, count as usize)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_with_zero_length_is_empty_input() {
        unsafe {
            assert_eq!(xr_rs_crc32_ieee(core::ptr::null(), 0, 0), 0);
        }
    }

    #[test]
    fn ffi_matches_the_safe_functions() {
        let d = b"S.T.A.L.K.E.R. Anomaly";
        unsafe {
            assert_eq!(xr_rs_crc32_ieee(d.as_ptr(), d.len() as u32, 7), crc::crc32_ieee(d, 7));
        }
    }
}
