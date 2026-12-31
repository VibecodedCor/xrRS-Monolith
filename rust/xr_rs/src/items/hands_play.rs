//! Which motions the models of the player's hands play: what each hand plays of a motion for both, poses that a script
//! holds, and one hand that takes up what the other one plays. From `player_hud` (`src/xrGame/player_hud.cpp`).
//!
//! A model has parts that play on their own: 0 the root, 1 the left arm, 2 the right one, 3 the fingers of the left hand
//! and 4 those of the right one.

use super::both_hands::{WholeHands, LEFT, RIGHT};
use super::hand_models::{Model, Models, NO_MOTION};
use crate::graphics::animation::plays::MAX_PARTS;
use crate::graphics::animation::Blend;
use crate::graphics::hands as models;
use crate::player_hud as rules;
use core::ffi::CStr;
use std::iter::from_fn;

/// Empty hands
const DOWN: &CStr = c"hand_idle_doun";

/// What of the hands matters here, taken out before the game is called
struct Playing {
    game: Models,
    models: [Model; 2],
    items: [bool; 2],
    /// The left one first
    posed: [bool; 2],
}

/// The part of the arm and that of the fingers
fn parts_of(hand: usize) -> [u16; 2] {
    if hand == LEFT { [1, 3] } else { [2, 4] }
}

// SAFETY of all of these: the game's models are there while there are hands, and so are the blends that a model plays, until
// it plays something else in the same part.
impl Playing {
    unsafe fn of(hands: *const WholeHands) -> Playing {
        let seen = unsafe { &(*hands).seen };
        Playing {
            game: unsafe { (*hands).models },
            models: seen.models,
            items: [!seen.items[RIGHT].is_null(), !seen.items[LEFT].is_null()],
            posed: seen.posed,
        }
    }

    /// A held pose lets go when the left hand holds something.
    fn holds(&self) -> [bool; 2] {
        self.posed.map(|posed| posed && !self.items[LEFT])
    }

    fn cycle(&self, model: Model, part: u16, motion: u32, mix: bool, speed: f32) -> *mut Blend {
        unsafe { (self.game.cycle)(model, part, motion, mix, speed) }
    }

    fn down(&self, hand: usize) {
        unsafe { (self.game.cycle_named)(self.models[hand], DOWN.as_ptr()) }
    }

    fn blends(&self, model: Model, part: u16) -> impl Iterator<Item = *mut Blend> {
        let mut n = 0;
        let ask = self.game.blend;
        from_fn(move || {
            let blend = unsafe { ask(model, part.into(), n) };
            n += 1;
            (!blend.is_null()).then_some(blend)
        })
    }

    /// Another motion that goes as far and as fast as `like`
    fn take_up(&self, model: Model, part: u16, like: *const Blend) -> *mut Blend {
        let blend = self.cycle(model, part, unsafe { (*like).motion_id }, true, 1.0);
        if !blend.is_null() {
            unsafe { ((*blend).time_current, (*blend).speed) = ((*like).time_current, (*like).speed) };
        }
        blend
    }

    fn weaken(&self, hand: usize, falloff: f32) {
        if falloff != 0.0 {
            for blend in self.blends(self.models[hand], parts_of(hand)[1]) {
                unsafe { (*blend).falloff = falloff };
            }
        }
    }

    /// `re_sync_anim`: the other parts take over what `from` plays, 1 the left arm and 2 the right one.
    fn follow(&self, from: u16) {
        let source = match from {
            1 => self.models[LEFT],
            2 => self.models[RIGHT],
            _ => return,
        };
        let holds = self.holds();
        for blend in self.blends(source, from) {
            let parts = unsafe { (self.game.parts)(self.models[RIGHT]) }; // the same on both
            for part in 0..parts {
                let follow = rules::follows(from.into(), part.into(), holds);
                for hand in [RIGHT, LEFT] {
                    if follow & 1 << hand != 0 {
                        self.take_up(self.models[hand], part, blend);
                    }
                }
            }
        }
    }
}

/// `play_blend`: a motion for both hands (`who` 0), the left (1) or the right one (2)
///
/// # Safety
/// As for all of these: `hands` is alive, and nothing else uses it.
pub unsafe fn play(hands: *mut WholeHands, who: u32, motion: u32, mix: bool, speed: f32, by_script: bool) {
    let now = unsafe { Playing::of(hands) };
    let parts = rules::parts(who, by_script, unsafe { (*hands).seen.script_part }.into(), now.holds());
    for (hand, parts) in [(LEFT, parts & 0xff), (RIGHT, parts >> 8)] {
        for part in (0..8).filter(|part| parts & 1 << part != 0) {
            now.cycle(now.models[hand], part, motion, mix, speed);
        }
        if parts != 0 {
            unsafe { (now.game.changed)(now.models[hand]) };
        }
    }
}

