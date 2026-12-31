//! Typing in the console and in the edit boxes of menus: what keys do to a line of text, where the cursor goes,
//! what is marked, the undo, and how fast a key that is held down repeats. Port of
//! `src/xrEngine/line_edit_control.cpp` and `edit_actions.cpp`. C++ tells which keys are down and reaches the clipboard
//! and the keyboard layout: `src/xrEngine/xr_rs_typing.cpp`. What the console and the edit boxes do for a key is
//! theirs: they get its number back.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, c_char};

/// One of the texts of a line
type Buffer = usize;
const TEXT: Buffer = 0;
const UNDO: Buffer = 1;
/// What the key that is being pressed puts in
const TYPED: Buffer = 2;
// the parts that are drawn
const BEFORE_CURSOR: Buffer = 3;
const BEFORE_MARK: Buffer = 4;
const MARKED: Buffer = 5;
const AFTER_MARK: Buffer = 6;
const TEXTS: usize = 7;

/// `key_state`
const SHIFT: u32 = 1 | 2;
const CTRL: u32 = 4 | 8;
const ALT: u32 = 16 | 32;
const CAPS_LOCK: u32 = 64;
const NUM_LOCK: u32 = 128;

// `DIK_…`
const KEYS: usize = 256;
const TAB: i32 = 0x0f;
const L_CONTROL: i32 = 0x1d;
const R_CONTROL: i32 = 0x9d;
const L_SHIFT: i32 = 0x2a;
const R_SHIFT: i32 = 0x36;
const L_ALT: i32 = 0x38;
const R_ALT: i32 = 0xb8;
/// By their bits
const HELD: [i32; 6] = [L_SHIFT, R_SHIFT, L_CONTROL, R_CONTROL, L_ALT, R_ALT];

/// What a key does to the line
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Undo,
    MarkAll,
    Overwrite,
    Home,
    End,
    Left,
    Right,
    WordLeft,
    WordRight,
    DeleteBack,
    Delete,
    DeleteWordBack,
    DeleteWord,
    Copy,
    Paste,
    Cut,
    /// Another keyboard layout
    Layout,
    /// Something of whoever has the line, by its number
    Call(u32),
}

/// What a key is there for. The last thing that it was given comes first.
enum Action {
    /// With one of these keys held down
    Does { with: u32, step: Step, otherwise: Option<Box<Action>> },
    /// Types a character, or another with Shift or Caps Lock. If `layout`, the keyboard layout says which.
    Types { character: u8, other: u8, layout: bool },
    /// Is a key to hold down, by its bit
    Holds { bit: u32, otherwise: Option<Box<Action>> },
}

/// What C++ knows of the keyboard and the clipboard: `XrRsLineWorld`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct World {
    pub(crate) is_down: extern "C" fn(key: i32) -> bool,
    /// Caps Lock is on, or else whether Num Lock is off
    pub(crate) lock: extern "C" fn(caps: bool) -> bool,
    /// The text of a key in the layout of the keyboard, with these held down
    pub(crate) text: extern "C" fn(key: i32, held: u32, to: *mut c_char, size: i32) -> bool,
    pub(crate) copy: extern "C" fn(text: *const c_char),
    pub(crate) paste: extern "C" fn(to: *mut c_char, size: u32),
    pub(crate) next_layout: extern "C" fn(),
}

/// What a key does for whoever has the line: [`Line::press_key`]
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Press {
    /// There is no such key.
    NoKey,
    Nothing,
    /// The thing with this number, before [`Line::key_done`]
    Call(u32),
}

/// `line_edit_control`
pub struct Line {
    world: World,
    /// Each has `size` bytes, of which those up to a 0 count
    texts: [Vec<u8>; TEXTS],
    /// By key
    actions: [Option<Box<Action>>; KEYS],
    size: i32,
    cursor: i32,
    /// Where marking began
    start: i32,
    /// What is marked, from here
    from: i32,
    to: i32,
    /// How fast keys repeat
    speed: f32,
    blink_time: f32,
    repeat_time: f32,
    key_time: f32,
    last_time: u32,
    changed_frame: u32,
    keys: u32,
    held: bool,
    overwrite: bool,
    repeat: bool,
    /// The cursor takes the start of the marked part along
    moves_start: bool,
    cursor_shows: bool,
    changed: bool,
    never_marks: bool,
}

