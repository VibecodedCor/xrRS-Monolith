//! Compares `xr_rs::num` with the C runtime of the machine the test runs on.
//!
//! On Windows that runtime is the one the engine uses, so every difference is a mistake in
//! `num.rs` and the test fails. On other systems the C runtime follows slightly different rules
//! (numbers that are too large, "inf" and "nan" in lists), so the differences are only printed.
//!
//!     cargo test --release --test crt_numbers -- --ignored --nocapture
//!
//! XR_CRT_CASES sets how many texts are tried (default 2,000,000), XR_CRT_SEED the random seed.

use std::ffi::{c_char, c_int, CString};

#[cfg(windows)]
mod crt {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        pub fn atoi(s: *const c_char) -> c_int;
        pub fn _atoi64(s: *const c_char) -> i64;
        pub fn _strtoui64(s: *const c_char, end: *mut *mut c_char, base: c_int) -> u64;
        pub fn atof(s: *const c_char) -> f64;
        fn __stdio_common_vsscanf(
            options: u64,
            buffer: *const c_char,
            count: usize,
            format: *const c_char,
            locale: *mut c_void,
            args: *mut c_char,
        ) -> c_int;
    }
    pub unsafe fn atoi64(s: *const c_char) -> i64 {
        _atoi64(s)
    }
    pub unsafe fn strtoui64(s: *const c_char) -> u64 {
        _strtoui64(s, std::ptr::null_mut(), 10)
    }
    /// `sscanf` with four pointer arguments. On 64-bit Windows a `va_list` is a pointer to the
    /// arguments, eight bytes each.
    pub unsafe fn sscanf4(s: *const c_char, format: *const c_char, out: [*mut c_void; 4]) -> c_int {
        let mut args = out;
        __stdio_common_vsscanf(0, s, usize::MAX, format, std::ptr::null_mut(), args.as_mut_ptr() as *mut c_char)
    }
}

#[cfg(not(windows))]
mod crt {
    use std::ffi::{c_char, c_int, c_void};
    extern "C" {
        pub fn atoi(s: *const c_char) -> c_int;
        fn atoll(s: *const c_char) -> i64;
        fn strtoull(s: *const c_char, end: *mut *mut c_char, base: c_int) -> u64;
        pub fn atof(s: *const c_char) -> f64;
        fn sscanf(s: *const c_char, format: *const c_char, ...) -> c_int;
    }
    pub unsafe fn atoi64(s: *const c_char) -> i64 {
        atoll(s)
    }
    pub unsafe fn strtoui64(s: *const c_char) -> u64 {
        strtoull(s, std::ptr::null_mut(), 10)
    }
    pub unsafe fn sscanf4(s: *const c_char, format: *const c_char, out: [*mut c_void; 4]) -> c_int {
        sscanf(s, format, out[0], out[1], out[2], out[3])
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[self.below(list.len() as u64) as usize]
    }
}

fn digits(r: &mut Rng, out: &mut Vec<u8>, max: u64, hex: bool) {
    let n = match r.below(20) {
        0 => r.below(max + 1),
        1..=3 => r.below(40),
        _ => r.below(9),
    };
    for _ in 0..n {
        let set: &[u8] = if hex { b"0123456789abcdefABCDEF" } else { b"0123456789" };
        out.push(if r.chance(15) { b'0' } else { set[r.below(set.len() as u64) as usize] });
    }
}

