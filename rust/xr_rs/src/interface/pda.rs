//! The windows of the player's PDA: news and messages, tasks, ranking, and how dates, ranks and
//! relations are written there. Only numbers and short texts: the pages are in [`super::news_page`],
//! [`super::ranking_page`] and [`super::task_page`], messages on the screen in [`super::messages`], the PDA's map in [`super::map`],
//! and which tasks are there in [`crate::quests`].

use crate::game_logic::date_time::split_time;
use crate::game_sound::{item, item_count};
use crate::math::scalar::{clamp, max, min};
use crate::math::{Rect, Vec2, Vec3};
use crate::num;
use std::ffi::{CStr, CString};

/// A day of the game's time, in milliseconds
const DAY: u64 = 24 * 60 * 60 * 1000;

// ---- times and dates ----

/// A short text in a fixed room, with a zero after it. What does not fit is cut off.
pub struct Text<const N: usize> {
    pub bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    pub fn new() -> Self {
        Text { bytes: [0; N], len: 0 }
    }
    fn put(&mut self, c: u8) -> &mut Self {
        if self.len + 1 < N {
            self.bytes[self.len] = c;
            self.len += 1;
        }
        self
    }
    pub(super) fn text(&mut self, text: &[u8]) -> &mut Self {
        for &c in text {
            self.put(c);
        }
        self
    }
    /// `%0<width>i`; the sign counts as a digit
    pub(super) fn number(&mut self, v: i32, width: usize) -> &mut Self {
        let mut digits = [0; 10];
        let mut first = digits.len();
        let mut rest = v.unsigned_abs();
        loop {
            first -= 1;
            digits[first] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let sign = usize::from(v < 0);
        if v < 0 {
            self.put(b'-');
        }
        for _ in digits.len() - first + sign..width {
            self.put(b'0');
        }
        self.text(&digits[first..])
    }
    pub fn as_text(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.bytes).unwrap_or_default()
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// `ETimePrecision`
pub mod time_to {
    pub const HOURS: u32 = 0;
    pub const MINUTES: u32 = 1;
    pub const SECONDS: u32 = 2;
    pub const MILLISECONDS: u32 = 3;
    pub const SECONDS_AND_DAY: u32 = 4;
}

/// `EDatePrecision`
pub mod date_to {
    pub const DAY: u32 = 0;
    pub const MONTH: u32 = 1;
    pub const YEAR: u32 = 2;
}

/// The time of day. `is_full` also shows hours and minutes that are zero.
pub fn time_text(time: u64, precision: u32, separator: u8, is_full: bool) -> Text<32> {
    let t = split_time(time);
    let [hours, minutes, seconds, milliseconds] = [t.hours, t.minutes, t.seconds, t.milliseconds].map(|v| v as i32);
    let mut to = Text::new();
    match precision {
        time_to::HOURS => {
            to.number(hours, 2);
        }
        time_to::MINUTES if is_full || hours > 0 => {
            to.number(hours, 2).put(separator).number(minutes, 2);
        }
        time_to::MINUTES => {
            to.put(b'0').put(separator).number(minutes, 2);
        }
        time_to::SECONDS if is_full || hours > 0 => {
            to.number(hours, 2).put(separator).number(minutes, 2).put(separator).number(seconds, 2);
        }
        time_to::SECONDS if minutes > 0 => {
            to.number(minutes, 2).put(separator).number(seconds, 2);
        }
        time_to::SECONDS => {
            to.put(b'0').put(separator).number(seconds, 2);
        }
        time_to::MILLISECONDS => {
            to.number(hours, 2).put(separator).number(minutes, 2).put(separator).number(seconds, 2);
            to.put(separator).number(milliseconds, 2);
        }
        time_to::SECONDS_AND_DAY => {
            to.number((time / DAY) as i32, 1).text(b"d ");
            to.number(hours, 2).put(separator).number(minutes, 2).put(separator).number(seconds, 2);
        }
        _ => {}
    }
    to
}

/// A date. `month` is the month's name.
pub fn date_text(date: u64, month: &[u8], precision: u32, separator: u8) -> Text<64> {
    let t = split_time(date);
    let year = t.years as i32;
    let mut to = Text::new();
    match precision {
        date_to::YEAR => {
            to.number(year, 4);
        }
        // "% 04i": a space for the sign, which counts as a digit
        date_to::MONTH if year >= 0 => {
            to.text(month).put(separator).put(b' ').number(year, 3);
        }
        date_to::MONTH => {
            to.text(month).put(separator).number(year, 4);
        }
        date_to::DAY => {
            to.text(month).put(b' ').number(t.days as i32, 1).put(separator).put(b' ').number(year, 4);
        }
        _ => {}
    }
    to
}

/// The largest unit of a span of time that is not the same at both ends
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    None = 0,
    Months = 1,
    Days = 2,
    Hours = 3,
    Minutes = 4,
    Seconds = 5,
}

/// How long it is from one time to another, roughly: only the largest unit, and without looking
/// at the smaller ones. The months of the years are counted in a byte.
pub fn period(from: u64, to: u64) -> (Unit, i32) {
    let (a, b) = (split_time(from), split_time(to));
    let years = u32::from((b.years.wrapping_sub(a.years).wrapping_mul(12)) as u8);
    if a.months != b.months || years > 0 {
        return (Unit::Months, b.months.wrapping_add(years.wrapping_sub(a.months)) as i32);
    }
    [
        (Unit::Days, a.days, b.days),
        (Unit::Hours, a.hours, b.hours),
        (Unit::Minutes, a.minutes, b.minutes),
        (Unit::Seconds, a.seconds, b.seconds),
    ]
    .into_iter()
    .find(|&(_, a, b)| a != b)
    .map_or((Unit::None, 0), |(unit, a, b)| (unit, b.wrapping_sub(a) as i32))
}

// ---- ranks and relations ----

/// `sscanf(text, "%i")`: a number that may also be hexadecimal or octal. It stays `before` if there is none.
pub fn threshold(text: &[u8], before: i32) -> i32 {
    let is_space = |c: &u8| c.is_ascii_whitespace() || *c == 0x0b;
    let digits = &text[text.iter().take_while(|c| is_space(c)).count()..];
    let (is_negative, digits) = match digits {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, digits),
    };
    let (base, digits) = match digits {
        [b'0', b'x' | b'X', rest @ ..] => (16, rest),
        [b'0', ..] => (8, digits),
        _ => {
            let mut value = [before];
            num::scan_ints(text, &mut value);
            return value[0];
        }
    };
    let digits = digits.iter().map_while(|&c| (c as char).to_digit(base));
    let value = digits.fold(0u64, |v, d| v.saturating_mul(u64::from(base)).saturating_add(u64::from(d)));
    if is_negative {
        (value.min(1 << 63) as i64).wrapping_neg() as i32
    } else {
        value.min(i64::MAX as u64) as i32
    }
}

