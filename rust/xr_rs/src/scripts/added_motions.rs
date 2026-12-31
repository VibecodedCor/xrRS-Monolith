//! Motions that scripts play on top of those of the hands, of an item in them or of something attached, and what they may know of the
//! motions of a model. `play_hud_motion_add`, `clear_add_blends`, `list_motions`, `get_motion_flags` and their likes.
//!
//! Each of them has a number in its part of the model, by which a script can stop it again. A script gets these numbers in a table.

use super::bind::offer::{Answer, Any, Nothing, Text};
use super::gear::{put, Table};
use super::lua::{lua, State, TABLE};
use crate::graphics::animation::plays::MAX_PARTS;
use crate::graphics::hands::{self as models, Moves};
use crate::items::hand_calls::Hand;
use crate::items::on_screen::{Added, Hands, Whose};
use core::ffi::{c_int, CStr};

/// What scripts get for the flags of a motion that is not there
const NO_FLAGS: u16 = u16::MAX;
/// What the names of the numbers begin with: for the right hand, the left one and the item
const RIGHT: &str = "m_model_ID_";
const LEFT: &str = "m_model_2_ID_";
const ITEM: &str = "item_model_ID_";

unsafe fn text<'a>(name: Text) -> &'a CStr {
    if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) }
}

/// Something at a place of the table at the top
unsafe fn put_at(l: *mut State, at: u32, value: impl Answer) {
    (lua().pushnumber)(l, at.into());
    value.give(l);
    (lua().rawset)(l, -3);
}

unsafe fn put_numbers(l: *mut State, begins: &str, numbers: &[u16]) {
    for (part, &number) in numbers.iter().enumerate() {
        lua().push(l, format!("{begins}{part}").as_bytes());
        f64::from(number).give(l);
        (lua().rawset)(l, -3);
    }
}

/// The number at the top of the stack, which goes. 0 for anything else
unsafe fn taken(l: *mut State) -> u16 {
    let number = (lua().tonumber)(l, -1) as u16;
    lua().pop(l, 1);
    number
}

unsafe fn number_of(table: &Any, name: &str) -> u16 {
    lua().push(table.l, name.as_bytes());
    (lua().rawget)(table.l, table.at);
    taken(table.l)
}

unsafe fn is_table(table: &Any) -> bool {
    (lua().kind)(table.l, table.at) == TABLE
}

// ---- an item in the hands ----

/// `PlayHUDMotion_Additive`. The table is empty if the item has no such motion.
pub unsafe fn play(hand: Option<Hand>, name: Text, mixes: bool, speed: f32, mode: u16) -> impl Answer {
    let there = hand.filter(|hand| hand.has_motion(text(name)));
    let added = there.map(|hand| {
        let shown = Hands::now().and_then(|hands| Some((hands, hand.shown().as_ref()?)));
        shown.and_then(|(hands, item)| item.add(hands, text(name), mixes, speed, Whose::from(mode))).unwrap_or_default()
    });
    Table(move |l| {
        let Some(added) = added else { return };
        put(l, c"anim_time_hands", f64::from(added.hands_millis));
        put(l, c"anim_time_item", f64::from(added.item_millis));
        put(l, c"mode", f64::from(mode));
        for (begins, numbers) in [RIGHT, LEFT].into_iter().zip(&added.hands) {
            put_numbers(l, begins, numbers.as_ref().map_or(&[], |numbers| &numbers[..]));
        }
        put_numbers(l, ITEM, &added.item);
    })
}

/// `ClearSpecificAddBlends`: `table` is one that [`play`] has given.
pub unsafe fn stop(hand: Option<Hand>, table: Any) -> Nothing {
    let Some((hands, item)) = on_screen(hand).filter(|_| is_table(&table)) else { return Nothing };
    let numbers = |begins: &str| core::array::from_fn::<u16, MAX_PARTS, _>(|part| number_of(&table, &format!("{begins}{part}")));
    let whose = Whose::from(number_of(&table, "mode"));
    let mut added = Added::default();
    if whose != Whose::Hands {
        added.item = numbers(ITEM).into();
    }
    if whose != Whose::Item {
        added.hands = [RIGHT, LEFT].map(|begins| Some(numbers(begins)));
    }
    item.remove(hands, &added);
    Nothing
}

/// `ClearAllAddBlends`
pub unsafe fn stop_all(hand: Option<Hand>) -> Nothing {
    if let Some((hands, item)) = on_screen(hand) {
        item.remove_all(hands);
    }
    Nothing
}

unsafe fn on_screen<'a>(hand: Option<Hand>) -> Option<(Hands, &'a crate::items::held_item::HeldItem)> {
    Some((Hands::now()?, hand?.on_screen().as_ref()?))
}

/// The motions of its model in the hands
pub unsafe fn model_of(hand: Option<Hand>) -> Option<Moves> {
    on_screen(hand).map(|(_, item)| item.model.cast()).filter(|model: &Moves| !model.is_null())
}

/// `load_one_motion`: another name for motions of the hands and the item. False if the item has one of this name
pub unsafe fn load(hand: Option<Hand>, alias: Text, of_hands: Text, of_item: Text) -> bool {
    hand.is_some_and(|hand| load_for(&hand.section(), alias, of_hands, of_item))
}

/// The same for a section
pub unsafe fn load_for(section: &CStr, alias: Text, of_hands: Text, of_item: Text) -> bool {
    Hands::now().is_some_and(|hands| hands.add_motion(section, text(alias), text(of_hands), text(of_item)))
}

// ---- something attached ----

/// `PlayMotion_Add`: the numbers by part, nothing if the model has no such motion
pub unsafe fn play_attached(model: Moves, name: Text, mixes: bool, speed: f32) -> impl Answer {
    let motion = if model.is_null() { u32::MAX } else { models::motion(model, name.0) };
    let numbers: Vec<u16> = if motion == crate::items::hand_models::NO_MOTION || motion == u32::MAX {
        Vec::new()
    } else {
        (0..models::part_count(model)).map(|part| models::play_on_top(model, part, motion, mixes, speed)).collect()
    };
    Table(move |l| (0..).zip(numbers).for_each(|(part, number)| put_at(l, part, f64::from(number))))
}

/// `ClearSpecificAddBlends` of something attached
pub unsafe fn stop_attached(model: Moves, table: Any) -> Nothing {
    if model.is_null() || !is_table(&table) {
        return Nothing;
    }
    for part in 0..models::part_count(model) {
        (lua().rawgeti)(table.l, table.at, c_int::from(part));
        let number = taken(table.l);
        if number != 0 {
            models::stop_on_top(model, part, number);
        }
    }
    Nothing
}

pub unsafe fn stop_all_attached(model: Moves) -> Nothing {
    if !model.is_null() {
        (0..models::part_count(model)).for_each(|part| models::stop_on_top(model, part, 0));
    }
    Nothing
}

// ---- any model ----

/// The names of all its motions, from 0 on
pub unsafe fn list(model: Option<Moves>) -> impl Answer {
    Table(move |l| {
        let Some(model) = model else { return };
        for (at, name) in (0..).zip(models::cycles(model)) {
            put_at(l, at, Text(name.as_ptr()));
        }
    })
}

pub unsafe fn flags(model: Option<Moves>, name: Text) -> f64 {
    model.and_then(|model| models::flags_of(model, name.0)).unwrap_or(NO_FLAGS).into()
}

/// `instead`: of the flags that it has. False if there is no such motion
pub unsafe fn set_flags(model: Option<Moves>, name: Text, flags: u16, instead: bool) -> bool {
    model.is_some_and(|model| models::set_flags_of(model, name.0, flags, instead))
}
