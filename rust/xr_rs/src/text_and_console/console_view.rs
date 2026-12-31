//! What the open console shows: the lines of the log and the place in them, the typed line and the box of
//! suggestions. Port of the drawing of `src/xrEngine/XR_IOConsole.cpp`, which hands the texts and boxes to the renderer.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::console::{About, TIPS_IN_VIEW, Tips};
use super::ui_text::Font;

const fn rgba(r: u32, g: u32, b: u32, a: u32) -> u32 {
    a << 24 | r << 16 | g << 8 | b
}

const PROMPT: u32 = rgba(228, 228, 255, 255);
const TIPS: u32 = rgba(230, 250, 230, 255);
const TYPED: u32 = rgba(138, 138, 245, 255);
const CURSOR: u32 = rgba(255, 255, 255, 255);
const TOTAL: u32 = rgba(250, 250, 15, 180);
const LINE: u32 = rgba(250, 250, 250, 250);

const BACK: u32 = rgba(20, 20, 20, 200);
const TIPS_BACK: u32 = rgba(20, 20, 20, 200);
const TIPS_MARKED: u32 = rgba(90, 90, 140, 230);
const TIPS_TYPED: u32 = rgba(5, 100, 56, 200);
const SCROLL_BACK: u32 = rgba(15, 15, 15, 230);
const SCROLL_AT: u32 = rgba(70, 70, 70, 240);

/// From a line to the next. The screen is 2 high.
const LINE_HEIGHT: f32 = 0.05;
const PROMPT_TEXT: &[u8] = b">>> ";

/// The colour that the first letter of a line of the log stands for
pub fn mark_color(first: u8) -> Option<u32> {
    Some(match first {
        b'~' => rgba(255, 255, 0, 255),
        b'!' => rgba(255, 0, 0, 255),
        b'@' => rgba(100, 100, 255, 255),
        b'#' => rgba(0, 222, 205, 155),
        b'$' => rgba(255, 0, 255, 255),
        b'%' => rgba(155, 55, 170, 155),
        b'^' => rgba(25, 200, 50, 255),
        b'&' => rgba(255, 255, 0, 255),
        b'*' => rgba(128, 128, 128, 255),
        b'-' => rgba(0, 255, 0, 255),
        b'+' => rgba(55, 155, 140, 255),
        b'=' => rgba(205, 205, 105, 255),
        b'/' => rgba(128, 128, 250, 255),
        _ => return None,
    })
}

// ---- the log ----

/// How many lines the console keeps
const KEPT: usize = 1024;

/// The last lines of the log, and how far the player has gone back in them
pub struct Log {
    lines: Vec<Vec<u8>>,
    /// Where the next line goes
    next: usize,
    /// All lines since the start or the last `clear`
    count: u32,
    back: i32,
}

impl Default for Log {
    fn default() -> Self {
        Log { lines: vec![Vec::new(); KEPT], next: 0, count: 0, back: 0 }
    }
}

impl Log {
    pub fn add(&mut self, line: &[u8]) {
        let to = &mut self.lines[self.next];
        to.clear();
        to.extend_from_slice(line);
        self.next = (self.next + 1) % KEPT;
        self.count = self.count.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Vec::clear);
        self.count = 0;
    }

    /// 0: the newest
    fn line(&self, age: usize) -> &[u8] {
        &self.lines[(self.next + 2 * KEPT - 1 - age % KEPT) % KEPT]
    }

    pub fn page_up(&mut self) {
        self.back = (self.back + 1).min(KEPT as i32);
        // There have to be four lines above it.
        if self.line(self.back as usize + 4).is_empty() {
            self.back -= 1;
        }
    }

    /// Up if above 0. The top is found when the lines are drawn.
    pub fn go(&mut self, lines: i32) {
        self.back = (self.back + lines).max(0);
    }

    pub fn to_newest(&mut self) {
        self.back = 0;
    }
}

// ---- what is drawn ----

