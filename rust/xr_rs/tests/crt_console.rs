//! Compares `text_and_console::numbers` with the C runtime of the machine the test runs on, as
//! `crt_numbers.rs` does for `num.rs`. On Windows every difference fails the test. Other systems
//! have slightly different rules, so there the differences are only printed.
//!
//!     cargo test --release --test crt_console -- --ignored --nocapture

use std::ffi::CString;
use xr_rs::text_and_console::numbers::{fixed, scan_any_ints, scientific};

#[cfg(windows)]
mod crt {
    use std::ffi::*;
    extern "C" {
        fn __stdio_common_vsscanf(options: u64, s: *const c_char, count: usize, format: *const c_char, locale: *mut c_void, args: *mut c_char) -> c_int;
        fn __stdio_common_vsprintf(options: u64, to: *mut c_char, count: usize, format: *const c_char, locale: *mut c_void, args: *mut c_char) -> c_int;
    }
    pub unsafe fn scan(s: *const c_char, out: &mut [c_int; 3]) -> c_int {
        let mut args = [&raw mut out[0], &raw mut out[1], &raw mut out[2]];
        __stdio_common_vsscanf(0, s, usize::MAX, c"%i,%i,%i".as_ptr(), std::ptr::null_mut(), args.as_mut_ptr().cast())
    }
    /// 2: the return value is the length that was needed, as in `snprintf`. 32: halves are rounded to
    /// even. The start-up code that MSVC links sets that for every program, so the engine has it too.
    pub unsafe fn print(to: &mut [u8; 400], format: *const c_char, v: f64) -> c_int {
        let mut args = [v];
        __stdio_common_vsprintf(2 | 32, to.as_mut_ptr().cast(), to.len(), format, std::ptr::null_mut(), args.as_mut_ptr().cast())
    }
}

#[cfg(not(windows))]
mod crt {
    use std::ffi::*;
    extern "C" {
        fn sscanf(s: *const c_char, format: *const c_char, ...) -> c_int;
        fn snprintf(to: *mut c_char, count: usize, format: *const c_char, ...) -> c_int;
    }
    pub unsafe fn scan(s: *const c_char, out: &mut [c_int; 3]) -> c_int {
        sscanf(s, c"%i,%i,%i".as_ptr(), &raw mut out[0], &raw mut out[1], &raw mut out[2])
    }
    pub unsafe fn print(to: &mut [u8; 400], format: *const c_char, v: f64) -> c_int {
        snprintf(to.as_mut_ptr().cast(), to.len(), format, v)
    }
}

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

#[test]
#[ignore = "needs the C runtime of Windows to mean something"]
fn same_as_the_c_runtime() {
    let mut r = Random(0x1234_5678_9abc_def1);
    let mut different = 0;
    let mut note = |what: String| {
        different += 1;
        if different <= 30 {
            println!("{what}");
        }
    };
    let letters = b"0000011178899xXafg,,,,--+ \t.\xff";
    for _ in 0..1_000_000 {
        let text: Vec<u8> = (0..r.next() % 30).map(|_| letters[r.next() as usize % letters.len()]).collect();
        let (mut a, mut b) = ([7; 3], [7; 3]);
        let n = unsafe { crt::scan(CString::new(&text[..]).unwrap().as_ptr(), &mut a) }.max(0) as usize;
        let m = scan_any_ints(&text, &mut b);
        if (n, a) != (m, b) {
            note(format!("[{}]: C {n} {a:?}, Rust {m} {b:?}", text.escape_ascii()));
        }
    }
    for i in 0..1_000_000u64 {
        // any float, simple fractions, which are often halfway between two texts, and special values
        let v = match i % 3 {
            0 => f32::from_bits(r.next() as u32),
            1 => (r.next() % 20_000) as f32 / (1u32 << (r.next() % 12)) as f32,
            _ => [0.0, -0.0, f32::INFINITY, -f32::INFINITY, f32::NAN, f32::from_bits(0xffc0_0000), f32::MAX, 1e-45][r.next() as usize % 8],
        };
        for (format, ours) in [(c"%3.5f", fixed(v, 5)), (c"%3.3f", fixed(v, 3)), (c"%f", fixed(v, 6)), (c"%e", scientific(v))] {
            let mut to = [0; 400];
            let n = unsafe { crt::print(&mut to, format.as_ptr(), v as f64) } as usize;
            if to[..n] != *ours.as_bytes() {
                note(format!("{:08x} {format:?}: C {}, Rust {ours}", v.to_bits(), String::from_utf8_lossy(&to[..n])));
            }
        }
    }
    println!("{different} differences");
    assert!(different == 0 || !cfg!(windows));
}
