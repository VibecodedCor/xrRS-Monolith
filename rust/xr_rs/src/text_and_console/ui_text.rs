//! Measuring and breaking the texts of the game's windows: the widths of `CGameFont`, UTF-8 as the
//! engine reads it (`MbHelpers`), colour tags such as `%c[255,160,160,160]` and word wrap
//! (`CUILines`, see [`super::text_block`]). Drawing is in C++.
//!
//! Most languages have fonts of 256 letters and one byte per letter. Chinese and others have a
//! font of 65,536 and texts in UTF-8.

use crate::num;

// ---- letters ----

/// The letters of a text. Text that is not UTF-8 is taken byte by byte, and so is text with letters
/// above 0xFFFF, which the engine does not know.
pub struct Letters<'a> {
    text: &'a [u8],
    at: usize,
    utf8: bool,
}

/// The letter at the start and its bytes.
fn first_letter(text: &[u8]) -> Option<(u16, usize)> {
    let next = |i: usize| text.get(i).filter(|&&b| b & 0xC0 == 0x80).map(|&b| (b & 0x3F) as u16);
    let b = *text.first()?;
    Some(match b {
        0..=0x7F => (b as u16, 1),
        0xC0..=0xDF => ((b as u16 & 0x1F) << 6 | next(1)?, 2),
        0xE0..=0xEF => ((b as u16) << 12 | next(1)? << 6 | next(2)?, 3),
        _ => return None,
    })
}

impl<'a> Letters<'a> {
    pub fn new(text: &'a [u8]) -> Self {
        let mut at = 0;
        while let Some((_, n)) = first_letter(&text[at..]) {
            at += n;
        }
        Letters { text, at: 0, utf8: at == text.len() }
    }
    /// Where the engine says the next letter starts. Without UTF-8 it says one more than is true.
    pub fn position(&self) -> u16 {
        (self.at + (!self.utf8 && !self.text.is_empty()) as usize) as u16
    }
}

impl Iterator for Letters<'_> {
    type Item = u16;
    fn next(&mut self) -> Option<u16> {
        let rest = &self.text[self.at..];
        let (c, n) = if self.utf8 { first_letter(rest)? } else { (*rest.first()? as u16, 1) };
        self.at += n;
        Some(c)
    }
}

/// Letters that get some more room.
pub(crate) fn needs_space(c: u16) -> bool {
    matches!(c, 0x20 | 0x3000 | 0xFF01 | 0xFF0C | 0xFF0E | 0xFF1A | 0xFF1B | 0xFF1F | 0x2026 | 0x3002 | 0x3001)
}

/// No line starts with these,
fn bad_start(c: u16) -> bool {
    needs_space(c) || matches!(c, 0x21 | 0x2C | 0x2E | 0x3A | 0x3B | 0x3F | 0x29 | 0xFF09)
}

/// and none ends with these.
fn bad_end(c: u16) -> bool {
    matches!(c, 0x28 | 0xFF08 | 0x4E00)
}

// ---- fonts ----

/// A font as the C++ hands it over.
#[derive(Clone, Copy)]
pub struct Font<'a> {
    /// Place in the texture and width of every letter.
    pub letters: &'a [[f32; 3]],
    /// Room after a letter that needs space.
    pub space: f32,
    pub scale: f32,
    pub interval: f32,
    /// 65,536 letters and UTF-8.
    pub wide: bool,
}