/// Names of steps, each up to its limit. The limits go up.
pub struct Names(Vec<(i32, CString)>);

impl Names {
    /// `list` is `name, limit, name, limit, ..., name`. The first name for a limit stays.
    pub fn read(list: &[u8]) -> Self {
        let mut steps: Vec<(i32, CString)> = Vec::new();
        let count = item_count(list);
        let mut limit = 0;
        for k in (0..count).step_by(2) {
            limit = if k + 1 != count { threshold(item(list, k + 1, 64), limit) } else { limit.wrapping_add(1) };
            let place = steps.partition_point(|step| step.0 <= limit);
            if place == 0 || steps[place - 1].0 != limit {
                steps.insert(place, (limit, CString::new(item(list, k, 64)).unwrap_or_default()));
            }
        }
        Names(steps)
    }

    /// Above the last limit it is the last name.
    pub fn of(&self, value: i32) -> &CStr {
        let place = self.0.partition_point(|step| step.0 <= value);
        self.0.get(place).or(self.0.last()).map_or(c"", |step| &step.1)
    }
}

const GREEN: u32 = 0xff00_ff00;
const YELLOW: u32 = 0xfffc_e80b;
const RED: u32 = 0xffff_0000;

/// `relation` is an `ERelationType`: friend, neutral, enemy.
pub fn relation_color(relation: u32) -> u32 {
    match relation {
        0 => GREEN,
        1 => YELLOW,
        _ => RED,
    }
}

// ---- news ----

/// The start of the day `shift` days after the one `time` is in
pub fn day(time: u64, shift: i32) -> u64 {
    (time - time % DAY).wrapping_add((shift as i64 as u64).wrapping_mul(DAY))
}

