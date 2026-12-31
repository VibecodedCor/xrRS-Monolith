//! Main menu and options: bars and spins that change a value, keys that are bound anew, message boxes, and
//! the list of saved games. From `ui/UITrackBar.cpp`, `ui/UICustomSpin.cpp`, `ui/UISpinNum.cpp`,
//! `ui/UISpinText.cpp`, `ui/UIEditKeyBind.cpp`, `ui/UIMessageBox.cpp`, `fs_registrator_script.cpp`
//! and `MainMenu.cpp`. Rows of tabs are in [`super::tabs`].
//!
//! Only numbers and short texts: the C++ has the windows, the console and the files. Which keys and actions
//! there are is in [`crate::key_bindings`].

use super::pda::Text;
use crate::math::scalar::{clamp, clamp_i, i_floor, similar};
use crate::math::{crt, EPS};

// ---- values ----

/// A number with its limits, as the C++ keeps it: either all floats or all integers, in the same places
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Value {
    pub is_float: u32,
    pub now: u32,
    pub most: u32,
    pub least: u32,
    pub step: u32,
}

impl Value {
    fn as_float(bits: u32) -> f32 {
        f32::from_bits(bits)
    }
    fn number(&self, bits: u32) -> f32 {
        if self.is_float != 0 {
            f32::from_bits(bits)
        } else {
            bits as i32 as f32
        }
    }
    fn limited(&self, now: u32) -> u32 {
        if self.is_float != 0 {
            clamp(Self::as_float(now), Self::as_float(self.least), Self::as_float(self.most)).to_bits()
        } else {
            clamp_i(now as i32, self.least as i32, self.most as i32) as u32
        }
    }
    fn plus(&self, step: u32) -> u32 {
        if self.is_float != 0 {
            (Self::as_float(self.now) + Self::as_float(step)).to_bits()
        } else {
            self.now.wrapping_add(step)
        }
    }
    fn minus(&self, step: u32) -> u32 {
        if self.is_float != 0 {
            (Self::as_float(self.now) - Self::as_float(step)).to_bits()
        } else {
            self.now.wrapping_sub(step)
        }
    }
}

/// Whether an option has another value than before
pub fn is_changed(is_float: bool, a: u32, b: u32) -> bool {
    if is_float {
        !similar(f32::from_bits(a), f32::from_bits(b), EPS)
    } else {
        a != b
    }
}

// ---- the bar with a slider ----

/// The mouse wheel. Up makes the value smaller, unless the bar is inverted.
pub fn bar_wheel(v: &Value, is_inverted: bool, is_up: bool) -> u32 {
    let step = match (is_inverted, v.is_float != 0) {
        (false, _) => v.step,
        (true, true) => (-f32::from_bits(v.step)).to_bits(),
        (true, false) => v.step.wrapping_neg(),
    };
    v.limited(if is_up { v.minus(step) } else { v.plus(step) })
}

/// The value for a mouse at `x`, in whole steps from the least one
pub fn bar_value(v: &Value, is_inverted: bool, x: f32, slider: f32, width: f32) -> u32 {
    let mut x = if is_inverted { width - x } else { x };
    if x < slider / 2.0 {
        x = slider / 2.0;
    } else if x > width - slider / 2.0 {
        x = width - slider / 2.0;
    }
    let (most, least, step) = (v.number(v.most), v.number(v.least), v.number(v.step));
    let from_least = (most - least) * (x - slider / 2.0) / (width - slider) + least - least;
    let mut in_steps = step * i_floor(from_least / step) as f32;
    if from_least - in_steps > step / 2.0 {
        in_steps += step;
    }
    let value = clamp(least + in_steps, least, most);
    if v.is_float != 0 {
        value.to_bits()
    } else {
        i_floor(value) as u32
    }
}

/// Where the slider is
pub fn bar_slider(v: &Value, is_inverted: bool, slider: f32, width: f32) -> f32 {
    let room = width - slider;
    let (now, most, least) = (v.number(v.now), v.number(v.most), v.number(v.least));
    let x = (now - least) * room / (most - least);
    if is_inverted {
        room - x
    } else {
        x
    }
}

/// The value in the middle, which is the default one
pub fn bar_middle(v: &Value) -> u32 {
    if v.is_float != 0 {
        let (most, least) = (f32::from_bits(v.most), f32::from_bits(v.least));
        (least + (most - least) / 2.0).to_bits()
    } else {
        let (most, least) = (v.most as i32, v.least as i32);
        least.wrapping_add(i_floor(most.wrapping_sub(least) as f32 / 2.0)) as u32
    }
}