impl Font<'_> {
    fn letter(&self, c: u16) -> f32 {
        self.letters.get(c as usize).map_or(0.0, |l| l[2])
    }
    /// In a text of a wide font.
    fn wide_letter(&self, c: u16) -> f32 {
        let w = self.letter(c) - 2.0;
        if needs_space(c) { w + self.space } else { w }
    }
    fn scaled(&self, w: f32) -> f32 {
        w * self.scale * self.interval
    }
    pub fn letters_width(&self, letters: impl Iterator<Item = u16>) -> f32 {
        self.scaled(letters.fold(0.0, |x, c| x + self.wide_letter(c)))
    }
    pub fn width(&self, text: &[u8]) -> f32 {
        if self.wide {
            self.letters_width(Letters::new(text))
        } else {
            self.scaled(text.iter().fold(0.0, |x, &c| x + self.letter(c as u16)))
        }
    }
    pub fn byte_width(&self, c: u8) -> f32 {
        self.scaled(self.letter(if self.wide && c == b' ' { 0 } else { c as u16 }))
    }

    /// How many bytes of the text fit into this width.
    pub fn cut(&self, width: f32, text: &[u8]) -> u16 {
        let mut letters = Letters::new(text);
        let mut x = 0.0;
        loop {
            let at = letters.position();
            let Some(c) = letters.next() else { return at };
            let w = self.wide_letter(c);
            if x + w > width {
                return at;
            }
            x += w;
        }
    }

    /// Where to break the text into lines of this width.
    pub fn breaks(&self, width: f32, text: &[u8]) -> Vec<u16> {
        let mut out = Vec::new();
        let mut letters = Letters::new(text);
        let mut x = 0.0;
        let mut before = None;
        loop {
            let at = letters.position();
            let Some(c) = letters.next() else { return out };
            let w = self.wide_letter(c);
            let last = letters.at == text.len();
            if x + w > width && !bad_start(c) && !last && before.is_some_and(|b| !bad_end(b)) {
                x = w;
                out.push(at);
            } else {
                x += w;
            }
            before = Some(c);
        }
    }

    /// The lines of the tip on the loading screen (`draw_multiline_text`). Every line comes with the space after it.
    pub fn tip<'t>(&self, width: f32, text: &'t [u8]) -> Vec<&'t [u8]> {
        if text.is_empty() {
            Vec::new()
        } else if self.wide {
            self.wide_tip(width, text)
        } else {
            self.plain_tip(width, text)
        }
    }
    /// Words stay whole.
    fn plain_tip<'t>(&self, width: f32, text: &'t [u8]) -> Vec<&'t [u8]> {
        let mut out = Vec::new();
        let (mut start, mut at, mut x) = (0, 0, 0.0);
        while at < text.len() {
            let length = text[at..].iter().position(|c| b" \t\r\n,.:!".contains(c)).unwrap_or(text.len() - at);
            let word = text[at..at + length].iter().fold(0.0, |x, &c| x + self.byte_width(c));
            // One that is too long for any line gets its own. The C++ never came to an end there.
            if x + word > width && start < at {
                out.push(&text[start..at]);
                (start, x) = (at, 0.0);
            }
            x += word;
            at = (at + length + 1).min(text.len());
        }
        out.push(&text[start..]);
        out
    }
    /// With the rules of [`Self::breaks`], and new lines where the text says so
    fn wide_tip<'t>(&self, width: f32, text: &'t [u8]) -> Vec<&'t [u8]> {
        let mut out = Vec::new();
        let mut rest = text;
        loop {
            let end = (0..rest.len()).find(|&i| matches!(rest[i], b'\n' | b'\r') || rest[i..].starts_with(NEW_LINE)).unwrap_or(rest.len());
            let part = &rest[..end];
            let mut from = 0;
            for to in self.breaks(width, part).into_iter().map(usize::from).take(MOST_LETTERS).chain([part.len()]) {
                in_pieces(&part[from..to], &mut out);
                from = to;
            }
            if end == rest.len() {
                return out;
            }
            let two = rest[end..].starts_with(NEW_LINE) || rest[end..].starts_with(b"\r\n");
            rest = &rest[end + if two { 2 } else { 1 }..];
        }
    }
}
/// `MAX_MB_CHARS`
const MOST_LETTERS: usize = 4096;

/// A font takes at most 1,023 bytes at a time. Letters stay whole.
fn in_pieces<'t>(mut line: &'t [u8], out: &mut Vec<&'t [u8]>) {
    const MOST: usize = 1023;
    while line.len() > MOST {
        let end = (2..=MOST).rev().find(|&i| line[i] & 0xC0 != 0x80).unwrap_or(1);
        let (piece, rest) = line.split_at(end);
        out.push(piece);
        line = rest;
    }
    out.push(line);
}

// ---- texts in windows ----

const TAG: &[u8] = b"%c[";
const DEFAULT_TAG: &[u8] = b"%c[default]";
/// Two letters in the text: a backslash and an n.
const NEW_LINE: &[u8] = b"\\n";

fn find(text: &[u8], part: &[u8], from: usize) -> Option<usize> {
    text.get(from..)?.windows(part.len()).position(|w| w == part).map(|n| n + from)
}