/// The day before the one that is shown, but none before the game started
pub fn day_before(shown: u64, start: u64) -> u64 {
    day(shown, -1).max(start)
}

/// The day after the one that is shown, but none after today
pub fn day_after(shown: u64, now: u64) -> u64 {
    day(shown, 1).min(day(now, 0))
}

/// Whether a piece of news is listed. `kind` is an `eNewsType`; `shows` says which kinds are.
/// The very start of the next day still belongs to a day.
pub fn is_listed(kind: u32, time: u64, day: u64, next_day: u64, shows: [bool; 2]) -> bool {
    shows.get(kind as usize) == Some(&true) && (day..=next_day).contains(&time)
}

/// Sorts the places of news by their times. News of the same time stay in their order.
pub fn sort_news(times: &[u64], newest_first: bool, order: &mut [u32]) {
    for (place, i) in order.iter_mut().zip(0..) {
        *place = i;
    }
    let time = |&i: &u32| times[i as usize];
    if newest_first {
        order.sort_by_key(|i| core::cmp::Reverse(time(i)));
    } else {
        order.sort_by_key(time);
    }
}

/// How many of the news that wait are put on the list in one frame
pub fn batch(waiting: u32) -> u32 {
    waiting.min(20)
}

/// What a key does with the list of news
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Other = 0,
    /// Holding it lets the next two go all the way
    Control = 1,
    Up = 2,
    Down = 3,
    PageUp = 4,
    PageDown = 5,
    Begin = 6,
    End = 7,
}

/// `key` is a `DIK_` code.
pub fn key(key: i32, is_control_held: bool) -> Key {
    match key {
        0xC8 => Key::Up,
        0xD0 => Key::Down,
        0xC9 if is_control_held => Key::Begin,
        0xC9 => Key::PageUp,
        0xD1 if is_control_held => Key::End,
        0xD1 => Key::PageDown,
        0x1D | 0x9D => Key::Control,
        _ => Key::Other,
    }
}

// ---- how things are arranged ----

/// Where something starts that comes `gap` after another
pub fn after(at: f32, size: f32, gap: f32) -> f32 {
    at + size + gap
}

/// Where the text before the day on the news page starts; between them is a button
pub fn day_caption(day_at: f32, width: f32, button_width: f32) -> f32 {
    day_at - width - button_width - 5.0
}

/// The width of a news item's caption: it must not be wider than what the date leaves of the text's width.
pub fn news_caption_width(text_width: f32, date_width: f32, width: f32) -> f32 {
    min(text_width - date_width - 5.0, width)
}

/// The height of a news item
pub fn news_height(text_at: f32, text_height: f32, image_at: f32, image_height: f32) -> f32 {
    max(text_at + text_height + 6.0, image_at + image_height)
}

/// The height of a message on the screen
pub fn message_height(icon_height: f32, text_at: f32, text_height: f32) -> f32 {
    max(icon_height, text_at + text_height) + 3.0
}

/// The height of a task in the list. It never shrinks.
pub fn task_height(name_at: f32, name_height: f32, height: f32) -> f32 {
    max(name_at + name_height + 10.0, height)
}

/// The height of a line of the ranking or an achievement. It never shrinks.
pub fn row_height(text_height: f32, height: f32) -> f32 {
    let wanted = text_height + 30.0;
    if wanted > height {
        wanted
    } else {
        height
    }
}

/// Messages that are not wholly in view are taken off the screen; 3 points may be missing.
pub fn is_in_view(view: &Rect, item: &Rect) -> bool {
    let item = Rect::new(item.x1 + 3.0, item.y1 + 3.0, item.x2 - 3.0, item.y2 - 3.0);
    [Vec2::new(item.x1, item.y1), Vec2::new(item.x2, item.y1), Vec2::new(item.x1, item.y2), Vec2::new(item.x2, item.y2)]
        .into_iter()
        .all(|corner| view.contains(corner))
}

/// The parts of the hint about a task
pub struct TaskHint {
    pub caption_at: f32,
    pub caption_height: f32,
    pub time_height: f32,
    pub rest_height: f32,
    /// The time left is shown
    pub has_rest: bool,
    pub icon_at: Vec2,
    pub icon_height: f32,
    pub text: Vec2,
}