fn number(r: &mut Rng, out: &mut Vec<u8>) {
    if r.chance(25) {
        out.extend_from_slice(r.pick(&["", " ", "  ", "\t", "\n", "\r", "\x0b", "\x0c", "\u{a0}"]).as_bytes());
    }
    out.extend_from_slice(r.pick(&["", "", "", "-", "+", "--", "+-", "- "]).as_bytes());
    match r.below(100) {
        0..=2 => out.extend_from_slice(
            r.pick(&["inf", "INF", "Infinity", "infinit", "infi", "in", "nan", "NaN", "nan(", "nan()", "nan(ind)",
                "nan(snan)", "nan(IND)", "nan(sn)", "nan(sind)", "nan(snind)", "nan(isnan)", "nan(in)", "nan(sna)x", "nan(snanx)", "nan(indx)", "nan(snan))", "nan(abc_1)", "nan(a b)", "nan(snan", "na", "1.#INF", "1.#QNAN"])
                .as_bytes(),
        ),
        3..=7 => {
            out.extend_from_slice(r.pick(&["0x", "0X", "0x", "0"]).as_bytes());
            digits(r, out, 800, true);
            if r.chance(60) {
                out.push(b'.');
                digits(r, out, 800, true);
            }
            if r.chance(60) {
                out.extend_from_slice(r.pick(&["p", "P", "e", "p+", "p-", "p-"]).as_bytes());
                let e = match r.below(4) { 0 => r.below(6000), 1 => 1000 + r.below(100), _ => r.below(80) };
                if r.chance(92) { out.extend_from_slice(e.to_string().as_bytes()); }
            }
        }
        8..=12 => {
            // whole numbers near the limits
            let base: i128 = *[1i128 << 31, 1 << 32, 1 << 63, 1 << 64, 0, 255, 1 << 53, 1 << 24]
                .get(r.below(8) as usize).unwrap();
            let v = base + r.below(7) as i128 - 3;
            out.extend_from_slice(v.to_string().as_bytes());
        }
        13..=15 => {
            // halfway between two f32 or f64 values, exactly or nearly
            let mut t = match r.below(4) {
                0 => {
                    let a = f32::from_bits(r.next() as u32 & 0x7f7f_ffff);
                    format!("{:e}", (a as f64 + f32::from_bits(a.to_bits() + 1) as f64) / 2.0)
                }
                1 => {
                    // f32 ties with a short fraction, written out in full
                    let e = 8 + r.below(18) as u32;
                    let a = f32::from_bits(((127 + e) << 23) | (r.next() as u32 & 0x7f_ffff));
                    format!("{}", (a as f64 + f32::from_bits(a.to_bits() + 1) as f64) / 2.0)
                }
                2 => {
                    // f64 ties with a short fraction: whole part and fraction made separately
                    let e = 36 + r.below(18);
                    let m = (1u64 << 52) | (r.next() & ((1 << 52) - 1));
                    let twice = (m as u128) * 2 + 1; // value = twice x 2^(e - 53)
                    let down = 53 - e as u32;
                    let whole = twice >> down;
                    let frac = twice & ((1u128 << down) - 1);
                    let digits = frac * 10u128.pow(down) >> down;
                    format!("{whole}.{digits:0width$}", width = down as usize)
                }
                _ => format!("{:e}", f64::from_bits(r.next() & 0x7fef_ffff_ffff_ffff)),
            };
            if r.chance(40) {
                let at = t.find('e').unwrap_or(t.len());
                t.insert_str(at, r.pick(&["0000000001", "1", "9", "000", "5"]));
            }
            out.extend_from_slice(t.as_bytes());
        }
        _ => {
            digits(r, out, 900, false);
            if r.chance(60) {
                out.push(b'.');
                digits(r, out, 900, false);
            }
            if r.chance(35) {
                out.extend_from_slice(r.pick(&["e", "E", "e+", "e-", "e-", "d", "D", "p", "e "]).as_bytes());
                let e = match r.below(6) { 0 => r.below(7000), 1 => 290 + r.below(50), 2 => 30 + r.below(20), _ => r.below(30) };
                if r.chance(92) { out.extend_from_slice(e.to_string().as_bytes()); }
            }
        }
    }
    // the byte 0xFF anywhere: sscanf takes it for the end of the text
    if r.chance(4) && !out.is_empty() {
        for _ in 0..1 + r.below(2) {
            let at = r.below(out.len() as u64 + 1) as usize;
            out.insert(at, 0xFF);
        }
    }
    if r.chance(12) {
        out.extend_from_slice(r.pick(&["f", "x", " ", ".", "e", "-", "abc", "%", ";", "\"", "0x", "\u{e9}"]).as_bytes());
    }
}