/// `terminate_char`: ends a word. The space only if `space`.
fn ends_word(c: u8, space: bool) -> bool {
    if c == b' ' { space } else { c.is_ascii_punctuation() }
}

fn length(text: &[u8]) -> i32 {
    text.iter().position(|&c| c == 0).unwrap_or(text.len()) as i32
}

/// Part of a text up to its end. As with `strncpy_s`, a count below 0 has no limit.
fn part(text: &[u8], from: i32, count: i32) -> Vec<u8> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    text.iter().skip(from.max(0) as usize).take(count).take_while(|&&c| c != 0).copied().collect()
}

/// Writes a text with its 0, if there is room for that
fn put(to: &mut [u8], at: i32, text: &[u8]) {
    let to = to.get_mut(at.max(0) as usize..).unwrap_or_default();
    if to.is_empty() {
        return; // deleting a word behind a full line that cannot be marked
    }
    let count = text.len().min(to.len() - 1);
    to[..count].copy_from_slice(&text[..count]);
    to[count] = 0;
}

impl Line {
    fn read(&self, buffer: Buffer) -> &[u8] {
        &self.texts[buffer]
    }

    fn write(&mut self, buffer: Buffer) -> &mut [u8] {
        &mut self.texts[buffer]
    }

    fn length(&self) -> i32 {
        length(self.read(TEXT))
    }

    /// `clamp_cur_pos`
    fn cursor_in_text(&mut self) {
        self.cursor = self.cursor.clamp(0, self.length());
    }

    /// `compute_positions`
    fn mark(&mut self) {
        (self.from, self.to) = (self.cursor, self.cursor);
        if !self.never_marks {
            self.from = self.cursor.min(self.start);
            self.to = self.cursor.max(self.start);
        }
    }

    /// The first half of `on_key_press`, before the key does something
    fn press(&mut self) {
        if !self.held {
            self.key_time = 0.0;
            self.speed = 1.0;
        }
        self.moves_start = true;
        self.cursor_in_text();
        self.write(TYPED)[..2].fill(0);
        self.mark();
    }

    /// The second half of `on_key_press`
    fn pressed(&mut self, key: i32) {
        if key == L_CONTROL || key == R_CONTROL {
            self.moves_start = false;
        }
        let end = self.size as usize - 1;
        self.write(TEXT)[end] = 0;
        self.cursor_in_text();
        self.put_in();
        if self.moves_start && (self.keys & SHIFT == 0 || self.read(TYPED)[0] != 0) {
            self.start = self.cursor;
        }
        self.mark();
        self.repeat = false;
        self.repeat_time = 0.0;
    }

    /// `add_inserted_text`: what was typed takes the place of what was marked, or of the next character. It is cut
    /// off at the end of the buffer, and not put in at all if there is no room for what comes behind it.
    fn put_in(&mut self) {
        if self.read(TYPED)[0] == 0 {
            return;
        }
        let length_before = self.length();
        for c in &mut self.write(TEXT)[..length_before as usize] {
            if matches!(c, b'\n' | b'\t') {
                *c = b' ';
            }
        }
        let (from, to) = (self.from, self.to);
        let mut new = part(self.read(TEXT), 0, from);
        let marked = part(self.read(TEXT), from, to - from);
        put(self.write(UNDO), 0, &marked);

        let room = self.size - 1 - from;
        if length(self.read(TYPED)) > room {
            self.write(TYPED)[room.max(0) as usize] = 0;
        }
        let typed = part(self.read(TYPED), 0, -1);
        let rest = to + (self.overwrite && to < length_before) as i32;
        let end = from + typed.len() as i32;
        if end + length_before - rest < self.size {
            new.extend(typed);
            new.extend(part(self.read(TEXT), rest, length_before - rest));
            put(self.write(TEXT), 0, &new);
            self.cursor = end;
        }
        self.cursor_in_text();
    }