/// Where they are
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaskHintLook {
    pub time_at: f32,
    pub rest_at: f32,
    pub text_at: f32,
    /// The size of the whole hint
    pub size: Vec2,
}

impl TaskHint {
    pub fn look(&self) -> TaskHintLook {
        let time_at = after(self.caption_at, self.caption_height, 7.0);
        let rest_at = after(time_at, self.time_height, 7.0);
        let text_at = if self.has_rest { after(rest_at, self.rest_height, 10.0) } else { after(time_at, self.time_height, 10.0) };
        let text_at = max(text_at, after(self.icon_at.y, self.icon_height, 7.0));
        let size = Vec2::new(after(self.icon_at.x, self.text.x, 20.0), after(text_at, self.text.y, 20.0));
        TaskHintLook { time_at, rest_at, text_at, size }
    }
}

/// The size of a hint that is only a text
pub fn text_hint(at: Vec2, size: Vec2) -> Vec2 {
    Vec2::new(after(at.x, size.x, 20.0), max(64.0, after(at.y, size.y, 20.0)))
}

// ---- tasks and updates ----

/// The check boxes of the task page
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    None = 0,
    Treasures = 1,
    Primary = 2,
    Secondary = 3,
    People = 4,
}

/// The check box that a kind of spot on the map belongs to
pub fn filter(spot: &[u8]) -> Filter {
    match spot {
        b"treasure" => Filter::Treasures,
        b"primary_object" => Filter::Primary,
        b"secondary_task_location" | b"secondary_task_location_complex_timer" => Filter::Secondary,
        b"ui_pda2_trader_location"
        | b"ui_pda2_mechanic_location"
        | b"ui_pda2_scout_location"
        | b"ui_pda2_quest_npc_location"
        | b"ui_pda2_medic_location"
        | b"ui_pda2_actor_box_location"
        | b"ui_pda2_actor_sleep_location" => Filter::People,
        _ => Filter::None,
    }
}

/// Whether the button that goes to the active task on the map is there. Without a task it is.
pub fn has_focus_button(has_task: bool, object: u16, has_location: bool) -> bool {
    !has_task || (object != u16::MAX && has_location)
}

/// Tasks are listed by priority, the highest first.
pub fn is_task_before(priority: u32, other: u32) -> bool {
    priority > other
}

/// The color of a task's name: 0 active, 1 not read, 2 read
pub fn task_color(is_active: bool, is_read: bool) -> u32 {
    match (is_active, is_read) {
        (true, _) => 0,
        (false, false) => 1,
        (false, true) => 2,
    }
}

/// The hint of a task shows after the mouse has been there for some time. Milliseconds
pub fn is_hint_due(now: u32, since: u32, delay: u32) -> bool {
    now > since.wrapping_add(delay)
}

/// The ranking asks the scripts again. Milliseconds
pub fn is_update_due(now: u32, last: u32, delay: u32) -> bool {
    now.wrapping_sub(last) > delay
}

/// Whether the window about a character looks at the relation again
pub fn is_relation_due(is_forced: bool, frame: u32) -> bool {
    is_forced || frame.is_multiple_of(50)
}

// ---- the thumb on the PDA in the player's hand ----

/// How the thumb and the stick under it follow the mouse
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub press: f32,
    pub stick: Vec3,
    /// Turns of the three bones
    pub bones: [Vec3; 3],
}

