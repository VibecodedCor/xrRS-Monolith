//! Dates, ranks and relations as the player reads them, in the language of the game, and the C interface of [`super::pda`], declared
//! for C++ where it is used.
#![allow(clippy::missing_safety_doc)]

use super::map_doors::Section;
use super::native::settings;
use super::pda::*;
use crate::game_logic::date_time::split_time;
use crate::text_and_console::string_table::translated;
use core::ffi::CStr;
use std::sync::OnceLock;

// ---- times and dates ----

const MONTHS: [&CStr; 12] = [
    c"month_january",
    c"month_february",
    c"month_march",
    c"month_april",
    c"month_may",
    c"month_june",
    c"month_july",
    c"month_august",
    c"month_september",
    c"month_october",
    c"month_november",
    c"month_december",
];

/// `separator` stands before the year. `precision` is one of [`date_to`].
pub fn date(time: u64, precision: u32, separator: u8) -> Text<64> {
    let month = MONTHS[split_time(time).months as usize - 1];
    date_text(time, translated(month).to_bytes(), precision, separator)
}

/// Hours and minutes
pub fn time_of_day(time: u64) -> Text<32> {
    time_text(time, time_to::MINUTES, b':', true)
}

pub fn time_and_date(time: u64) -> Text<256> {
    let mut to = Text::new();
    to.text(time_of_day(time).as_bytes()).text(b", ").text(date(time, date_to::DAY, b',').as_bytes());
    to
}

/// How long it still is until `deadline`, roughly
pub fn time_remains(now: u64, deadline: u64) -> Text<512> {
    let mut to = Text::new();
    to.text(translated(c"ui_st_time_remains").to_bytes()).text(b" ");
    let (unit, count) = period(now, deadline);
    let name = match unit {
        Unit::None => return to,
        Unit::Months => c"ui_st_months",
        Unit::Days => c"ui_st_days",
        Unit::Hours => c"ui_st_hours",
        Unit::Minutes => c"ui_st_mins",
        Unit::Seconds => c"ui_st_secs",
    };
    to.number(count, 1).text(b" ").text(translated(name).to_bytes());
    to
}

#[no_mangle]
pub extern "C" fn xr_rs_hours_and_minutes(time: u64, to: &mut [u8; 32]) {
    *to = time_of_day(time).bytes;
}

// ---- ranks and relations ----

/// What there are names for: `XrRsNames`
#[derive(Clone, Copy)]
pub enum NamesOf {
    Ranks = 0,
    Reputations = 1,
    Goodwills = 2,
}

/// As the section `game_relations` of the settings says
pub unsafe fn name_of(kind: NamesOf, value: i32) -> &'static CStr {
    static NAMES: OnceLock<[Names; 3]> = OnceLock::new();
    if NAMES.get().is_none() {
        // The settings are asked first: they may end the game.
        let relations = Section(settings(), c"game_relations");
        let names = [c"rating_names", c"reputation_names", c"goodwill_names"].map(|line| {
            let names = relations.text(line).to_bytes();
            if crate::ltx::get_item_count(names, b',').is_multiple_of(2) {
                crate::configs::stop(&[b"there're must be an odd number of elements: ", line.to_bytes()].concat());
            }
            Names::read(names)
        });
        let _ = NAMES.set(names);
    }
    NAMES.get().map_or(c"", |names| names[kind as usize].of(value))
}
