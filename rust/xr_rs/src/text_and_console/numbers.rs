//! Numbers as `sscanf("%i")` reads them and `printf` writes them. Everything else is in
//! [`crate::num`].

/// `%f` with this many digits after the point.
pub fn fixed(v: f32, digits: usize) -> String {
    special(v).unwrap_or_else(|| format!("{:.digits$}", v as f64))
}

/// `%e`.
pub fn scientific(v: f32) -> String {
    special(v).unwrap_or_else(|| {
        let s = format!("{:.6e}", v as f64);
        let (digits, exponent) = s.split_once('e').unwrap_or((&s, "0"));
        match exponent.strip_prefix('-') {
            Some(e) => format!("{digits}e-{e:0>2}"),
            None => format!("{digits}e+{exponent:0>2}"),
        }
    })
}

/// What Microsoft's C runtime writes for the special values.
fn special(v: f32) -> Option<String> {
    let name = if v.is_nan() {
        // the NaN that x64 arithmetic makes has its own name
        match (v.to_bits() == 0xffc0_0000, v.is_sign_negative()) {
            (true, _) => "-nan(ind)",
            (_, true) => "-nan",
            _ => "nan",
        }
    } else if v.is_infinite() {
        if v > 0.0 { "inf" } else { "-inf" }
    } else {
        return None;
    };
    Some(name.into())
}

/// The text of a `%i` field, read through a stream as `sscanf` does: a byte 0xFF is taken for the
/// end, and stepping back over an end does not move, so a 0xFF that was read stays read.
struct Field<'a> {
    text: &'a [u8],
    pos: usize,
    ended: bool,
}

impl Field<'_> {
    fn get(&mut self) -> u8 {
        let c = self.text.get(self.pos).copied();
        self.pos += c.is_some() as usize;
        self.ended = matches!(c, None | Some(0xFF));
        if self.ended { 0 } else { c.unwrap_or(0) }
    }
    fn unget(&mut self) {
        self.pos -= !self.ended as usize;
    }
}

/// `sscanf(text, "%i,%i,...", ...)` with one `%i` per element of `out`: decimal, `0x` or, with a
/// zero in front, octal. Returns how many were read; the others keep their value.
pub fn scan_any_ints(text: &[u8], out: &mut [i32]) -> usize {
    let mut src = Field { text, pos: 0, ended: false };
    for (i, value) in out.iter_mut().enumerate() {
        if i > 0 {
            if src.text.get(src.pos) != Some(&b',') {
                return i;
            }
            src.pos += 1;
        }
        while src.text.get(src.pos).is_some_and(|c| *c == b' ' || (9..=13).contains(c)) {
            src.pos += 1;
        }
        match any_int(&mut src) {
            Some(v) => *value = v as i32,
            None => return i,
        }
    }
    out.len()
}

fn any_int(src: &mut Field) -> Option<i64> {
    let mut c = src.get();
    let negative = c == b'-';
    if c == b'-' || c == b'+' {
        c = src.get();
    }
    let mut base = 10;
    if c == b'0' {
        if matches!(src.get(), b'x' | b'X') {
            base = 16;
            c = src.get();
        } else {
            base = 8;
            src.unget();
        }
    }
    let mut number = Some(0u64); // None: too large
    let mut any = false;
    while let Some(d) = (c as char).to_digit(base) {
        any = true;
        number = number.and_then(|n| n.checked_mul(base as u64)?.checked_add(d as u64));
        c = src.get();
    }
    src.unget();
    any.then(|| match (number, negative) {
        (Some(n), false) if n <= i64::MAX as u64 => n as i64,
        (Some(n), true) if n <= 1 << 63 => (n as i64).wrapping_neg(),
        (_, false) => i64::MAX,
        (_, true) => i64::MIN,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(text: &[u8]) -> (usize, [i32; 3]) {
        let mut v = [7; 3];
        (scan_any_ints(text, &mut v), v)
    }

    #[test]
    fn reads_whole_numbers() {
        assert_eq!(ints(b" 12, -0x1F,010"), (3, [12, -31, 8]));
        assert_eq!(ints(b"0,08,3"), (2, [0, 0, 7]));
        assert_eq!(ints(b"1 ,2"), (1, [1, 7, 7]));
        assert_eq!(ints(b"0x,1"), (0, [7; 3]));
        assert_eq!(ints(b"-"), (0, [7; 3]));
        assert_eq!(ints(b""), (0, [7; 3]));
        // read with 64 bits, of which 32 are kept
        assert_eq!(ints(b"4294967297,99999999999999999999,-99999999999999999999"), (3, [1, -1, 0]));
        assert_eq!(ints(b"5\xff,6"), (2, [5, 6, 7]));
    }

    #[test]
    fn writes_numbers() {
        assert_eq!(fixed(0.015625, 5), "0.01562"); // halfway: to the even digit
        assert_eq!(fixed(-0.0, 3), "-0.000");
        assert_eq!(fixed(f32::INFINITY, 3), "inf");
        assert_eq!(fixed(f32::from_bits(0xffc0_0000), 3), "-nan(ind)");
        assert_eq!(scientific(0.0), "0.000000e+00");
        assert_eq!(scientific(-1234.5), "-1.234500e+03");
        assert_eq!(scientific(1.5e-7), "1.500000e-07");
        assert_eq!(scientific(f32::MAX), "3.402823e+38");
    }
}