/// `turn` is how much the PDA's model turns the thumb.
pub fn thumb(moved: Vec2, turn: [f32; 2], is_pressed: bool) -> Thumb {
    let held = |v: f32| {
        let v = clamp(v * 0.1, -0.15, 0.15);
        if v.abs() < 0.05 {
            0.0
        } else {
            v
        }
    };
    let (x, y) = (held(moved.x), held(moved.y));
    let pressed = |by: f32| if is_pressed { by } else { 0.0 };
    let stick = Vec3::new(x * -0.75, 0.0, y * 0.75);
    let x = x + y * turn[0];
    let y = y + x * turn[1];
    Thumb {
        press: pressed(-0.0015),
        stick,
        bones: [
            Vec3::new(y * 0.15, y * -0.05, x * -0.15 + pressed(0.002)),
            Vec3::new(0.0, 0.0, x * -0.25 + pressed(0.01)),
            Vec3::new(0.0, 0.0, x * 0.75 + pressed(0.025)),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_logic::date_time::{generate_time, DateTime};

    fn at(years: u32, months: u32, days: u32, hours: u32, minutes: u32, seconds: u32) -> u64 {
        generate_time(&DateTime { years, months, days, hours, minutes, seconds, milliseconds: 7 })
    }

    #[test]
    fn times() {
        let t = at(2012, 5, 1, 0, 4, 9);
        let text = |precision, is_full| String::from_utf8(time_text(t, precision, b':', is_full).as_bytes().to_vec()).unwrap();
        assert_eq!(text(time_to::HOURS, true), "00");
        assert_eq!(text(time_to::MINUTES, true), "00:04");
        assert_eq!(text(time_to::MINUTES, false), "0:04");
        assert_eq!(text(time_to::SECONDS, false), "04:09");
        assert_eq!(text(time_to::MILLISECONDS, true), "00:04:09:07");
        assert_eq!(time_text(DAY * 3 + 1000, time_to::SECONDS_AND_DAY, b':', true).as_bytes(), b"3d 00:00:01");
        assert_eq!(date_text(t, b"May", date_to::DAY, b',').as_bytes(), b"May 1, 2012");
        assert_eq!(date_text(t, b"May", date_to::MONTH, b',').as_bytes(), b"May, 2012");
        assert_eq!(date_text(at(12, 5, 1, 0, 0, 0), b"May", date_to::MONTH, b',').as_bytes(), b"May, 012");
        assert_eq!(date_text(t, &[b'x'; 90], date_to::DAY, b',').as_bytes(), &[b'x'; 63]);
    }

    #[test]
    fn periods() {
        let t = at(2012, 5, 1, 0, 4, 9);
        assert_eq!(period(t, t), (Unit::None, 0));
        assert_eq!(period(t, at(2012, 5, 1, 0, 4, 19)), (Unit::Seconds, 10));
        assert_eq!(period(t, at(2012, 5, 4, 9, 0, 0)), (Unit::Days, 3));
        assert_eq!(period(t, at(2013, 4, 4, 9, 0, 0)), (Unit::Months, 11));
        // 22 years are 264 months, which do not fit.
        assert_eq!(period(t, at(2034, 5, 1, 0, 4, 9)), (Unit::Months, 8));
    }

    #[test]
    fn ranks() {
        assert_eq!(threshold(b" -300", 1), -300);
        assert_eq!(threshold(b"0x1F", 1), 31);
        assert_eq!(threshold(b"-010", 1), -8);
        assert_eq!(threshold(b"0", 1), 0);
        assert_eq!(threshold(b"novice", 1), 1);
        let ranks = Names::read(b"novice, 300, trainee, 300, expert, 600, legend");
        assert_eq!([0, 299, 300, 600, 601, 900].map(|v| ranks.of(v)), [c"novice", c"novice", c"expert", c"legend", c"legend", c"legend"]);
    }

    #[test]
    fn news() {
        let t = at(2012, 5, 3, 7, 0, 0);
        assert_eq!(day(t, 0), at(2012, 5, 3, 0, 0, 0) - 7);
        assert_eq!(day_before(day(t, 0), day(t, 0)), day(t, 0));
        assert_eq!(day_after(day(t, -2), t), day(t, -1));
        assert_eq!(day_after(day(t, 0), t), day(t, 0));
        assert!(is_listed(1, day(t, 1), day(t, 0), day(t, 1), [false, true]));
        assert!(!is_listed(0, t, day(t, 0), day(t, 1), [false, true]));
        let mut order = [0; 4];
        sort_news(&[5, 9, 5, 1], true, &mut order);
        assert_eq!(order, [1, 0, 2, 3]);
        sort_news(&[5, 9, 5, 1], false, &mut order);
        assert_eq!(order, [3, 0, 2, 1]);
    }

    #[test]
    fn places() {
        let view = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert!(is_in_view(&view, &Rect::new(-3.0, 0.0, 103.0, 53.0)));
        assert!(!is_in_view(&view, &Rect::new(0.0, 0.0, 100.0, 54.0)));
        assert_eq!(filter(b"ui_pda2_medic_location"), Filter::People);
        assert!(has_focus_button(false, u16::MAX, false));
    }
}
