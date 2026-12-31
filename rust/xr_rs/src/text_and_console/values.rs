//! What a console command takes and tells: its value as a text, for the player, scripts and the file of settings.

use super::console::{self, Tell};
use super::settings::{self, Choice, Command, Takes, Tips};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null;

/// `TStatus`: what a value has room for
pub(super) const STATUS: usize = 256;

/// What a command with a value of its own stands for: `XrRsConsoleValue` in C++. Which pointers count
/// depends on the kind.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Value {
    kind: Kind,
    /// How many numbers, or the size of a text
    count: u32,
    value: *mut c_void,
    min: *const c_void,
    max: *const c_void,
    /// Of a switch
    mask: u64,
    choices: *const Choice,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Switch = 0,
    Choice = 2,
    Floats = 3,
    Ints = 4,
    Text = 5,
    Color = 6,
}

unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    unsafe { CStr::from_ptr(s) }.to_bytes()
}

/// The words of a list, which may be missing
unsafe fn words<'a>(first: *const Choice) -> impl Iterator<Item = (&'a [u8], i32)> {
    let mut at = first;
    std::iter::from_fn(move || unsafe {
        let choice = at.as_ref().filter(|c| !c.name.is_null())?;
        at = at.add(1);
        Some((text(choice.name), choice.id))
    })
}

const COLOR_MOST: [i32; 4] = [255; 4];

fn rgba(color: u32) -> [i32; 4] {
    let [b, g, r, a] = color.to_le_bytes();
    [r, g, b, a].map(i32::from)
}

impl Value {
    /// None: the command has none. The limits are those in `c`.
    pub fn of(c: &'static Command) -> Option<Self> {
        let all = Value { kind: Kind::Switch, count: 1, value: c.value, min: null(), max: null(), mask: 0, choices: null() };
        fn limits<T, const N: usize>(all: Value, kind: Kind, min: &'static [T; N], max: &'static [T; N]) -> Value {
            Value { kind, count: N as u32, min: min.as_ptr().cast(), max: max.as_ptr().cast(), ..all }
        }
        Some(match &c.takes {
            Takes::Nothing => return None,
            Takes::Float(min, max) => limits(all, Kind::Floats, min, max),
            Takes::Three(min, max) => limits(all, Kind::Floats, min, max),
            Takes::Four(min, max) => limits(all, Kind::Floats, min, max),
            Takes::Int(min, max) => limits(all, Kind::Ints, min, max),
            Takes::Switch(bits) => Value { mask: (*bits).into(), ..all },
            Takes::Choice(list) => Value { kind: Kind::Choice, choices: list.as_ptr(), ..all },
            Takes::Found(list) => Value { kind: Kind::Choice, choices: list(), ..all },
            Takes::Color => Value { kind: Kind::Color, ..all },
            Takes::Text(size) => Value { kind: Kind::Text, count: *size, ..all },
        })
    }

    /// With only those choices that can be had: what menus and suggestions show
    pub fn shown(c: &'static Command) -> Option<Self> {
        let all = Self::of(c)?;
        Some(Value { choices: c.list.map_or(all.choices, |usable| usable()), ..all })
    }

    /// If it is one number: that, the least and the most that it can be
    unsafe fn one<T: Copy>(&self, kind: Kind) -> Option<[T; 3]> {
        let read = |from: *const c_void| unsafe { from.cast::<T>().read_unaligned() };
        (self.kind == kind && self.count == 1).then(|| [self.value.cast_const(), self.min, self.max].map(read))
    }
    pub unsafe fn float(&self) -> Option<[f32; 3]> {
        unsafe { self.one(Kind::Floats) }
    }
    pub unsafe fn int(&self) -> Option<[i32; 3]> {
        unsafe { self.one(Kind::Ints) }
    }
    pub unsafe fn switch(&self) -> Option<bool> {
        (self.kind == Kind::Switch).then(|| unsafe { u64::from(self.value.cast::<u32>().read_unaligned()) & self.mask != 0 })
    }
    /// The three numbers themselves, if it has so many
    pub fn three(&self) -> Option<*mut f32> {
        (self.kind == Kind::Floats && self.count == 3).then(|| self.value.cast())
    }
    pub fn list(&self) -> Option<*const Choice> {
        (self.kind == Kind::Choice).then_some(self.choices)
    }
    /// The words that it can be, if it is a choice
    pub unsafe fn choices(&self) -> impl Iterator<Item = &[u8]> {
        let list = if self.kind == Kind::Choice { self.choices } else { null() };
        unsafe { words(list) }.map(|(word, _)| word)
    }
}

impl Value {
    /// The same with their numbers. None: it is no choice.
    pub unsafe fn words(&self) -> Option<Vec<(CString, i32)>> {
        let list = (self.kind == Kind::Choice && !self.choices.is_null()).then_some(self.choices)?;
        Some(unsafe { words(list) }.map(|(word, id)| (CString::new(word).unwrap_or_default(), id)).collect())
    }
}

/// Writes the value if there is one.
unsafe fn give<T>(value: Option<T>, to: *mut c_void) -> bool {
    let is_some = value.is_some();
    if let Some(v) = value {
        unsafe { to.cast::<T>().write_unaligned(v) };
    }
    is_some
}

impl Command {
    /// What it stands for now
    unsafe fn now<T: Copy>(&self) -> T {
        unsafe { self.value.cast::<T>().read_unaligned() }
    }