    /// `delete_selected`: what is marked, or else the character before or after the cursor
    fn delete(&mut self, back: bool) {
        self.cursor_in_text();
        let length = self.length();
        if length > 0 {
            let (mut from, mut to) = (self.from, self.to);
            if from == to {
                from -= (back && from > 0) as i32;
                to += (!back && to < length) as i32;
            }
            let deleted = part(self.read(TEXT), from, to - from);
            put(self.write(UNDO), 0, &deleted);
            let rest = part(self.read(TEXT), to, length - to);
            put(self.write(TEXT), from, &rest);
            self.cursor = from;
            self.cursor_in_text();
        }
        self.start = self.cursor;
    }

    /// `move_pos_left_word`
    fn word_left(&mut self) {
        let text = &self.read(TEXT)[..self.cursor.max(0) as usize];
        let spaces = text.iter().rev().take_while(|&&c| c == b' ').count();
        let text = &text[..text.len() - spaces];
        self.cursor = match text.last() {
            Some(&c) if ends_word(c, false) => text.len() - 1,
            _ => text.iter().rposition(|&c| ends_word(c, true)).map_or(0, |at| at + 1),
        } as i32;
    }

    /// `move_pos_right_word`. At the end of the text this goes one too far, which others put right.
    fn word_right(&mut self) {
        let text = &self.read(TEXT)[..self.length() as usize];
        let mut at = self.cursor as usize + 1;
        while at < text.len() && !ends_word(text[at], true) {
            at += 1;
        }
        while at < text.len() && text[at] == b' ' {
            at += 1;
        }
        self.cursor = at as i32;
    }

    /// `update_bufs`: the parts that are drawn. If the cursor writes over, the next character counts as marked
    /// while the cursor shows.
    fn split(&mut self, frame: u32) {
        let length = self.length();
        let to = self.to + (self.cursor_shows && self.overwrite && self.to < length) as i32;
        let parts = [
            (BEFORE_CURSOR, 0, self.cursor),
            (BEFORE_MARK, 0, self.from),
            (MARKED, self.from, to - self.from),
            (AFTER_MARK, to, length - to),
        ];
        for (buffer, from, count) in parts {
            let text = part(self.read(TEXT), from, count);
            put(self.write(buffer), 0, &text);
        }
        self.changed = true;
        self.changed_frame = frame;
    }

    /// `on_frame`: the cursor blinks, and a key that is held down repeats faster and faster.
    fn frame(&mut self, now: u32, frame: u32, repeat_after: f32) {
        let dt = now.wrapping_sub(self.last_time) as f32 * 0.001;
        let dt = if dt > 0.06666 { 0.06666 } else { dt };
        self.last_time = now;
        self.blink_time += dt;
        self.cursor_shows = !(self.blink_time > 0.3);
        if self.blink_time > 0.4 {
            self.blink_time = 0.0;
        }
        self.repeat_time += dt * self.speed;
        if self.repeat_time > repeat_after {
            self.repeat_time = 0.0;
            self.repeat = true;
            self.speed += 0.2;
        }
        self.key_time += dt;
        if self.changed_frame.wrapping_add(1) < frame {
            self.changed = false;
        }
    }

    /// The same, with the keys that are held down
    pub(crate) fn go_on(&mut self, now: u32, frame: u32, repeat_after: f32) {
        self.look_at_keys();
        self.frame(now, frame, repeat_after);
    }
    pub(crate) fn text(&self) -> &CStr {
        self.part(TEXT)
    }
    pub(crate) fn before_cursor(&self) -> &CStr {
        self.part(BEFORE_CURSOR)
    }
    /// Before the marked part, that itself, and behind it
    pub(crate) fn parts_by_mark(&self) -> [&CStr; 3] {
        [BEFORE_MARK, MARKED, AFTER_MARK].map(|which| self.part(which))
    }
    /// It blinks.
    pub(crate) fn shows_cursor(&self) -> bool {
        self.cursor_shows
    }
    fn part(&self, which: Buffer) -> &CStr {
        CStr::from_bytes_until_nul(self.read(which)).expect("every text has its 0")
    }
    /// `set_selected_mode`
    pub(crate) fn set_marks(&mut self, marks: bool) {
        self.never_marks = !marks;
    }
    /// `need_update`
    pub(crate) fn has_changed(&self) -> bool {
        self.changed
    }

