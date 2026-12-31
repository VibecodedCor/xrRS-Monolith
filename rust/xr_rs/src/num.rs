//! Numbers from text, read the way the engine's C++ reads them.
//!
//! The config readers in `src/xrCore/Xr_ini.cpp` turn text into numbers with the Windows C
//! runtime: `atoi`, `_atoi64`, `_strtoui64`, `atof` and `sscanf` with `"%d,%d,..."` or
//! `"%f,%f,..."`. Game data relies on the exact rules of those functions (text after the number
//! is ignored, a missing field keeps its default, too large a number is clamped, and so on), so
//! this module follows them rule for rule. Every function takes the text without its closing zero
//! byte.
//!
//! `tests/crt_numbers.rs` compares these functions with the real C runtime.

/// White space in the "C" locale.
fn is_space(c: u8) -> bool {
    c == b' ' || (9..=13).contains(&c)
}

/// Value of a digit or letter, or a large number for anything else.
fn digit(c: u8) -> u32 {
    match c {
        b'0'..=b'9' => (c - b'0') as u32,
        b'a'..=b'z' => (c - b'a') as u32 + 10,
        b'A'..=b'Z' => (c - b'A') as u32 + 10,
        _ => u32::MAX,
    }
}

/// The text with a read position. Reading past the end gives zero bytes, as a C string does.
///
/// `sscanf` reads through a stream with three habits of its own, all copied here: it can step
/// back over the last byte only, it takes the byte 0xFF for the end of the text, and stepping
/// back over an end does not move it, so a 0xFF it has read stays read.
struct Source<'a> {
    text: &'a [u8],
    pos: usize,
    stream: bool,
    /// How many bytes were asked for; the same as `pos` unless `stream`.
    count: usize,
    last: u8,
}

impl<'a> Source<'a> {
    fn new(text: &'a [u8], stream: bool) -> Self {
        Source { text, pos: 0, stream, count: 0, last: 0 }
    }
    fn get(&mut self) -> u8 {
        self.count += 1;
        let mut c = self.text.get(self.pos).copied().unwrap_or(0);
        if self.stream {
            if self.pos < self.text.len() {
                self.pos += 1;
            }
            if c == 0xFF {
                c = 0;
            }
            self.last = c;
        } else {
            self.pos += 1;
        }
        c
    }
    fn unget(&mut self) {
        self.count -= 1;
        if !self.stream || self.last != 0 {
            self.pos -= 1;
        }
    }
    fn save(&self) -> usize {
        self.count
    }
    fn restore(&mut self, state: usize) -> bool {
        if !self.stream {
            self.count = state;
            self.pos = state;
            return true;
        }
        match self.count - state {
            0 => true,
            1 => {
                self.unget();
                true
            }
            _ => false,
        }
    }
}

/// Base 10 whole number. `bits` is 32 or 64. Returns the value in the low `bits` bits, and
/// `None` when there was no digit.
fn parse_integer(src: &mut Source, bits: u32, signed: bool) -> Option<u64> {
    let max: u64 = if bits == 64 { u64::MAX } else { u32::MAX as u64 };
    let start = src.save();
    let mut c = src.get();
    while is_space(c) {
        c = src.get();
    }
    let negative = c == b'-';
    if c == b'-' || c == b'+' {
        c = src.get();
    }
    let max_pre_multiply = max / 10;
    let mut number: u64 = 0;
    let mut overflow = false;
    let mut read_digit = false;
    loop {
        let d = digit(c);
        if d >= 10 {
            break;
        }
        read_digit = true;
        let after_multiply = number.wrapping_mul(10) & max;
        let after_add = after_multiply.wrapping_add(d as u64) & max;
        overflow |= number > max_pre_multiply || after_add < after_multiply;
        number = after_add;
        c = src.get();
    }
    src.unget();
    if !read_digit {
        src.restore(start);
        return None;
    }
    let sign_bit = 1u64 << (bits - 1);
    if signed {
        overflow |= if negative { number > sign_bit } else { number > sign_bit - 1 };
    }
    Some(if overflow {
        if !signed {
            max
        } else if negative {
            sign_bit
        } else {
            sign_bit - 1
        }
    } else if negative {
        number.wrapping_neg() & max
    } else {
        number
    })
}

