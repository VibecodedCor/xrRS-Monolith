//! The small tools for lists and texts, `src/xrCore/xr_trims.cpp` and
//! `string_concatenations.cpp`. Every list in a config value passes through
//! them.
//!
//! They work on C strings in place, and the engine calls many of them with a
//! target that is also a source, such as `strconcat(size, a, a, "b")`. So
//! they go through pointers byte by byte in the order of the C++, and take no
//! slices, which must not overlap.
//!
//! What looks like a mistake here is one of the C++ that the game's data may
//! rely on:
//! * two separators in a row end a list: `a,,b` has the two items `a` and
//!   nothing (see [`count`]), but the item with index 2 is `b`;
//! * the end is trimmed down to the first letter, never further, so a text of
//!   one space stays as it is if only the end is trimmed;
//! * trimming the end of an empty text writes a zero *behind* its end;
//! * all bytes up to the space count as white space, but not `\xA0`.

use core::ffi::{c_char, CStr};

/// `strchr`. With 0 for `c` it finds the end of the text.
///
/// # Safety
/// `s` ends with a zero.
unsafe fn find(mut s: *const u8, c: u8) -> Option<*const u8> {
    loop {
        if *s == c {
            return Some(s);
        }
        if *s == 0 {
            return None;
        }
        s = s.add(1);
    }
}

/// # Safety
/// `s` ends with a zero.
unsafe fn len(s: *const u8) -> usize {
    core::ffi::CStr::from_ptr(s.cast::<c_char>()).count_bytes()
}

pub fn is_space(c: u8) -> bool {
    c <= b' '
}

/// How many bytes `_TrimLeft` takes away.
///
/// # Safety
/// `s` ends with a zero.
pub unsafe fn spaces(s: *const u8) -> usize {
    let mut n = 0;
    while *s.add(n) != 0 && is_space(*s.add(n)) {
        n += 1;
    }
    n
}

/// `_TrimLeft`.
///
/// # Safety
/// `s` ends with a zero and can be written to.
pub unsafe fn trim_left(s: *mut u8) {
    let n = spaces(s);
    if n != 0 {
        core::ptr::copy(s.add(n), s, len(s.add(n)) + 1);
    }
}

/// `_TrimRight`.
///
/// # Safety
/// `s` ends with a zero and can be written to, one byte behind that zero too.
pub unsafe fn trim_right(s: *mut u8) {
    let mut p = len(s);
    while p != 0 && is_space(*s.add(p)) {
        p -= 1;
    }
    *s.add(p + 1) = 0;
}

/// `_TrimRight` for an `xr_string`, which may hold zeroes: the new length.
pub fn trimmed_len(text: &[u8]) -> usize {
    match text.iter().rposition(|&c| !is_space(c)) {
        Some(last) => last + 1,
        // The first letter stays, whatever it is.
        None => text.len().min(1),
    }
}

/// `_SetPos`: the text from this item on. `None` if there are fewer.
///
/// # Safety
/// `s` ends with a zero, or `index` is 0. `s` may be null then.
pub unsafe fn from_item(mut s: *const u8, index: u32, separator: u8) -> Option<*const u8> {
    for _ in 0..index {
        s = find(s, separator)?.add(1);
    }
    (!s.is_null()).then_some(s)
}

/// Length of the item that starts here.
///
/// # Safety
/// `s` ends with a zero.
pub unsafe fn item_len(s: *const u8, separator: u8) -> usize {
    match find(s, separator) {
        Some(end) => end.offset_from(s) as usize,
        None => len(s),
    }
}

/// `_CopyVal`: the item that starts here, as much of it as fits.
///
/// # Safety
/// `src` ends with a zero, `dst` has room for `dst_size` bytes, which is not 0.
pub unsafe fn copy_item(src: *const u8, dst: *mut u8, dst_size: u32, separator: u8) {
    let n = item_len(src, separator).min((dst_size as usize).wrapping_sub(1));
    core::ptr::copy(src, dst, n);
    *dst.add(n) = 0;
}

/// `_GetItemCount`.
///
/// # Safety
/// `s` is null or ends with a zero.
pub unsafe fn count(s: *const u8, separator: u8) -> u32 {
    if s.is_null() || *s == 0 {
        return 0;
    }
    let (mut n, mut last) = (0, s);
    while let Some(at) = find(last, separator) {
        last = at.add(1);
        n += 1;
        if *last == separator {
            break;
        }
    }
    n + u32::from(*last != 0)
}

/// All items of a list, each without the white space around it (`_GetItem` for as many as `_GetItemCount` says).
pub fn items(list: &CStr, separator: u8) -> Vec<Vec<u8>> {
    let mut room = vec![0u8; list.count_bytes() + 2];
    let list = list.as_ptr().cast();
    // SAFETY: the list ends with a zero, and there is room for all of it and one byte more.
    let item = |i| unsafe {
        copy_item(from_item(list, i, separator)?, room.as_mut_ptr(), room.len() as u32 - 1, separator);
        trim_left(room.as_mut_ptr());
        trim_right(room.as_mut_ptr());
        Some(room[..len(room.as_ptr())].to_vec())
    };
    // SAFETY: as above
    (0..unsafe { count(list, separator) }).map_while(item).collect()
}

/// `_GetItems`: items `start` to before `end`, with the separators between
/// them and the one after them.
///
/// # Safety
/// `src` ends with a zero, `dst` has room for all of it.
pub unsafe fn copy_items(mut src: *const u8, start: i32, end: i32, dst: *mut u8, separator: u8) {
    let (mut n, mut level) = (dst, 0);
    while *src != 0 {
        let c = *src;
        if level >= start && level < end {
            *n = c;
            n = n.add(1);
        }
        // Read again: it may just have been written.
        if *src == separator {
            level += 1;
        }
        if level >= end {
            break;
        }
        src = src.add(1);
    }
    *n = 0;
}