fn with_alpha(color: u32, of: u32) -> u32 {
    color & 0x00FF_FFFF | of & 0xFF00_0000
}

/// A part of one colour.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Part<'a> {
    pub text: &'a [u8],
    pub color: u32,
    /// A new line follows.
    pub ends_line: bool,
}

/// The colour of a text that starts with a tag, which ends at `end`.
fn tag_color(text: &[u8], end: usize, default: u32, named: &impl Fn(&[u8]) -> Option<u32>) -> u32 {
    // The start of the word is enough
    if end <= DEFAULT_TAG.len() && find(text, &DEFAULT_TAG[..end], 0).is_some() {
        return default;
    }
    if let Some(c) = named(&text[TAG.len()..end]) {
        return c;
    }
    let comma = |from: usize| find(text, b",", from).map(|n| n + 1);
    let numbers = || {
        let r = comma(0)?;
        let g = comma(r)?;
        let b = comma(g)?;
        Some([TAG.len(), r, g, b])
    };
    numbers().map_or(default, |at| at.iter().fold(0, |c, &n| c << 8 | num::atoi(&text[n..]) as u32 & 0xFF))
}

/// The parts between the colour tags. All get the alpha of the default colour.
pub fn colored<'a>(text: &'a [u8], default: u32, named: impl Fn(&[u8]) -> Option<u32>) -> Vec<Part<'a>> {
    let mut parts = Vec::new();
    let mut rest = text;
    loop {
        // the first two tags that have an end
        let tag = |from: usize| find(rest, TAG, from).and_then(|a| Some((a, find(rest, b"]", a)?)));
        let first = tag(0);
        let (part, color, taken) = match first {
            None => (rest, default, rest.len()),
            Some((0, end)) => {
                let next = tag(end).map_or(rest.len(), |t| t.0);
                (&rest[end + 1..next], tag_color(&rest[..next], end, default, &named), next)
            }
            Some((begin, _)) => (&rest[..begin], default, begin),
        };
        parts.push(Part { text: part, color: with_alpha(color, default), ends_line: false });
        rest = &rest[taken..];
        if rest.is_empty() {
            return parts;
        }
    }
}

/// Breaks the parts where the text has a new line.
fn new_lines(parts: Vec<Part>) -> Vec<Part> {
    let mut out = Vec::new();
    for p in parts {
        let mut rest = p.text;
        while let Some(n) = find(rest, NEW_LINE, 0) {
            out.push(Part { text: &rest[..n], color: p.color, ends_line: true });
            rest = &rest[n + NEW_LINE.len()..];
        }
        out.push(Part { text: rest, ..p });
    }
    out
}

/// What a window wants of its text.
pub struct Window {
    pub color: u32,
    pub width: f32,
    /// Pixels of the screen for one of the window.
    pub scale: f32,
    pub tags: bool,
    pub new_lines: bool,
}

pub trait Lines {
    /// Adds to the line.
    fn part(&mut self, text: &[u8], color: u32);
    fn end(&mut self);
}

/// White space for `isspace`.
fn is_space(c: u8) -> bool {
    c == b' ' || (9..=13).contains(&c)
}

/// The text in lines.
pub fn lay_out(text: &[u8], font: &Font, window: &Window, named: impl Fn(&[u8]) -> Option<u32>, lines: &mut impl Lines) {
    let mut parts =
        if window.tags { colored(text, window.color, named) } else { vec![Part { text, color: window.color, ends_line: false }] };
    if window.new_lines {
        parts = new_lines(parts);
    }
    if font.wide {
        lay_out_wide(&parts, font, window, lines);
    } else {
        lay_out_bytes(&parts, font, window, lines);
    }
}

fn lay_out_wide(parts: &[Part], font: &Font, window: &Window, lines: &mut impl Lines) {
    // Several colours without a new line are not broken at all
    if parts.len() > 1 && !parts.iter().any(|p| p.ends_line) {
        parts.iter().for_each(|p| lines.part(p.text, p.color));
        return lines.end();
    }
    let width = window.width / (1.0 / window.scale);
    for (i, p) in parts.iter().enumerate() {
        let mut from = 0;
        for at in font.breaks(width, p.text) {
            let at = at as usize;
            lines.part(p.text.get(from..at).unwrap_or(b""), p.color);
            lines.end();
            from = at;
        }
        lines.part(&p.text[from..], p.color);
        if p.ends_line || i + 1 == parts.len() {
            lines.end();
        }
    }
}