/// `atoi`: too large a number becomes the largest or smallest `i32`.
pub fn atoi(text: &[u8]) -> i32 {
    let mut src = Source::new(text, false);
    parse_integer(&mut src, 32, true).unwrap_or(0) as u32 as i32
}

/// `_atoi64`.
pub fn atoi64(text: &[u8]) -> i64 {
    let mut src = Source::new(text, false);
    parse_integer(&mut src, 64, true).unwrap_or(0) as i64
}

/// `_strtoui64(text, NULL, 10)`: a minus sign wraps around, too large a number becomes the
/// largest `u64`.
pub fn strtoui64(text: &[u8]) -> u64 {
    let mut src = Source::new(text, false);
    parse_integer(&mut src, 64, false).unwrap_or(0)
}

/// Most digits of a number that are looked at; later ones are dropped.
const MAX_DIGITS: usize = 768;
/// Exponents beyond this are treated as endless.
const MAX_EXPONENT: i32 = 5200;

enum Scanned {
    NoDigits,
    Zero,
    Infinity,
    QuietNan,
    SignalingNan,
    Indeterminate,
    Overflow,
    Underflow,
    /// 0.digits x 10^exponent
    Decimal(Vec<u8>, i32),
    /// 0.digits (base 16) x 2^exponent
    Hex(Vec<u8>, i32),
}

/// Reads `expected` (upper case letters), ignoring case, starting with `c`.
fn next_characters(expected: &[u8], c: &mut u8, src: &mut Source) -> bool {
    for &e in expected {
        if c.to_ascii_uppercase() != e {
            return false;
        }
        *c = src.get();
    }
    true
}