fn case(r: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    if r.chance(2) {
        for _ in 0..r.below(12) {
            out.push(1 + r.below(255) as u8);
        }
        return out;
    }
    let fields = match r.below(10) { 0..=3 => 1, 4 => 2, 5..=6 => 3, 7..=8 => 4, _ => 5 };
    for i in 0..fields {
        if i > 0 {
            out.extend_from_slice(r.pick(&[",", ",", ",", ",", ", ", " ,", ";", ",,", " "]).as_bytes());
        }
        number(r, &mut out);
    }
    out.retain(|&c| c != 0);
    out
}

fn show(text: &[u8]) -> String {
    let mut s = String::from("\"");
    for &c in text.iter().take(120) {
        if (32..127).contains(&c) && c != b'"' && c != b'\\' { s.push(c as char) } else { s.push_str(&format!("\\x{c:02x}")) }
    }
    s.push('"');
    if text.len() > 120 { s.push_str(&format!("... ({} bytes)", text.len())) }
    s
}

#[test]
#[ignore]
fn compare_with_the_c_runtime() {
    let count: u64 = std::env::var("XR_CRT_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000_000);
    let seed: u64 = std::env::var("XR_CRT_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let names = ["atoi", "_atoi64", "_strtoui64", "atof", "sscanf %f", "sscanf %d"];
    let mut wrong = [0u64; 6];
    let mut note = |which: usize, text: &[u8], c: String, rust: String| {
        wrong[which] += 1;
        if wrong[which] <= 15 {
            println!("{:<10} {}\n           C runtime: {c}\n           Rust:      {rust}", names[which], show(text));
        }
    };
    let ff = CString::new("%f,%f,%f,%f").unwrap();
    let fd = CString::new("%d,%d,%d,%d").unwrap();
    for _ in 0..count {
        let text = case(&mut r);
        let c = CString::new(text.clone()).unwrap();
        let p: *const c_char = c.as_ptr();
        unsafe {
            let (a, b) = (crt::atoi(p) as i32, xr_rs::num::atoi(&text));
            // elsewhere `atoi` wraps around where Windows clamps
            if a != b && (cfg!(windows) || xr_rs::num::atoi64(&text) as i32 != a) { note(0, &text, a.to_string(), b.to_string()) }
            let (a, b) = (crt::atoi64(p), xr_rs::num::atoi64(&text));
            if a != b { note(1, &text, a.to_string(), b.to_string()) }
            let (a, b) = (crt::strtoui64(p), xr_rs::num::strtoui64(&text));
            if a != b { note(2, &text, a.to_string(), b.to_string()) }
            let (a, b) = (crt::atof(p).to_bits(), xr_rs::num::atof(&text).to_bits());
            // elsewhere a "nan" has other bits
            if a != b && (cfg!(windows) || !(f64::from_bits(a).is_nan() && f64::from_bits(b).is_nan())) { note(3, &text, format!("{a:016x} {}", f64::from_bits(a)), format!("{b:016x} {}", f64::from_bits(b))) }

            let mut cf = [f32::from_bits(0x1234_5678); 4];
            let q = cf.as_mut_ptr();
            let n: c_int = crt::sscanf4(p, ff.as_ptr(), [q as _, q.add(1) as _, q.add(2) as _, q.add(3) as _]);
            let mut rf = [f32::from_bits(0x1234_5678); 4];
            let m = xr_rs::num::scan_floats(&text, &mut rf);
            let (cb, rb) = (cf.map(f32::to_bits), rf.map(f32::to_bits));
            if cb != rb { note(4, &text, format!("{n} read, {cb:08x?}"), format!("{m} read, {rb:08x?}")) }

            let mut cd = [0x1234_5678i32; 4];
            let q = cd.as_mut_ptr();
            let n: c_int = crt::sscanf4(p, fd.as_ptr(), [q as _, q.add(1) as _, q.add(2) as _, q.add(3) as _]);
            let mut rd = [0x1234_5678i32; 4];
            let m = xr_rs::num::scan_ints(&text, &mut rd);
            if cd != rd { note(5, &text, format!("{n} read, {cd:?}"), format!("{m} read, {rd:?}")) }
        }
    }
    println!("{count} texts, seed {seed}. Different from the C runtime:");
    for i in 0..6 {
        println!("  {:<10} {}", names[i], wrong[i]);
    }
    if cfg!(windows) {
        assert_eq!(wrong, [0; 6], "num.rs differs from the Windows C runtime");
    }
}