    /// `set_edit`
    pub(crate) fn set(&mut self, text: &[u8], frame: u32) {
        let text = &text[..text.len().min(self.size as usize - 1)];
        put(self.write(TEXT), 0, text);
        self.cursor = text.len() as i32;
        self.start = self.cursor;
        self.speed = 1.0;
        self.split(frame);
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Undo => {
                let undo = part(self.read(UNDO), 0, -1);
                put(self.write(TYPED), 0, &undo);
                self.write(UNDO)[0] = 0;
            }
            Step::MarkAll => {
                self.start = 0;
                self.cursor = self.length();
                self.moves_start = false;
            }
            Step::Overwrite => self.overwrite = !self.overwrite,
            Step::Home => self.cursor = 0,
            Step::End => self.cursor = self.length(),
            Step::Left => self.cursor -= 1,
            Step::Right => self.cursor += 1,
            Step::WordLeft => self.word_left(),
            Step::WordRight => self.word_right(),
            Step::DeleteBack => self.delete(true),
            Step::Delete => self.delete(false),
            Step::DeleteWordBack => {
                self.word_left();
                self.mark();
                self.delete(true);
            }
            Step::DeleteWord => {
                self.word_right();
                self.mark();
                self.delete(false);
                self.keys &= !SHIFT;
            }
            Step::Copy => self.copy(),
            Step::Paste => {
                let size = self.size as u32 - 1;
                (self.world.paste)(self.write(TYPED).as_mut_ptr().cast(), size);
            }
            Step::Cut => {
                self.copy();
                self.delete(false);
            }
            Step::Layout => (self.world.next_layout)(),
            Step::Call(_) => {}
        }
    }

    /// `copy_to_clipboard`
    fn copy(&mut self) {
        if self.from < self.to {
            let mut marked = part(self.read(TEXT), self.from, self.to - self.from);
            marked.push(0);
            (self.world.copy)(marked.as_ptr().cast());
            self.moves_start = false;
        }
    }

    /// `update_key_states`
    fn look_at_keys(&mut self) {
        self.keys = 0;
        for (bit, key) in HELD.into_iter().enumerate() {
            self.keys |= ((self.world.is_down)(key) as u32) << bit;
        }
        if (self.world.lock)(true) {
            self.keys |= CAPS_LOCK;
        }
        if (self.world.lock)(false) {
            self.keys |= NUM_LOCK;
        }
    }

    /// `m_actions[dik]->on_key_press`
    fn act(&mut self, key: usize) -> Option<u32> {
        let numbers_off = (self.world.lock)(false);
        // Nothing in here gives a key something else to do
        let action = self.actions[key].take();
        let mut at = action.as_deref();
        let mut call = None;
        while let Some(action) = at.take() {
            match action {
                Action::Does { with, otherwise, .. } if !does(key as u32, *with, self.keys, numbers_off) => {
                    at = otherwise.as_deref();
                }
                Action::Does { step: Step::Call(number), .. } => call = Some(*number),
                Action::Does { step, .. } => self.step(*step),
                Action::Types { layout: true, .. } => {
                    let mut text = [0u8; 16];
                    if (self.world.text)(key as i32, self.keys, text.as_mut_ptr().cast(), 16) {
                        let text = part(&text, 0, -1);
                        put(self.write(TYPED), 0, &text);
                    }
                }
                Action::Types { character, other, .. } => {
                    let shifted = (self.keys & SHIFT != 0) != (self.keys & CAPS_LOCK != 0);
                    self.write(TYPED)[0] = if shifted { *other } else { *character };
                }
                Action::Holds { bit, otherwise } => {
                    self.keys |= bit;
                    at = otherwise.as_deref();
                }
            }
        }
        self.actions[key] = action;
        call
    }

    /// The first half of `on_key_press`. If the key does something of whoever has the line, that is to come before the
    /// second half; it may change the line.
    pub(crate) fn press_key(&mut self, key: i32) -> Press {
        if !(0..KEYS as i32).contains(&key) {
            return Press::NoKey;
        }
        self.press();
        self.act(key as usize).map_or(Press::Nothing, Press::Call)
    }

    /// The second half
    pub(crate) fn key_done(&mut self, key: i32, frame: u32) {
        self.pressed(key);
        self.look_at_keys();
        self.split(frame);
    }

    /// `on_key_hold`: whether a key that is held down is pressed again
    pub(crate) fn hold(&mut self, key: i32, frame: u32, repeat_after: f32) -> bool {
        self.look_at_keys();
        self.split(frame);
        key != TAB && !HELD.contains(&key) && self.repeat && self.key_time > 5.0 * repeat_after
    }

    /// Before the key is pressed again. That leaves the time since the last repeat alone, which is returned.
    pub(crate) fn begin_again(&mut self) -> f32 {
        self.held = true;
        self.repeat_time
    }
    pub(crate) fn end_again(&mut self, repeat_time: f32) {
        (self.held, self.repeat_time) = (false, repeat_time);
    }

    /// `on_key_release`
    pub(crate) fn release(&mut self, frame: u32) {
        self.speed = 1.0;
        self.repeat_time = 0.0;
        self.key_time = 0.0;
        self.look_at_keys();
        self.split(frame);
    }

    pub(crate) fn new(world: World) -> Self {
        Self {
            world,
            texts: Default::default(),
            actions: [const { None }; KEYS],
            size: 0,
            cursor: 0,
            start: 0,
            from: 0,
            to: 0,
            speed: 1.0,
            blink_time: 0.0,
            repeat_time: 0.0,
            key_time: 0.0,
            last_time: 0,
            changed_frame: 0,
            keys: 0,
            held: false,
            overwrite: false,
            repeat: false,
            moves_start: false,
            cursor_shows: false,
            changed: false,
            never_marks: false,
        }
    }

    /// `clear_states`
    pub(crate) fn clear(&mut self) {
        let world = self.world;
        let (texts, actions, size) = (std::mem::take(&mut self.texts), std::mem::replace(&mut self.actions, [const { None }; KEYS]), self.size);
        *self = Self { texts, actions, size, ..Self::new(world) };
        for text in &mut self.texts {
            text[0] = 0;
        }
        self.write(TYPED)[1] = 0;
        self.look_at_keys();
    }

    /// `init`. The texts keep their places in memory if the size stays.
    pub(crate) fn begin(&mut self, size: u32, mode: Mode) {
        self.size = (size as i32).clamp(8, 4096);
        for text in &mut self.texts {
            text.clear();
            text.resize(self.size as usize, 0);
        }
        self.actions = [const { None }; KEYS];
        self.clear();
        self.usual_keys(mode);
    }

    /// What was there before is for when none of the keys is held down
    fn give(&mut self, key: usize, with: u32, step: Step) {
        let otherwise = self.actions[key].take();
        self.actions[key] = Some(Box::new(Action::Does { with, step, otherwise }));
    }

    /// With one of the keys `with` held down, `key` does the thing with this number.
    pub(crate) fn give_call(&mut self, key: u32, with: u32, number: u32) {
        if (key as usize) < KEYS {
            self.give(key as usize, with, Step::Call(number))
        }
    }

    fn types(&mut self, key: usize, character: u8, other: u8, layout: bool) {
        self.actions[key] = Some(Box::new(Action::Types { character, other, layout }));
    }

    fn usual_keys(&mut self, mode: Mode) {
        use key::*;
        const MOVES: [(usize, u32, Step); 6] = [
            (HOME, 0, Step::Home),
            (END, 0, Step::End),
            (LEFT, 0, Step::Left),
            (RIGHT, 0, Step::Right),
            (LEFT, CTRL, Step::WordLeft),
            (RIGHT, CTRL, Step::WordRight),
        ];
        // While Num Lock is off the numbers on the right move the cursor
        const NUMBERS: [(usize, u32, Step); 6] = [
            (NUMPAD7, NUM_LOCK, Step::Home),
            (NUMPAD1, NUM_LOCK, Step::End),
            (NUMPAD4, NUM_LOCK, Step::Left),
            (NUMPAD6, NUM_LOCK, Step::Right),
            (NUMPAD4, NUM_LOCK | CTRL, Step::WordLeft),
            (NUMPAD6, NUM_LOCK | CTRL, Step::WordRight),
        ];
        const READING: [(usize, u32, Step); 3] = [(A, CTRL, Step::MarkAll), (C, CTRL, Step::Copy), (INSERT, CTRL, Step::Copy)];
        const WRITING: [(usize, u32, Step); 15] = [
            (INSERT, 0, Step::Overwrite),
            (A, CTRL, Step::MarkAll),
            (Z, CTRL, Step::Undo),
            (C, CTRL, Step::Copy),
            (V, CTRL, Step::Paste),
            (X, CTRL, Step::Cut),
            (INSERT, CTRL, Step::Copy),
            (INSERT, SHIFT, Step::Paste),
            (DELETE, SHIFT, Step::Cut),
            (BACK, 0, Step::DeleteBack),
            (DELETE, 0, Step::Delete),
            (BACK, CTRL, Step::DeleteWordBack),
            (DELETE, CTRL, Step::DeleteWord),
            (L_SHIFT as usize, CTRL, Step::Layout),
            (L_SHIFT as usize, ALT, Step::Layout),
        ];
        let own: &[_] = if mode == Mode::ReadOnly { &READING } else { &WRITING };
        if mode != Mode::ReadOnly {
            self.characters(mode);
        }
        for &(key, with, step) in own.iter().chain(&MOVES).chain(&NUMBERS) {
            self.give(key, with, step);
        }
        let held = HELD.into_iter().enumerate().map(|(bit, key)| (1 << bit, key as usize));
        for (bit, key) in held.chain([(NUM_LOCK, NUM_LOCK_KEY)]) {
            let otherwise = self.actions[key].take();
            self.actions[key] = Some(Box::new(Action::Holds { bit, otherwise }));
        }
    }

    /// `assign_char_pairs`
    fn characters(&mut self, mode: Mode) {
        use key::*;
        const DIGITS: &[u8; 10] = b"1234567890"; // from DIK_1
        for (key, digit) in [NUMPAD0, NUMPAD1, NUMPAD2, NUMPAD3, NUMPAD4, NUMPAD5, NUMPAD6, NUMPAD7, NUMPAD8, NUMPAD9].into_iter().zip(b'0'..) {
            self.types(key, digit, digit, false);
        }
        self.types(NUMPAD_MINUS, b'-', b'-', false);
        self.types(NUMPAD_PLUS, b'+', b'+', false);
        if mode == Mode::Text {
            for ((key, digit), other) in (DIGIT_1..).zip(*DIGITS).zip(*b"!@#$%^&*()") {
                self.types(key, digit, other, true);
            }
        } else {
            for (key, digit) in (DIGIT_1..).zip(*DIGITS) {
                self.types(key, digit, digit, false);
            }
        }
        if mode == Mode::Numbers {
            self.types(MINUS, b'-', b'-', false);
            self.types(EQUALS, b'+', b'+', false);
            return;
        }
        if mode == Mode::Text {
            for (key, character, other) in [
                (BACKSLASH, b'\\', b'|'),
                (L_BRACKET, b'[', b'{'),
                (R_BRACKET, b']', b'}'),
                (APOSTROPHE, b'\'', b'"'),
                (COMMA, b',', b'<'),
                (PERIOD, b'.', b'>'),
                (EQUALS, b'=', b'+'),
                (SEMICOLON, b';', b':'),
                (SLASH, b'/', b'?'),
            ] {
                self.types(key, character, other, true);
            }
            self.types(NUMPAD_STAR, b'*', b'*', false);
            self.types(NUMPAD_SLASH, b'/', b'/', false);
        }
        self.types(NUMPAD_PERIOD, b'.', b'.', false);
        self.types(MINUS, b'-', b'_', true);
        self.types(SPACE, b' ', b' ', false);
        self.types(GRAVE, b'`', b'~', true);
        for (first, letters) in [(Q, &b"qwertyuiop"[..]), (A, b"asdfghjkl"), (Z, b"zxcvbnm")] {
            for (key, &letter) in (first..).zip(letters) {
                self.types(key, letter, letter.to_ascii_uppercase(), true);
            }
        }
    }
}