/// Finds a floating point number at the read position. Returns its sign and what it is.
fn scan_float(src: &mut Source) -> (bool, Scanned) {
    let mut stored = src.save();
    let mut c = src.get();
    while is_space(c) {
        c = src.get();
    }
    let negative = c == b'-';
    if c == b'-' || c == b'+' {
        c = src.get();
    }

    if c == b'I' || c == b'i' {
        if !next_characters(b"INF", &mut c, src) {
            src.restore(stored);
            return (negative, Scanned::NoDigits);
        }
        src.unget();
        stored = src.save();
        c = src.get();
        if !next_characters(b"INITY", &mut c, src) {
            return (negative, if src.restore(stored) { Scanned::Infinity } else { Scanned::NoDigits });
        }
        src.unget();
        return (negative, Scanned::Infinity);
    }

    if c == b'N' || c == b'n' {
        if !next_characters(b"NAN", &mut c, src) {
            src.restore(stored);
            return (negative, Scanned::NoDigits);
        }
        src.unget();
        stored = src.save();
        c = src.get();
        if c != b'(' {
            return (negative, if src.restore(stored) { Scanned::QuietNan } else { Scanned::NoDigits });
        }
        c = src.get();
        // a word that only starts like "snan)" or "ind)" is read on from where it stopped matching
        if next_characters(b"SNAN)", &mut c, src) {
            src.unget();
            return (negative, Scanned::SignalingNan);
        }
        if next_characters(b"IND)", &mut c, src) {
            src.unget();
            return (negative, Scanned::Indeterminate);
        }
        while c != b')' && c != 0 {
            if !(c.is_ascii_alphanumeric() || c == b'_') {
                return (negative, if src.restore(stored) { Scanned::QuietNan } else { Scanned::NoDigits });
            }
            c = src.get();
        }
        if c != b')' {
            return (negative, if src.restore(stored) { Scanned::QuietNan } else { Scanned::NoDigits });
        }
        return (negative, Scanned::QuietNan);
    }

    let mut hex = false;
    if c == b'0' {
        let next_stored = src.save();
        let next = src.get();
        if next == b'x' || next == b'X' {
            hex = true;
            c = src.get();
            // the "0" alone is a number if no digits follow the "0x"
            stored = next_stored;
        } else {
            src.unget();
        }
    }
    let max_digit = if hex { 15 } else { 9 };
    let mut digits: Vec<u8> = Vec::new();
    let mut adjustment: i32 = 0;
    let mut found = false;

    while c == b'0' {
        found = true;
        c = src.get();
    }
    loop {
        let d = digit(c);
        if d > max_digit {
            break;
        }
        found = true;
        if digits.len() < MAX_DIGITS {
            digits.push(d as u8);
        }
        adjustment = adjustment.saturating_add(1);
        c = src.get();
    }
    if c == b'.' {
        c = src.get();
        if digits.is_empty() {
            while c == b'0' {
                found = true;
                adjustment = adjustment.saturating_sub(1);
                c = src.get();
            }
        }
        loop {
            let d = digit(c);
            if d > max_digit {
                break;
            }
            found = true;
            if digits.len() < MAX_DIGITS {
                digits.push(d as u8);
            }
            c = src.get();
        }
    }
    if !found {
        if !src.restore(stored) {
            return (negative, Scanned::NoDigits);
        }
        return (negative, if hex { Scanned::Zero } else { Scanned::NoDigits });
    }

    src.unget();
    stored = src.save();
    c = src.get();
    let has_exponent = match c {
        b'e' | b'E' => !hex,
        b'p' | b'P' => hex,
        _ => false,
    };
    let mut exponent: i32 = 0;
    if has_exponent {
        c = src.get();
        let exponent_negative = c == b'-';
        if c == b'+' || c == b'-' {
            c = src.get();
        }
        let mut has_digits = false;
        while c == b'0' {
            has_digits = true;
            c = src.get();
        }
        loop {
            let d = digit(c);
            if d >= 10 {
                break;
            }
            has_digits = true;
            exponent = exponent * 10 + d as i32;
            if exponent > MAX_EXPONENT {
                exponent = MAX_EXPONENT + 1;
                break;
            }
            c = src.get();
        }
        while digit(c) < 10 {
            c = src.get();
        }
        if exponent_negative {
            exponent = -exponent;
        }
        if !has_digits {
            if src.restore(stored) {
                src.get();
            } else {
                return (negative, Scanned::NoDigits);
            }
        }
    }
    src.unget();

    while digits.last() == Some(&0) {
        digits.pop();
    }
    if digits.is_empty() {
        return (negative, Scanned::Zero);
    }
    if exponent > MAX_EXPONENT {
        return (negative, Scanned::Overflow);
    }
    if exponent < -MAX_EXPONENT {
        return (negative, Scanned::Underflow);
    }
    exponent = exponent.saturating_add(adjustment.saturating_mul(if hex { 4 } else { 1 }));
    if exponent > MAX_EXPONENT {
        return (negative, Scanned::Overflow);
    }
    if exponent < -MAX_EXPONENT {
        return (negative, Scanned::Underflow);
    }
    (negative, if hex { Scanned::Hex(digits, exponent) } else { Scanned::Decimal(digits, exponent) })
}

/// The layout of `f32` or `f64`.
struct Format {
    mantissa_bits: u32,
    exponent_bits: u32,
}
const F64: Format = Format { mantissa_bits: 53, exponent_bits: 11 };
const F32: Format = Format { mantissa_bits: 24, exponent_bits: 8 };

impl Format {
    fn sign(&self, negative: bool) -> u64 {
        (negative as u64) << (self.mantissa_bits - 1 + self.exponent_bits)
    }
    fn exponent_mask(&self) -> u64 {
        ((1u64 << self.exponent_bits) - 1) << (self.mantissa_bits - 1)
    }
    fn fraction_mask(&self) -> u64 {
        (1u64 << (self.mantissa_bits - 1)) - 1
    }