/// The screen, the typed line and the fonts
pub struct View<'a> {
    pub font: Font<'a>,
    /// For the part of the typed line that is marked
    pub marked_font: Font<'a>,
    pub font_height: f32,
    pub size: (u32, u32),
    /// `Device.fWidth_2`
    pub half_width: f32,
    /// Over the game or the main menu, in the upper half
    pub over_game: bool,
    pub cursor: bool,
    pub before_cursor: &'a [u8],
    /// The typed line in three parts
    pub parts: [&'a [u8]; 3],
}

/// A text at a place on a screen that goes from -1 to 1
#[derive(Debug, PartialEq)]
pub struct Text {
    pub text: Vec<u8>,
    pub x: f32,
    pub y: f32,
    pub color: u32,
    pub marked: bool,
}

/// Left, top, right and bottom in pixels, and the color
pub type Rect = ([f32; 4], u32);

/// The part of a text up to `end`, which may lie behind it
fn upto(text: &[u8], end: i32) -> &[u8] {
    &text[..text.len().min(end as usize)]
}

fn tip_text(tips: &Tips, i: usize) -> &[u8] {
    let text = &tips.list[i].text;
    &text[..text.len() - 1]
}

/// The suggestions in view
fn in_view(tips: &Tips) -> std::ops::Range<usize> {
    let first = tips.first as usize;
    first..tips.list.len().min(first + TIPS_IN_VIEW as usize)
}