/// The value after its limits have changed, if it has to change too. The C++ also looks at floats as if they
/// were integers here, which only goes wrong for negative ones.
pub fn bar_fit(v: &Value) -> Option<u32> {
    let now = v.now as i32;
    (now < v.least as i32 || now > v.most as i32).then(|| v.limited(v.now))
}

// ---- values with two buttons ----

/// Whether the buttons up and down can be pressed
pub fn spin_can(v: &Value) -> [bool; 2] {
    if v.is_float != 0 {
        let (now, most, least, step) = (f32::from_bits(v.now), f32::from_bits(v.most), f32::from_bits(v.least), f32::from_bits(v.step));
        [now + step <= most, now - step > least || similar(now - step, least, EPS)]
    } else {
        [v.plus(v.step) as i32 <= v.most as i32, v.minus(v.step) as i32 >= v.least as i32]
    }
}

/// The value after a press. Integers only go where [`spin_can`] says so, floats go to the limit.
pub fn spin(v: &Value, is_up: bool) -> u32 {
    let next = if is_up { v.plus(v.step) } else { v.minus(v.step) };
    if v.is_float != 0 {
        v.limited(next)
    } else if spin_can(v)[usize::from(!is_up)] {
        next
    } else {
        v.now
    }
}

/// A button that is held
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Hold {
    pub last: u32,
    /// Until the next steps
    pub delay: u32,
    /// Grows, and with it the steps at a time
    pub force: u32,
}

/// How many steps a held button makes now: more often and more at a time the longer it is held
pub fn hold(hold: &mut Hold, now: u32, is_held: bool) -> u32 {
    if !is_held {
        *hold = Hold { last: 0, delay: 500, force: 0 };
        return 0;
    }
    if hold.last >= now.wrapping_sub(hold.delay) {
        return 0;
    }
    hold.last = now;
    let mut rest = hold.force as f32;
    let step = crt::powf(rest, 0.7);
    let mut steps = 0;
    while rest > 0.0 {
        steps += 1;
        rest -= step;
    }
    hold.force = hold.force.wrapping_add(50);
    if hold.delay > 50 {
        hold.delay -= 50;
    }
    steps
}

// ---- keys ----

/// What a line with a key tells the others: "action=key"
pub fn key_message(action: &[u8], key: &[u8]) -> Text<64> {
    let mut text = Text::new();
    text.text(action).text(b"=").text(key);
    text
}

/// The action that has just got the key `mine` of `my_action`, from such a message
pub fn key_taken_by<'a>(message: &'a [u8], my_action: &[u8], mine: &[u8]) -> Option<&'a [u8]> {
    let at = message.iter().position(|&c| c == b'=')?;
    let (action, key) = (&message[..at], &message[at + 1..]);
    (key == mine && action != my_action).then_some(action)
}

/// The console command that binds a key, or without one takes it away. An action can have two keys.
pub fn key_command(action: &[u8], key: Option<&[u8]>, is_second: bool) -> Text<256> {
    let mut text = Text::new();
    if key.is_none() {
        text.text(b"un");
    }
    text.text(if is_second { b"bind_sec " } else { b"bind " }).text(action);
    if let Some(key) = key {
        text.text(b" ").text(key);
    }
    text
}

// ---- lists of files, which is how the menu lists saved games ----

/// What the scripts know of a file
#[derive(Clone, Copy)]
pub struct File<'a> {
    pub name: &'a [u8],
    pub size: u32,
    pub written: u32,
}

/// Sorts the places of files. `by` is one of the `eSortBy` of `FS_file_list_ex`; with any other they stay as
/// they are. Equal ones stay in their order.
pub fn sort_files(files: &[File], by: u32, order: &mut [u32]) {
    for (place, i) in order.iter_mut().zip(0..) {
        *place = i;
    }
    let compare = |a: &File, b: &File| match by / 2 {
        0 => a.name.cmp(b.name),
        1 => a.size.cmp(&b.size),
        _ => a.written.cmp(&b.written),
    };
    let file = |&i: &u32| &files[i as usize];
    match by {
        0 | 2 | 4 => order.sort_by(|a, b| compare(file(a), file(b))),
        1 | 3 | 5 => order.sort_by(|a, b| compare(file(b), file(a))),
        _ => {}
    }
}

/// "24/12/2026 09:05"; the month counts from 0 and the year from 1900, as in C
pub fn file_date(day: i32, month: i32, year: i32, hour: i32, minute: i32) -> Text<32> {
    let mut text = Text::new();
    text.number(day, 2).text(b"/").number(month.wrapping_add(1), 2).text(b"/");
    let year = year.wrapping_add(1900);
    if (0..1000).contains(&year) {
        for limit in [10, 100, 1000] {
            if year < limit {
                text.text(b" ");
            }
        }
    }
    text.number(year, 1).text(b" ").number(hour, 2).text(b":").number(minute, 2);
    text
}