/// `init_mode`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Text,
    Numbers,
    ReadOnly,
    /// Without the characters that no file name may have
    FileName,
}

/// `DIK_…`
mod key {
    pub const DIGIT_1: usize = 0x02;
    pub const MINUS: usize = 0x0c;
    pub const EQUALS: usize = 0x0d;
    pub const BACK: usize = 0x0e;
    pub const Q: usize = 0x10;
    pub const L_BRACKET: usize = 0x1a;
    pub const R_BRACKET: usize = 0x1b;
    pub const A: usize = 0x1e;
    pub const SEMICOLON: usize = 0x27;
    pub const APOSTROPHE: usize = 0x28;
    pub const GRAVE: usize = 0x29;
    pub const BACKSLASH: usize = 0x2b;
    pub const Z: usize = 0x2c;
    pub const X: usize = 0x2d;
    pub const C: usize = 0x2e;
    pub const V: usize = 0x2f;
    pub const COMMA: usize = 0x33;
    pub const PERIOD: usize = 0x34;
    pub const SLASH: usize = 0x35;
    pub const NUMPAD_STAR: usize = 0x37;
    pub const SPACE: usize = 0x39;
    pub const NUM_LOCK_KEY: usize = 0x45;
    pub const NUMPAD7: usize = 0x47;
    pub const NUMPAD8: usize = 0x48;
    pub const NUMPAD9: usize = 0x49;
    pub const NUMPAD_MINUS: usize = 0x4a;
    pub const NUMPAD4: usize = 0x4b;
    pub const NUMPAD5: usize = 0x4c;
    pub const NUMPAD6: usize = 0x4d;
    pub const NUMPAD_PLUS: usize = 0x4e;
    pub const NUMPAD1: usize = 0x4f;
    pub const NUMPAD2: usize = 0x50;
    pub const NUMPAD3: usize = 0x51;
    pub const NUMPAD0: usize = 0x52;
    pub const NUMPAD_PERIOD: usize = 0x53;
    pub const NUMPAD_SLASH: usize = 0xb5;
    pub const HOME: usize = 0xc7;
    pub const LEFT: usize = 0xcb;
    pub const RIGHT: usize = 0xcd;
    pub const END: usize = 0xcf;
    pub const INSERT: usize = 0xd2;
    pub const DELETE: usize = 0xd3;
}

