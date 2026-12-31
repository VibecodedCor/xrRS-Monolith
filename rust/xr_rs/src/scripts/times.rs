//! Times of the game (`game.CTime`): scripts set them by a date, compare and add them, and ask how much lies between two. And how long
//! something takes that scripts do (`profile_timer`).

use crate::engine_core::clocks;
use super::bind::offer::{self, known, overload, Answer, ByValue, New, Nothing};
use super::bind::whole::Whole;
use super::lua::{lua, State};
use crate::interface::pda::{time_text, Text};
use crate::interface::pda_ffi::date;
use crate::game_logic::date_time::{generate_time, split_time, DateTime};
use core::ffi::{c_int, CStr};

/// `xrTime`: milliseconds since the first day of year 1
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Time(pub(super) u64);
known!(Time = "xrTime@");

/// On the first day of all
fn on_first_day(hours: i32, minutes: i32, seconds: i32, milliseconds: i32) -> Time {
    at([1, 1, 1, hours, minutes, seconds, milliseconds])
}

/// From the year to milliseconds. Numbers below zero go round.
fn at(parts: [i32; 7]) -> Time {
    let [years, months, days, hours, minutes, seconds, milliseconds] = parts.map(|part| part as u32);
    Time(generate_time(&DateTime { years, months, days, hours, minutes, seconds, milliseconds }))
}

/// Seconds from `b` to `a`. Between equal times it is -0, as it has always been.
fn seconds_between(a: Time, b: Time) -> f32 {
    if a.0 > b.0 {
        return (a.0 - b.0) as f32 / 1000.0;
    }
    -((b.0 - a.0) as f32 / 1000.0)
}

/// It goes when Lua has it.
impl<const N: usize> Answer for Text<N> {
    unsafe fn give(self, l: *mut State) -> c_int {
        offer::Text(CStr::as_ptr(self.as_text())).give(l)
    }
}

/// All parts of a date, one after the other
struct Parts(DateTime);

impl Answer for Parts {
    unsafe fn give(self, l: *mut State) -> c_int {
        let t = self.0;
        let parts = [t.years, t.months, t.days, t.hours, t.minutes, t.seconds, t.milliseconds];
        for part in parts {
            (lua().pushnumber)(l, f64::from(part));
        }
        parts.len() as c_int
    }
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    Whole::<Time>::new(c"CTime")
        .constants(&[
            (c"DateToDay", 0),
            (c"DateToMonth", 1),
            (c"DateToYear", 2),
            (c"TimeToHours", 0),
            (c"TimeToMinutes", 1),
            (c"TimeToSeconds", 2),
            (c"TimeToMilisecs", 3),
        ])
        .made_by(|| Time(0))
        .made_by(|other: Time| other)
        .functions(vec![
            (c"__lt", vec![overload(|t: *const Time, other: Time| (*t).0 < other.0)]),
            (c"__le", vec![overload(|t: *const Time, other: Time| (*t).0 <= other.0)]),
            // Lua turns these two round and asks the two above. They can only be called by name.
            (c"__gt", vec![overload(|t: *const Time, other: Time| (*t).0 > other.0)]),
            (c"__ge", vec![overload(|t: *const Time, other: Time| (*t).0 >= other.0)]),
            (c"__eq", vec![overload(|t: *const Time, other: Time| (*t).0 == other.0)]),
            (c"__add", vec![overload(|t: *mut Time, other: Time| New(Time((*t).0.wrapping_add(other.0))))]),
            (c"__sub", vec![overload(|t: *mut Time, other: Time| New(Time((*t).0.wrapping_sub(other.0))))]),
            (c"dateToString", vec![overload(|t: *mut Time, up_to: i32| date((*t).0, up_to as u32, b','))]),
            (c"timeToString", vec![overload(|t: *mut Time, up_to: i32| time_text((*t).0, up_to as u32, b':', true))]),
            (c"diffSec", vec![overload(|t: &mut Time, other: Time| seconds_between(*t, other))]),
            (
                c"add",
                vec![overload(|t: &mut Time, other: Time| {
                    t.0 = t.0.wrapping_add(other.0);
                    Nothing
                })],
            ),
            // No time is before 0.
            (
                c"sub",
                vec![overload(|t: &mut Time, other: Time| {
                    t.0 = t.0.saturating_sub(other.0);
                    Nothing
                })],
            ),
            (
                c"setHMS",
                vec![overload(|t: &mut Time, hours: i32, minutes: i32, seconds: i32| {
                    *t = on_first_day(hours, minutes, seconds, 0);
                    Nothing
                })],
            ),
            (
                c"setHMSms",
                vec![overload(|t: &mut Time, hours: i32, minutes: i32, seconds: i32, milliseconds: i32| {
                    *t = on_first_day(hours, minutes, seconds, milliseconds);
                    Nothing
                })],
            ),
            (
                c"set",
                vec![overload(|t: &mut Time, year: i32, month: i32, day: i32, hours: i32, minutes: i32, seconds: i32, milliseconds: i32| {
                    *t = at([year, month, day, hours, minutes, seconds, milliseconds]);
                    Nothing
                })],
            ),
            // Scripts give seven numbers to be filled in, which nobody reads.
            (c"get", vec![overload(|t: &mut Time| Parts(split_time(t.0)))]),
        ])
        .register(l, Some(c"game"));
}

/// `profile_timer`: what lies between `start` and `stop`, all together, in steps of the processor's clock
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Timer {
    started: u64,
    steps: u64,
    /// How often it was started and not stopped again. Only the first and the last count.
    depth: i32,
}
known!(Timer);

impl Timer {
    unsafe fn start(&mut self) {
        self.depth = self.depth.wrapping_add(1);
        if self.depth == 1 {
            self.started = clocks::steps();
        }
    }

    unsafe fn stop(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth = self.depth.wrapping_sub(1);
        if self.depth == 0 {
            self.steps = self.steps.wrapping_add(clocks::steps().saturating_sub(self.started));
        }
    }

    unsafe fn microseconds(&self) -> f32 {
        (self.steps as f64 / clocks::steps_per_second() as f64) as f32 * 1_000_000.0
    }
}

/// # Safety
/// `timer` is what C++ calls the type.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_timer(l: *mut State) {
    type T = *mut Timer;
    Whole::<Timer>::new(c"profile_timer")
        .made_by(Timer::default)
        .made_by(|from: ByValue<Timer>| from.0)
        .functions(vec![
            (c"start", vec![overload(|t: T| {
                (*t).start();
                Nothing
            })]),
            (c"stop", vec![overload(|t: T| {
                (*t).stop();
                Nothing
            })]),
            (c"time", vec![overload(|t: *const Timer| (*t).microseconds())]),
            (c"__add", vec![overload(|t: *const Timer, other: Timer| {
                New(Timer { steps: (*t).steps.wrapping_add(other.steps), ..Timer::default() })
            })]),
            (c"__lt", vec![overload(|t: *const Timer, other: Timer| (*t).steps < other.steps)]),
            // A number does for Lua. It was the timer itself, which nobody could print.
            (c"__tostring", vec![overload(|t: *const Timer| (*t).microseconds())]),
        ])
        .register(l, None);
}