    /// Gives it a value. If it does not take it, the log says what it takes, and nothing changes.
    pub fn set(&'static self, args: &[u8]) {
        if !self.takes(args) {
            self.refuse();
        }
    }

    /// The same without a word, but false
    pub fn takes(&'static self, args: &[u8]) -> bool {
        // SAFETY: the tables pair each value with what fits it.
        unsafe {
            let word = |list| words(list).find(|(word, _)| word.eq_ignore_ascii_case(args)).map(|(_, id)| id);
            match &self.takes {
                Takes::Nothing => false,
                Takes::Float([min], [max]) => give(console::read_float(args, *min, *max), self.value),
                Takes::Three(min, max) => give(console::read_floats(args, min, max), self.value),
                Takes::Four(min, max) => give(console::read_floats(args, min, max), self.value),
                Takes::Int([min], [max]) => give(console::read_int(args, *min, *max), self.value),
                Takes::Switch(bits) => {
                    let flags: u32 = self.now();
                    give(console::read_switch(args).map(|on| if on { flags | bits } else { flags & !bits }), self.value)
                }
                Takes::Choice(list) => give(word(list.as_ptr()), self.value),
                Takes::Found(list) => give(word(list()), self.value),
                Takes::Color => {
                    let color = console::read_ints(args, &[0; 4], &COLOR_MOST).map(|[r, g, b, a]| u32::from_le_bytes([b, g, r, a].map(|v| v as u8)));
                    give(color, self.value)
                }
                Takes::Text(size) => {
                    let new = console::read_text(args, *size as usize);
                    let to: *mut u8 = self.value.cast();
                    to.copy_from_nonoverlapping(new.as_ptr(), new.len());
                    *to.add(new.len()) = 0;
                    true
                }
            }
        }
    }

    /// `InvalidSyntax`
    pub fn refuse(&'static self) {
        settings::say([b"~ Invalid syntax in call to '", self.name.to_bytes(), b"'"].concat());
        settings::say([b"~ Valid arguments: ", &self.tell(Tell::Range)[..]].concat());
    }

    pub fn tell(&'static self, what: Tell) -> Vec<u8> {
        if let (Tell::Range, Some(about)) = (what, self.about) {
            return about.into();
        }
        if let (Tell::Value, Some(text)) = (what, self.text) {
            return text();
        }
        // SAFETY: as in `takes`
        unsafe {
            let choice = |list: *const Choice| {
                let word = match self.text {
                    Some(text) => Some(text()).filter(|now| words(list).any(|(word, _)| word == now)),
                    None => words(list).find(|(_, id)| *id == self.now()).map(|(word, _)| word.to_vec()),
                };
                match what {
                    Tell::Value => word.unwrap_or(b"?".into()),
                    Tell::Range => words(list).map(|(word, _)| word).collect::<Vec<_>>().join(&b'/'),
                    Tell::Tip => [&word.unwrap_or(b"---".into())[..], b" (current)"].concat(),
                }
            };
            match &self.takes {
                Takes::Nothing if what == Tell::Range => b"(no arguments)".into(),
                Takes::Nothing => vec![],
                Takes::Float([min], [max]) => console::tell_float(what, self.now(), *min, *max).into(),
                Takes::Three(min, max) => console::tell_floats(what, &self.now::<[f32; 3]>(), min, max).into(),
                Takes::Four(min, max) => console::tell_floats(what, &self.now::<[f32; 4]>(), min, max).into(),
                Takes::Int([min], [max]) => console::tell_int(what, self.now(), *min, *max).into(),
                Takes::Switch(bits) => {
                    let now = if self.now::<u32>() & bits != 0 { "on" } else { "off" };
                    match what {
                        Tell::Value => now.into(),
                        Tell::Range => "'on/off' or '1/0'".into(),
                        Tell::Tip => format!("{now} (current) [on/off]").into(),
                    }
                }
                Takes::Choice(_) | Takes::Found(_) => {
                    let value = if what == Tell::Tip { Value::shown(self) } else { Value::of(self) };
                    choice(value.map_or(null(), |v| v.choices))
                }
                Takes::Color => console::tell_ints(what, &rgba(self.now()), &[0; 4], &COLOR_MOST).into(),
                Takes::Text(size) if what == Tell::Range => format!("string with up to {size} characters").into(),
                Takes::Text(_) => text(self.value.cast()).into(),
            }
        }
    }

    /// `fill_tips`. `lately`: what the player gave it, the newest first
    pub(super) fn suggest(&'static self, two_spaces: bool, lately: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        if let Some(tips) = self.tips {
            let Tips(mut all, and_lately) = tips(two_spaces);
            all.extend(lately.into_iter().filter(|_| and_lately));
            return all;
        }
        let mut tip = self.tell(Tell::Tip);
        if !matches!(self.takes, Takes::Text(_)) {
            tip.truncate(STATUS - 1);
        }
        let more = match self.takes {
            Takes::Nothing => return lately,
            Takes::Switch(_) => vec![],
            Takes::Choice(_) | Takes::Found(_) => {
                let list = Value::shown(self).map_or(null(), |v| v.choices);
                unsafe { words(list) }.map(|(word, _)| word.to_vec()).collect()
            }
            _ => lately,
        };
        std::iter::once(tip).chain(more).collect()
    }
}