impl View<'_> {
    fn width(&self, text: &[u8]) -> f32 {
        if text.is_empty() { 0.0 } else { self.font.width(text) }
    }

    /// The boxes behind the texts
    pub fn rects(&self, tips: &Tips) -> Vec<Rect> {
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let mut all = vec![([0.0, 0.0, width, if self.over_game { 0.5 } else { 1.0 } * height], BACK)];
        let count = tips.list.len();
        if count == 0 || tips.hidden {
            return all;
        }
        let space = self.width(b"_");
        let widest = (0..count).map(|i| self.width(tip_text(tips, i))).fold(self.width(b"xxxxx"), |a, b| if b > a { b } else { a });
        let mut command = self.width(&tips.command[..tips.command.len() - 1]);
        command += if command > 0.01 { space } else { 0.0 };

        let line = self.font_height;
        let left = self.width(PROMPT_TEXT) - space + command;
        let right = left + (widest + 2.0 * space);
        let top = 768.0 * 0.5 * (height / 768.0);
        let bottom = top + (count.min(TIPS_IN_VIEW as usize) as f32 * line + 5.0);
        all.push(([left, top, right, bottom], TIPS_BACK));

        let marked = (0..count as i32).contains(&tips.marked);
        let at = if marked { top + (tips.marked - tips.first) as f32 * line } else { top + 0.0 };
        all.push(([left, at, right, at + if marked { line } else { 0.0 }], TIPS_MARKED));

        for (i, at) in in_view(tips).enumerate() {
            let (tip, text) = (&tips.list[at], tip_text(tips, at));
            if tip.start >= text.len() as i32 {
                continue;
            }
            let y = top + i as f32 * line;
            let x = |end| left + space + self.width(upto(text, end));
            all.push(([x(tip.start), y, x(tip.end), y + line], TIPS_TYPED));
        }

        if count > TIPS_IN_VIEW as usize {
            let right_end = right + 2.0 * space;
            all.push(([right, top, right_end, bottom], SCROLL_BACK));
            let track = bottom - top;
            let size = (track * TIPS_IN_VIEW as f32) / count as f32;
            let size = if size < 0.5 * line { 0.5 * line } else { size };
            let from = top + track * tips.first as f32 / count as f32;
            all.push(([right, from, right_end, from + size], SCROLL_AT));
        }
        all
    }

    /// The parts of a line that is too long for the screen, each with the letter that goes over the edge
    fn rows<'t>(&self, mut text: &'t [u8]) -> Vec<&'t [u8]> {
        let most = 1.98 * self.half_width;
        let mut rows = Vec::new();
        while self.width(text) > most {
            let end = (1..text.len()).find(|&n| self.width(&text[..n]) > most).unwrap_or(text.len());
            rows.push(&text[..end]);
            text = &text[end..];
        }
        rows.push(text);
        rows
    }

    /// The texts, in the order in which they are drawn
    pub fn texts(&self, tips: &Tips, log: &mut Log) -> Vec<Text> {
        let mut all = Vec::new();
        let mut put = |text: &[u8], x: f32, y: f32, color: u32, marked: bool| all.push(Text { text: text.into(), x, y, color, marked });
        let bottom = if self.over_game { 0.0 } else { 1.0 };
        let y = bottom - LINE_HEIGHT * 1.1;
        let pixel = 1.0 / self.half_width;

        // The typed line moves to the left when the cursor would leave the screen.
        let most = 1.9 * self.half_width;
        let prompt = self.width(PROMPT_TEXT);
        let mut cursor = prompt + self.width(self.before_cursor);
        let mut x = 0.0;
        if cursor > most {
            x -= cursor - most;
            cursor = most;
        }
        put(PROMPT_TEXT, -1.0 + x * pixel, y, PROMPT, false);
        x += prompt;

        if !tips.hidden && !tips.list.is_empty() {
            let shift = match tips.about {
                About::Nothing => pixel * 1.0,
                About::Names => pixel * x,
                About::Values => pixel * (prompt + self.width(&tips.command[..tips.command.len() - 1]) + self.width(b"_")),
            };
            for (i, at) in in_view(tips).enumerate() {
                put(tip_text(tips, at), -1.0 + shift, bottom + i as f32 * LINE_HEIGHT, TIPS, false);
            }
        }

        let [before, marked, after] = self.parts;
        put(before, -1.0 + x * pixel, y, TYPED, false);
        x += self.width(before);
        put(marked, -1.0 + x * pixel, y, TYPED, true);
        x += if marked.is_empty() { 0.0 } else { self.marked_font.width(marked) };
        put(after, -1.0 + x * pixel, y, TYPED, false);
        if self.cursor {
            put(b"_", -1.0 + cursor * pixel, y, CURSOR, false);
        }

        // The log, from the newest line up
        let total = (log.count as usize).min(KEPT);
        if total > 0 {
            log.back = log.back.clamp(0, total as i32 - 1);
        }
        let mut y = y;
        for age in log.back as usize..total {
            let line = log.line(age);
            if line.is_empty() {
                continue;
            }
            y -= LINE_HEIGHT;
            if y < -1.0 {
                break;
            }
            let color = mark_color(line[0]).unwrap_or(LINE);
            for (i, row) in self.rows(line).into_iter().rev().enumerate() {
                y -= if i > 0 { LINE_HEIGHT } else { 0.0 };
                put(row, -1.0, y, color, false);
            }
        }

        let digits = (log.count as i32).to_string().len();
        put(format!("[{}]", log.count as i32).as_bytes(), 0.95 - 0.03 * digits as f32, bottom - 2.0 * LINE_HEIGHT, TOTAL, false);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_its_last_lines() {
        let mut log = Log::default();
        for i in 0..KEPT + 10 {
            log.add(i.to_string().as_bytes());
        }
        assert_eq!(log.line(0), (KEPT + 9).to_string().as_bytes());
        assert_eq!(log.line(KEPT - 1), b"10");
        log.clear();
        log.add(b"new");
        assert_eq!((log.line(0), log.line(1), log.count), (&b"new"[..], &b""[..], 1));
    }

    #[test]
    fn page_up_stops_at_the_oldest_line() {
        let mut log = Log::default();
        for _ in 0..8 {
            log.add(b"x");
        }
        for _ in 0..20 {
            log.page_up();
        }
        assert_eq!(log.back, 3);
        log.go(-5);
        assert_eq!(log.back, 0);
    }
}