    /// 0.digits (base 16) x 2^exponent, rounded to the nearest value, ties to even.
    fn hex_bits(&self, digits: &[u8], exponent: i32) -> u64 {
        let mut mantissa: u64 = 0;
        let mut exponent = exponent as i64;
        let mut sticky = false;
        for &d in digits {
            if mantissa < 1 << 59 {
                mantissa = mantissa * 16 + d as u64;
                exponent -= 4;
            } else {
                sticky |= d != 0;
            }
        }
        // value = mantissa x 2^exponent, plus a little when `sticky`
        let top = 63 - mantissa.leading_zeros() as i64;
        let bias = (1i64 << (self.exponent_bits - 1)) - 1;
        let min_exponent = 1 - bias;
        // exponent of the value's top bit
        let value_exponent = top + exponent;
        // exponent of the last bit that is kept
        let last = value_exponent.max(min_exponent) - (self.mantissa_bits as i64 - 1);
        let shift = last - exponent;
        let mut kept = if shift <= 0 {
            mantissa << (-shift)
        } else if shift >= 64 {
            0
        } else {
            let half = 1u64 << (shift - 1);
            let rest = mantissa & ((1u64 << shift) - 1);
            let mut kept = mantissa >> shift;
            if rest > half || (rest == half && (sticky || kept & 1 == 1)) {
                kept += 1;
            }
            kept
        };
        let mut biased = value_exponent.max(min_exponent) + bias;
        if kept >> self.mantissa_bits != 0 {
            kept >>= 1;
            biased += 1;
        }
        if kept >> (self.mantissa_bits - 1) == 0 {
            biased = 0; // too small for a full mantissa
        }
        if biased >= (1i64 << self.exponent_bits) - 1 {
            return self.exponent_mask();
        }
        ((biased as u64) << (self.mantissa_bits - 1)) | (kept & self.fraction_mask())
    }

    fn assemble(&self, negative: bool, scanned: &Scanned) -> u64 {
        let magnitude = match scanned {
            Scanned::NoDigits | Scanned::Zero | Scanned::Underflow => 0,
            Scanned::Infinity | Scanned::Overflow => self.exponent_mask(),
            Scanned::QuietNan => self.exponent_mask() | self.fraction_mask(),
            Scanned::SignalingNan => self.exponent_mask() | 1,
            Scanned::Indeterminate => {
                return self.sign(true) | self.exponent_mask() | (1u64 << (self.mantissa_bits - 2));
            }
            Scanned::Hex(digits, exponent) => self.hex_bits(digits, *exponent),
            Scanned::Decimal(digits, exponent) => {
                let mut text = String::with_capacity(digits.len() + 16);
                text.push_str("0.");
                text.extend(digits.iter().map(|&d| (b'0' + d) as char));
                text.push('e');
                text.push_str(&exponent.to_string());
                let nearest = if self.mantissa_bits == 53 {
                    text.parse::<f64>().map_or(0, f64::to_bits)
                } else {
                    text.parse::<f32>().map_or(0, |v| v.to_bits() as u64)
                };
                nearest + tie_goes_up(digits, *exponent, self.mantissa_bits + 1) as u64
            }
        };
        self.sign(negative) | magnitude
    }
}

/// The C runtime rounds a number that lies exactly between two values to the one with an even
/// last bit, except in one case, where it goes up: the number has a whole part, at most nine
/// digits after the point, and its division inside the runtime takes the path for a small divisor
/// and a large dividend, which reports a remainder when there is none. This finds that case.
/// `required` is the number of mantissa bits plus one.
fn tie_goes_up(digits: &[u8], exponent: i32, required: u32) -> bool {
    if exponent <= 0 || exponent as usize >= digits.len() {
        return false;
    }
    let (whole, fraction) = digits.split_at(exponent as usize);
    if fraction.len() > 9 {
        return false;
    }
    let mut int: u128 = 0;
    for &d in whole {
        int = int * 10 + d as u128;
        if int >> 54 != 0 {
            return false;
        }
    }
    let int_bits = 128 - int.leading_zeros();
    if int_bits >= required {
        return false;
    }
    let numerator = fraction.iter().fold(0u128, |n, &d| n * 10 + d as u128);
    let denominator = 10u128.pow(fraction.len() as u32);
    let bits = |v: u128| 128 - v.leading_zeros();
    let need = required - int_bits;
    if bits(denominator).saturating_sub(bits(numerator)) > need {
        return false;
    }
    let shifted = numerator << need;
    if shifted >> 32 == 0 || shifted % denominator != 0 {
        return false;
    }
    // one bit more than the result holds: a set last bit under a clear one is the tie that
    // should have stayed
    let mantissa = (int << need) + shifted / denominator;
    mantissa & 3 == 1
}

