//! The game calendar, for `src/xrGame/date_time.cpp`.
//!
//! Game time is a `u64` count of milliseconds since 1 January of year 1.
//!
//! Two mistakes of the C++ are kept, because scripts and mods see the results:
//!
//! * [`split_time`] never returns 29 February; it returns 1 March for that day.
//! * 31 December of years divisible by 400 comes back as 1 January of the next year.

/// Days in each month of an ordinary year.
const DAYS_IN_MONTH: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub years: u32,
    pub months: u32,
    pub days: u32,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub milliseconds: u32,
}

fn extra_day_count(years: u32) -> u32 {
    u32::from(years % 400 == 0 || (years % 4 == 0 && years % 100 != 0))
}

/// `generate_time`: a date to milliseconds. Parts out of range are not refused,
/// they carry over and wrap, because scripts can pass negative numbers. Months above 13 belong to
/// the years after.
pub fn generate_time(t: &DateTime) -> u64 {
    if t.months > 13 {
        let month = t.months - 1;
        return generate_time(&DateTime { years: t.years.wrapping_add(month / 12), months: month % 12 + 1, ..*t });
    }
    let years_minus_1 = u64::from(t.years.wrapping_sub(1));
    let mut result = years_minus_1 * 365 + years_minus_1 / 4 - years_minus_1 / 100 + years_minus_1 / 400;

    let full_months = t.months.saturating_sub(1) as usize;
    for (it, &days) in DAYS_IN_MONTH[..full_months].iter().enumerate() {
        result += u64::from(days);
        if it == 1 {
            result += u64::from(extra_day_count(t.years));
        }
    }

    result += u64::from(t.days.wrapping_sub(1));
    for (scale, part) in [(24, t.hours), (60, t.minutes), (60, t.seconds), (1000, t.milliseconds)] {
        result = result.wrapping_mul(scale).wrapping_add(u64::from(part));
    }
    result
}

/// `split_time`: milliseconds to a date.
pub fn split_time(time: u64) -> DateTime {
    const DAYS_400_YEARS: u64 = 400 * 365 + 100 - 4 + 1;
    const DAYS_100_YEARS: u64 = 100 * 365 + 25 - 1;
    const DAYS_4_YEARS: u64 = 4 * 365 + 1;

    let milliseconds = (time % 1000) as u32;
    let time = time / 1000;
    let seconds = (time % 60) as u32;
    let time = time / 60;
    let minutes = (time % 60) as u32;
    let time = time / 60;
    let hours = (time % 24) as u32;
    let mut time = time / 24;

    let p0 = time / DAYS_400_YEARS;
    time %= DAYS_400_YEARS;
    // 4 on the last day of the 400 years: the second mistake above.
    let p1 = time / DAYS_100_YEARS;
    time %= DAYS_100_YEARS;
    let p2 = time / DAYS_4_YEARS;
    time %= DAYS_4_YEARS;
    let p3 = (time / 365).min(3);
    time -= p3 * 365;
    let years = (400 * p0 + 100 * p1 + 4 * p2 + p3 + 1) as u32;
    time += 1;

    let mut months = 1;
    for (it, &days) in DAYS_IN_MONTH.iter().enumerate() {
        let days = u64::from(days);
        let leap = days + u64::from(extra_day_count(years));
        if it == 1 && leap < time {
            time -= leap;
        } else if days < time {
            // 29 February also lands here: the first mistake above.
            time -= days;
        } else {
            break;
        }
        months += 1;
    }

    DateTime { years, months, days: time as u32, hours, minutes, seconds, milliseconds }
}