/// Which motion a part of a hand's model plays on top of the others, by the number that it has there. 0 for none
pub type OnTop = [u16; MAX_PARTS];

/// `play_add_blend`: the same on top of what they play. What each hand has got, [`None`] if it does not take part
pub unsafe fn add(hands: *mut WholeHands, who: u32, motion: u32, mix: bool, speed: f32) -> [Option<OnTop>; 2] {
    let now = unsafe { Playing::of(hands) };
    let parts = rules::parts(who, false, unsafe { (*hands).seen.script_part }.into(), now.holds());
    let mut numbers = [None; 2];
    for (hand, parts) in [(LEFT, parts & 0xff), (RIGHT, parts >> 8)] {
        if parts == 0 {
            continue;
        }
        let model = now.models[hand];
        let mut own: OnTop = [0; MAX_PARTS];
        for part in (0..MAX_PARTS).filter(|part| parts & 1 << part != 0) {
            own[part] = unsafe { models::play_on_top(model.cast(), part as u16, motion, mix, speed) };
        }
        unsafe { (now.game.changed)(model) };
        numbers[hand] = Some(own);
    }
    numbers
}

/// `set_hand_pose`: the fingers keep a motion, whatever the arms do. 0 the right hand, 1 the left one, 2 both
pub unsafe fn pose(hands: *mut WholeHands, part: u32, motion: u32, [accrue, falloff]: [f32; 2], mix: bool) {
    let now = unsafe { Playing::of(hands) };
    for hand in super::both_hands::hands_of(part) {
        let blend = now.cycle(now.models[hand], parts_of(hand)[1], motion, mix, 1.0);
        now.weaken(hand, falloff);
        if accrue != 0.0 && !blend.is_null() {
            unsafe { (*blend).accrue = accrue };
        }
        unsafe { (*hands).seen.posed[1 - hand] = true };
    }
}

/// `clear_hand_pose`: the fingers go with their arm again.
pub unsafe fn release(hands: *mut WholeHands, part: u32, [accrue, falloff]: [f32; 2]) {
    let now = unsafe { Playing::of(hands) };
    // One that is not held must not get more motions.
    for hand in super::both_hands::hands_of(part).filter(|hand| now.posed[1 - hand]) {
        unsafe { (*hands).seen.posed[1 - hand] = false };
        let [arm, fingers] = parts_of(hand);
        let model = now.models[hand];
        // A model that plays something may drop what it played before.
        let playing: Vec<Blend> = now.blends(model, arm).map(|blend| unsafe { *blend }).filter(|blend| blend.motion_id != NO_MOTION).collect();
        for like in &playing {
            let blend = now.take_up(model, fingers, like);
            if accrue != 0.0 && !blend.is_null() {
                unsafe { (*blend).accrue = accrue };
            }
        }
        now.weaken(hand, falloff);
    }
}

pub unsafe fn follow(hands: *mut WholeHands, from: u16) {
    unsafe { Playing::of(hands) }.follow(from);
}

/// `set_part_cycle_time`: 1 the left hand, 2 the right one, 0 both and `item`, the model of what the right one holds.
/// `share` of the way, or `time` if it isn't 0
pub unsafe fn set_time(hands: *mut WholeHands, part: u32, share: f32, time: f32, item: Model) {
    let now = unsafe { Playing::of(hands) };
    let set = |model: Model, part: u16| {
        for blend in now.blends(model, part) {
            unsafe { (*blend).time_current = if time != 0.0 { time } else { (*blend).time_total * share } };
        }
    };
    let set_both = |hand: usize, parts: [u16; 2]| parts.into_iter().for_each(|part| set(now.models[hand], part));
    if part == 0 && !item.is_null() {
        set(item, 0);
    }
    if part < 2 {
        set_both(LEFT, parts_of(LEFT));
    }
    match part {
        0 | 2 => set_both(RIGHT, parts_of(RIGHT)),
        3 | 4 => set_both(RIGHT, [part as u16, 4]), // a script may ask for the fingers alone
        _ => {}
    }
}

/// `detach_item_idx`: a hand is empty now. `left_idle` is how the left one holds its item, if it has one.
pub unsafe fn let_go(hands: *mut WholeHands, hand: usize, left_idle: u32) {
    let now = unsafe { Playing::of(hands) };
    match (hand, now.items) {
        (LEFT, [true, _]) => now.follow(2),
        // Or the right hand stays to be seen now and then
        (RIGHT, [_, true]) => {
            for part in [0, 2] {
                now.cycle(now.models[RIGHT], part, left_idle, false, 1.0);
            }
        }
        (LEFT | RIGHT, _) => now.down(hand),
        _ => {}
    }
    if now.items == [false; 2] {
        now.down(RIGHT);
        now.down(LEFT);
    }
}