/// Whether the menu is the one for wide screens
pub fn is_wide(width: u32, height: u32) -> bool {
    width as f32 / height as f32 > 1024.0f32 / 768.0f32 + 0.01f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(now: i32, least: i32, most: i32, step: i32) -> Value {
        Value { is_float: 0, now: now as u32, most: most as u32, least: least as u32, step: step as u32 }
    }
    fn float(now: f32, least: f32, most: f32, step: f32) -> Value {
        Value { is_float: 1, now: now.to_bits(), most: most.to_bits(), least: least.to_bits(), step: step.to_bits() }
    }

    #[test]
    fn bars() {
        assert_eq!(bar_wheel(&whole(5, 0, 10, 2), false, true), 3);
        assert_eq!(bar_wheel(&whole(5, 0, 10, 2), true, true), 7);
        assert_eq!(bar_wheel(&whole(9, 0, 10, 2), false, false), 10);
        assert_eq!(bar_wheel(&float(0.5, 0.0, 1.0, 0.25), true, false), 0.25f32.to_bits());
        assert_eq!(bar_value(&whole(0, 0, 10, 1), false, 60.0, 20.0, 120.0), 5);
        assert_eq!(bar_value(&whole(0, 0, 10, 1), true, -50.0, 20.0, 120.0), 10);
        assert_eq!(bar_value(&float(0.0, 0.0, 1.0, 0.5), false, 40.0, 20.0, 120.0), 0.5f32.to_bits());
        assert_eq!(bar_slider(&whole(5, 0, 10, 1), false, 20.0, 120.0), 50.0);
        assert_eq!(bar_slider(&whole(2, 0, 10, 1), true, 20.0, 120.0), 80.0);
        assert_eq!(bar_middle(&whole(0, 1, 4, 1)), 2);
        assert_eq!(bar_fit(&whole(12, 0, 10, 1)), Some(10));
        assert_eq!(bar_fit(&float(0.5, 0.0, 1.0, 0.1)), None);
        // -0.5 is above -1.0, but not as an integer.
        assert_eq!(bar_fit(&float(-0.5, -1.0, -0.25, 0.1)), Some((-0.5f32).to_bits()));
    }

    #[test]
    fn spins() {
        assert_eq!(spin_can(&whole(9, 0, 10, 2)), [false, true]);
        assert_eq!([true, false].map(|up| spin(&whole(9, 0, 10, 2), up)), [9, 7]);
        assert_eq!(spin(&float(0.95, 0.0, 1.0, 0.1), true), 1.0f32.to_bits());
        let mut h = Hold { last: 0, delay: 500, force: 0 };
        assert_eq!(hold(&mut h, 1000, true), 0);
        assert_eq!(h, Hold { last: 1000, delay: 450, force: 50 });
        assert_eq!(hold(&mut h, 1450, true), 0);
        assert_eq!(hold(&mut h, 1451, true), 4);
        assert_eq!(hold(&mut h, 1452, false), 0);
        assert_eq!(h, Hold { last: 0, delay: 500, force: 0 });
    }

    #[test]
    fn keys() {
        let message = key_message(b"jump", b"kSPACE");
        assert_eq!(message.as_bytes(), b"jump=kSPACE");
        assert_eq!(key_taken_by(message.as_bytes(), b"crouch", b"kSPACE"), Some(&b"jump"[..]));
        assert_eq!(key_taken_by(message.as_bytes(), b"jump", b"kSPACE"), None);
        assert_eq!(key_taken_by(message.as_bytes(), b"crouch", b"kE"), None);
        assert_eq!(key_command(b"jump", None, true).as_bytes(), b"unbind_sec jump");
        assert_eq!(key_command(b"jump", Some(b"kE"), false).as_bytes(), b"bind jump kE");
    }

    #[test]
    fn files() {
        let files = [(&b"b"[..], 3, 9), (b"a", 3, 7), (b"\xff", 1, 9)].map(|(name, size, written)| File { name, size, written });
        let sorted = |by| {
            let mut order = [0; 3];
            sort_files(&files, by, &mut order);
            order
        };
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(sorted), [[1, 0, 2], [2, 0, 1], [2, 0, 1], [0, 1, 2], [1, 0, 2], [0, 2, 1], [0, 1, 2]]);
        assert_eq!(file_date(24, 11, 126, 9, 5).as_bytes(), b"24/12/2026 09:05");
        assert!(is_wide(1920, 1080) && !is_wide(1024, 768));
    }
}