/// `atof`.
pub fn atof(text: &[u8]) -> f64 {
    let mut src = Source::new(text, false);
    let (negative, scanned) = scan_float(&mut src);
    if matches!(scanned, Scanned::NoDigits) {
        return 0.0;
    }
    f64::from_bits(F64.assemble(negative, &scanned))
}

/// `strtof`: the number and how many bytes it took. None: there is none.
pub fn strtof(text: &[u8]) -> Option<(f32, usize)> {
    let mut src = Source::new(text, false);
    let (negative, scanned) = scan_float(&mut src);
    if matches!(scanned, Scanned::NoDigits) {
        return None;
    }
    Some((f32::from_bits(F32.assemble(negative, &scanned) as u32), src.pos))
}

/// `sscanf(text, "%f,%f,...", ...)` with one `%f` per element of `out`. Returns how many were
/// read; the others keep their value.
pub fn scan_floats(text: &[u8], out: &mut [f32]) -> usize {
    let mut pos = 0;
    for (i, value) in out.iter_mut().enumerate() {
        if !next_field(text, &mut pos, i) {
            return i;
        }
        let mut field = Source::new(&text[pos..], true);
        let (negative, scanned) = scan_float(&mut field);
        if matches!(scanned, Scanned::NoDigits) {
            return i;
        }
        *value = f32::from_bits(F32.assemble(negative, &scanned) as u32);
        pos += field.pos;
    }
    out.len()
}

/// Steps over the comma before every field but the first, then over white space.
fn next_field(text: &[u8], pos: &mut usize, index: usize) -> bool {
    if index > 0 {
        if text.get(*pos) != Some(&b',') {
            return false;
        }
        *pos += 1;
    }
    while text.get(*pos).is_some_and(|&c| is_space(c)) {
        *pos += 1;
    }
    true
}

/// `sscanf(text, "%d,%d,...", ...)` with one `%d` per element of `out`. Returns how many were
/// read; the others keep their value.
pub fn scan_ints(text: &[u8], out: &mut [i32]) -> usize {
    let mut pos = 0;
    for (i, value) in out.iter_mut().enumerate() {
        if !next_field(text, &mut pos, i) {
            return i;
        }
        let mut field = Source::new(&text[pos..], true);
        match parse_integer(&mut field, 64, true) {
            Some(v) => *value = v as u32 as i32,
            None => return i,
        }
        pos += field.pos;
    }
    out.len()
}

/// `sscanf(text, "%d")`: the number and how many bytes it took with the white space in front
pub fn scan_int(text: &[u8]) -> Option<(i32, usize)> {
    let mut pos = 0;
    next_field(text, &mut pos, 0);
    let mut field = Source::new(&text[pos..], true);
    let v = parse_integer(&mut field, 64, true)?;
    Some((v as u32 as i32, pos + field.pos))
}

/// `sscanf(text, "%dx%d", ...)`, when it reads both
pub fn scan_size(text: &[u8]) -> Option<(i32, i32)> {
    let mut first = Source::new(text, true);
    let width = parse_integer(&mut first, 64, true)?;
    let rest = text[first.pos..].strip_prefix(b"x")?;
    let height = parse_integer(&mut Source::new(rest, true), 64, true)?;
    Some((width as i32, height as i32))
}