/// `xr_string::Split`: the parts between any of the separators and ends of
/// lines, each without the white space around it. Two separators in a row
/// have no part between them, but one of white space alone is an empty part.
pub fn split(text: &[u8], separators: &[u8], put: impl FnMut(&[u8])) {
    fn white(c: &u8) -> bool {
        b" \t\n\r\x0C\x0B".contains(c)
    }
    text.split(|c| *c == b'\n' || separators.contains(c))
        .filter(|part| !part.is_empty())
        .map(|part| {
            let from = part.iter().position(|c| !white(c)).unwrap_or(part.len());
            let to = part.iter().rposition(|c| !white(c)).map_or(from, |last| last + 1);
            &part[from..to]
        })
        .for_each(put);
}

/// `xr_token`: a name in the game's settings and what it stands for.
#[repr(C)]
pub struct Token {
    pub name: *const c_char,
    pub id: i32,
}

/// `_ParseItem`: the number of the first token with this name, whatever the
/// case of its letters, `u32::MAX` if there is none.
///
/// # Safety
/// `name` ends with a zero, and the tokens with one whose name is null.
pub unsafe fn token(name: *const c_char, mut tokens: *const Token) -> u32 {
    let name = core::ffi::CStr::from_ptr(name).to_bytes();
    while !(*tokens).name.is_null() {
        if core::ffi::CStr::from_ptr((*tokens).name).to_bytes().eq_ignore_ascii_case(name) {
            return (*tokens).id as u32;
        }
        tokens = tokens.add(1);
    }
    u32::MAX
}

/// `strconcat`: puts texts one after the other into `dst`. The number of the
/// text with which it was full, before the zero had its place, if any.
///
/// `full` hears of that at once, because the C++ stops the game there. If it
/// returns, the last letter gives way, for each of the texts that follow too.
/// That is what the C++ does in the build that is shipped.
///
/// # Safety
/// The texts end with a zero, and `dst` has room for `size` bytes, which is
/// not 0.
pub unsafe fn concat(dst: *mut u8, size: i32, texts: &[*const u8], mut full: impl FnMut(usize)) {
    let mut i = dst;
    let end = dst.wrapping_offset(size as isize);
    for (number, &text) in texts.iter().enumerate() {
        let mut j = text;
        while *j != 0 && i < end {
            *i = *j;
            i = i.add(1);
            j = j.add(1);
        }
        if i == end {
            full(number);
            i = i.wrapping_sub(1);
        }
    }
    *i = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits() {
        let mut all = vec![];
        split(b",a, b c ,, \t,x\n;y\r\n", b",;", |p| all.push(String::from_utf8(p.to_vec()).unwrap()));
        assert_eq!(all, ["a", "b c", "", "x", "y"]);
    }

    fn z(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    }
    fn trimmed(s: &str) -> String {
        let mut v = z(s);
        v.push(b'#');
        unsafe {
            trim_left(v.as_mut_ptr());
            trim_right(v.as_mut_ptr());
        }
        String::from_utf8(v[..v.iter().position(|&c| c == 0).unwrap()].to_vec()).unwrap()
    }
    fn text(v: &[u8]) -> &str {
        core::str::from_utf8(&v[..v.iter().position(|&c| c == 0).unwrap()]).unwrap()
    }

    #[test]
    fn lists() {
        let n = |s: &str| unsafe { count(z(s).as_ptr(), b',') };
        assert_eq!([n(""), n(","), n("a"), n("a,"), n("a,b"), n("a,,b"), n(",,"), n(",a")], [0, 1, 1, 1, 2, 2, 2, 2]);
        assert_eq!(unsafe { count(core::ptr::null(), b',') }, 0);
    }

    #[test]
    fn trims() {
        assert_eq!(trimmed("  a b\t\n"), "a b");
        assert_eq!(trimmed("   "), "");
        assert_eq!(trimmed(""), "");
        let mut one = [b' ', 0, b'#'];
        unsafe { trim_right(one.as_mut_ptr()) };
        assert_eq!(one, [b' ', 0, b'#']);
        let mut none = [0, b'#'];
        unsafe { trim_right(none.as_mut_ptr()) };
        assert_eq!(none, [0, 0]);
        assert_eq!([trimmed_len(b""), trimmed_len(b" "), trimmed_len(b"  "), trimmed_len(b"a\0 "), trimmed_len(b"ab")], [0, 1, 1, 1, 2]);
    }

    #[test]
    fn some_items() {
        let (src, mut dst) = (z("a,b,c"), [0; 32]);
        unsafe { copy_items(src.as_ptr(), 1, 2, dst.as_mut_ptr(), b',') };
        assert_eq!(text(&dst), "b,");
    }

    #[test]
    fn concatenating() {
        let (a, b) = (z("abc"), z("de"));
        let run = |size: i32| {
            let (mut dst, mut full) = ([b'#'; 8], vec![]);
            unsafe { concat(dst.as_mut_ptr(), size, &[a.as_ptr(), b.as_ptr()], |n| full.push(n)) };
            (text(&dst).to_string(), full)
        };
        assert_eq!(run(6), ("abcde".into(), vec![]));
        assert_eq!(run(5), ("abcd".into(), vec![1]));
        // The end of the first text gives way to the start of the second one.
        assert_eq!(run(3), ("ab".into(), vec![0, 1]));
        // Target and source are the same.
        let mut same = [0; 8];
        same[..2].copy_from_slice(b"ab");
        let p = same.as_mut_ptr();
        unsafe { concat(p, 8, &[p, b.as_ptr()], |_| panic!()) };
        assert_eq!(text(&same), "abde");
    }
}