/// `callback_base::on_key_press`: whether a key does what it does with the keys `with` held down, or else what it
/// does without. The numbers on the right of the keyboard only move the cursor while Num Lock is off (`numbers_off`).
fn does(key: u32, with: u32, held: u32, numbers_off: bool) -> bool {
    let holds = |keys| held & keys != 0;
    if with != 0 && !holds(with) {
        return false;
    }
    if !matches!(key, 0x47..=0x49 | 0x4b..=0x4d | 0x4f..=0x52) {
        return true;
    }
    const WITH_CTRL: u32 = NUM_LOCK | CTRL;
    const WITH_ALT: u32 = NUM_LOCK | ALT;
    numbers_off
        && match with {
            NUM_LOCK => !holds(CTRL) && !holds(ALT),
            WITH_CTRL => holds(CTRL),
            WITH_ALT => holds(ALT),
            _ => false,
        }
}

// ---- for test programs, which compare the line with that of C++ ----

#[cfg(test)]
mod tests {
    use super::*;

    const WORLD: World = {
        extern "C" fn is_down(_: i32) -> bool {
            false
        }
        extern "C" fn lock(_: bool) -> bool {
            false
        }
        extern "C" fn text(_: i32, _: u32, _: *mut c_char, _: i32) -> bool {
            false
        }
        extern "C" fn copy(_: *const c_char) {}
        extern "C" fn paste(_: *mut c_char, _: u32) {}
        extern "C" fn next_layout() {}
        World { is_down, lock, text, copy, paste, next_layout }
    };