/// A number to read with [`scan_fields`].
pub enum Field<'a> {
    Int(&'a mut i32),
    Float(&'a mut f32),
}

/// `sscanf` with `%d` and `%f` mixed and commas between them. Returns how many were read; the
/// others keep their value.
pub fn scan_fields(text: &[u8], out: &mut [Field]) -> usize {
    let mut pos = 0;
    for (i, value) in out.iter_mut().enumerate() {
        if !next_field(text, &mut pos, i) {
            return i;
        }
        let mut field = Source::new(&text[pos..], true);
        match value {
            Field::Int(value) => match parse_integer(&mut field, 64, true) {
                Some(v) => **value = v as u32 as i32,
                None => return i,
            },
            Field::Float(value) => {
                let (negative, scanned) = scan_float(&mut field);
                if matches!(scanned, Scanned::NoDigits) {
                    return i;
                }
                **value = f32::from_bits(F32.assemble(negative, &scanned) as u32);
            }
        }
        pos += field.pos;
    }
    out.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers() {
        assert_eq!(atoi(b"  42abc"), 42);
        assert_eq!(atoi(b"-7"), -7);
        assert_eq!(atoi(b"+"), 0);
        assert_eq!(atoi(b"99999999999"), i32::MAX);
        assert_eq!(atoi(b"-99999999999"), i32::MIN);
        assert_eq!(atoi64(b"-9223372036854775809"), i64::MIN);
        assert_eq!(strtoui64(b"-1"), u64::MAX);
        assert_eq!(strtoui64(b"18446744073709551616"), u64::MAX);
    }

    #[test]
    fn decimals() {
        assert_eq!(atof(b"1.5f"), 1.5);
        assert_eq!(atof(b" -0.25e1x"), -2.5);
        assert_eq!(atof(b"1e"), 1.0);
        assert_eq!(atof(b".5"), 0.5);
        assert_eq!(atof(b"abc"), 0.0);
        assert_eq!(atof(b"0x1.8p1"), 3.0);
        assert_eq!(atof(b"0x"), 0.0);
        assert_eq!(atof(b"1e999"), f64::INFINITY);
        assert_eq!(atof(b"4.9e-324"), f64::from_bits(1));
        assert_eq!(atof(b"0x1p-1074"), f64::from_bits(1));
        assert_eq!(atof(b"0x1.fffffffffffff8p1023"), f64::INFINITY);
        assert!(atof(b"-0").is_sign_negative());
        // the runtime's one wrong tie, and its neighbours that are right
        let mut v = [0f32; 1];
        scan_floats(b"59904.947265625", &mut v);
        assert_eq!(v[0].to_bits(), 0x476a00f3);
        scan_floats(b"64504.001953125", &mut v);
        assert_eq!(v[0].to_bits(), 0x477bf800);
        // 0xFF is taken for the end of the text and swallowed
        scan_floats(b"3\xffe5", &mut v);
        assert_eq!(v[0], 300000.0);
        scan_floats(b"0\xff31", &mut v);
        assert_eq!(v[0], 31.0);
        scan_floats(b"16777217", &mut v);
        assert_eq!(v[0].to_bits(), 0x4b800000);
    }

    #[test]
    fn lists() {
        let mut v = [9.0f32; 3];
        assert_eq!(scan_floats(b"1.5, 2,3", &mut v), 3);
        assert_eq!(v, [1.5, 2.0, 3.0]);
        let mut v = [9.0f32; 3];
        assert_eq!(scan_floats(b"1.5 ,2", &mut v), 1);
        assert_eq!(v, [1.5, 9.0, 9.0]);
        let mut d = [7i32; 4];
        assert_eq!(scan_ints(b"1,-2,x", &mut d), 2);
        assert_eq!(d, [1, -2, 7, 7]);
        let mut d = [0i32; 1];
        assert_eq!(scan_ints(b"4294967297", &mut d), 1);
        assert_eq!(d, [1]);
    }
}