/// Empty lines are left out, as the game has always done with these fonts.
fn lay_out_bytes(parts: &[Part], font: &Font, window: &Window, lines: &mut impl Lines) {
    let width_of = |c: u8| font.byte_width(c) / window.scale;
    let spare = width_of(b'o');
    let mut x = 0.0;
    let mut open = false; // the line has parts
    for p in parts {
        let mut from = 0;
        let mut space = 0; // the last one that a line can end with; the first letter does not count
        let mut i = 0;
        while i < p.text.len() {
            let c = p.text[i];
            let last = i + 1 == p.text.len();
            if is_space(c) {
                space = i;
            }
            let w = width_of(c);
            let over = x + w + spare > window.width;
            if over || last {
                if space > 0 && !last {
                    i = space;
                    space = 0;
                }
                lines.part(p.text.get(from..=i).unwrap_or(b""), p.color);
                open = true;
                from = i + 1;
            } else {
                x += w;
            }
            if over || (last && p.ends_line) {
                lines.end();
                open = false;
                x = 0.0;
            }
            i += 1;
        }
    }
    if open {
        lines.end();
    }
}

/// The text with `..` at its end if it is wider than the window. None: it fits.
pub fn shorten(text: &[u8], font: &Font, width: f32, scale: f32) -> Option<Vec<u8>> {
    if font.width(text) / scale < width {
        return None;
    }
    let dots = font.width(b"..") / scale;
    let mut x = 0.0;
    let mut n = 0;
    while x + dots < width && n < text.len() {
        x += font.byte_width(text[n]) / scale;
        if x + dots < width {
            n += 1;
        }
    }
    Some([&text[..n], b".."].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Shown(String);
    impl Lines for Shown {
        fn part(&mut self, text: &[u8], color: u32) {
            self.0 += &format!("{}:{color:x},", String::from_utf8_lossy(text));
        }
        fn end(&mut self) {
            self.0 += "|";
        }
    }

    fn show(text: &str, width: f32, wide: bool) -> String {
        let letters = vec![[0.0, 0.0, if wide { 12.0 } else { 10.0 }]; if wide { 0x10000 } else { 256 }];
        let font = Font { letters: &letters, space: 5.0, scale: 1.0, interval: 1.0, wide };
        let window = Window { color: 0xFF00_0001, width, scale: 1.0, tags: true, new_lines: true };
        let mut s = Shown::default();
        lay_out(text.as_bytes(), &font, &window, |n| (n == b"red").then_some(0x00FF_0000), &mut s);
        s.0
    }

    #[test]
    fn letters() {
        let all = |t: &[u8]| Letters::new(t).collect::<Vec<_>>();
        assert_eq!(all("aЖ中".as_bytes()), [0x61, 0x416, 0x4E2D]);
        assert_eq!(all(b"a\xC6"), [0x61, 0xC6]);
        assert_eq!(all("😀".as_bytes()).len(), 4);
    }

    #[test]
    fn wrapping() {
        assert_eq!(show("one two three", 80.0, false), "one two :ff000001,|three:ff000001,|");
        assert_eq!(show("a\\n\\nb", 80.0, false), "a:ff000001,|b:ff000001,|");
        assert_eq!(show("a\\n\\nb", 80.0, true), "a:ff000001,|:ff000001,|b:ff000001,|");
        assert_eq!(show("中中中中中", 35.0, true), "中中中:ff000001,|中中:ff000001,|");
    }

    #[test]
    fn colors() {
        assert_eq!(show("x%c[1,2,3,4]y%c[red]z%c[default]w%c[", 999.0, false), "x:ff000001,y:ff020304,z:ffff0000,w%c[:ff000001,|");
    }

    #[test]
    fn dots() {
        let letters = [[0.0, 0.0, 10.0]; 256];
        let font = Font { letters: &letters, space: 0.0, scale: 1.0, interval: 1.0, wide: false };
        assert_eq!(shorten(b"abc", &font, 31.0, 1.0), None);
        assert_eq!(shorten(b"abcdef", &font, 45.0, 1.0), Some(b"ab..".to_vec()));
        assert_eq!(shorten(b"a", &font, 5.0, 1.0), Some(b"..".to_vec()));
    }
}