    fn line(text: &str) -> Line {
        let mut line = Line::new(WORLD);
        line.begin(16, Mode::Text);
        line.set(text.as_bytes(), 0);
        line
    }

    impl Line {
        fn does(&mut self, step: Step) -> &mut Self {
            self.press();
            self.step(step);
            self.pressed(0);
            self
        }
        fn typing(&mut self, text: &str) -> &mut Self {
            self.press();
            put(self.write(TYPED), 0, text.as_bytes());
            self.pressed(0);
            self
        }
        fn is(&self, text: &str, cursor: i32) {
            let now = part(self.read(TEXT), 0, -1);
            assert_eq!((String::from_utf8(now).unwrap().as_str(), self.cursor), (text, cursor));
        }
    }

    #[test]
    fn typing_and_undo() {
        let mut l = line("abc");
        l.does(Step::Left).typing("X").is("abXc", 3);
        l.does(Step::DeleteBack).is("abc", 2);
        l.does(Step::Undo).is("abXc", 3);
        l.does(Step::Overwrite).typing("Y").is("abXY", 4);
        l.does(Step::Overwrite).does(Step::Home).typing("0123456789ab").is("abXY", 0); // no room
        l.does(Step::End).typing("0123456789ab").is("abXY0123456789a", 15); // but the end is cut off
    }

    #[test]
    fn words() {
        let mut l = line("run  far_away");
        l.does(Step::WordLeft).is("run  far_away", 9);
        l.does(Step::WordLeft).is("run  far_away", 8);
        l.does(Step::WordLeft).is("run  far_away", 5);
        l.does(Step::WordLeft).is("run  far_away", 0);
        l.does(Step::WordLeft).is("run  far_away", 0);
        l.does(Step::WordRight).is("run  far_away", 5);
        l.does(Step::DeleteWord).is("run  _away", 5);
        l.does(Step::DeleteWordBack).is("_away", 0);
    }

    #[test]
    fn marking() {
        let mut l = line("one two");
        l.keys = SHIFT;
        l.does(Step::WordLeft).typing("2").is("one 2", 5);
        l.keys = 0;
        l.does(Step::MarkAll);
        assert_eq!((l.from, l.to), (0, 5));
        l.does(Step::Delete).is("", 0);
        l.does(Step::Undo).is("one 2", 5);
    }

    #[test]
    fn numbers_move_the_cursor_without_num_lock() {
        assert!(does(0x47, NUM_LOCK, NUM_LOCK, true));
        assert!(!does(0x47, NUM_LOCK, NUM_LOCK | 4, true));
        assert!(does(0x4b, NUM_LOCK | CTRL, NUM_LOCK | 4, true));
        assert!(!does(0x4b, NUM_LOCK | CTRL, NUM_LOCK, true));
        assert!(!does(0x47, NUM_LOCK, NUM_LOCK, false));
        assert!(does(0x1e, CTRL, 8, false) && !does(0x1e, CTRL, 1, false) && does(0x1e, 0, 1, false));
    }

    #[test]
    fn what_a_key_was_given_last_comes_first() {
        let mut l = line("");
        l.give(key::A, 0, Step::Call(7));
        assert!(matches!(l.press_key(key::A as i32), Press::Call(7)));
        l.begin(16, Mode::Numbers);
        assert!(matches!(l.press_key(key::DIGIT_1 as i32), Press::Nothing));
        l.key_done(key::DIGIT_1 as i32, 0);
        l.is("1", 1);
        assert!(l.actions[key::A].is_some() && l.actions[key::Q].is_none());
    }

    #[test]
    fn held_keys_repeat_faster() {
        let mut l = line("");
        for now in 1..4 {
            l.frame(now * 60, now, 0.15);
        }
        assert!(l.repeat && l.speed == 1.2 && l.repeat_time == 0.0);
        assert!(!l.changed);
    }
}
