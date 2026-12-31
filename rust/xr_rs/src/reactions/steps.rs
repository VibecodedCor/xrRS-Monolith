//! Footsteps: when a foot comes down while an animation plays, and what is heard of it.
//! `CStepManager`. C++ knows the ground, the sounds and the model, and Rust all the rest.

use crate::game_sound::item;
use crate::math::{random::Shared, scalar, Vec3};
use crate::num::{atof, atoi};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use std::collections::HashMap;

pub const MOST_LEGS: usize = 4;
/// `BI_NONE`
pub const NO_BONE: u16 = 0xffff;

/// What the steps ask of the game, in the order of `XrRsStepsAsk`.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    /// Is there something under the feet? Everything after this is about that ground.
    LookAtGround,
    IsOnGround,
    IsPlayer,
    /// (power) Does the script for the player's steps let it be heard?
    DoesScriptAllow,
    /// (power, is on the ground) An NPC has made a step.
    TellNpc,
    SoundCount,
    /// Is it the ground of the last sound? It is from now on.
    IsSameGround,
    /// (number, power)
    PlaySound,
    DustCount,
    /// (number, bone of the foot)
    RaiseDust,
    /// `event_on_step`
    Shake,
}

/// `xr_rs_rules::Host`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Game {
    pub ctx: *mut c_void,
    pub ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Ask, a: u32, b: u32) -> u32,
}

impl Game {
    fn ask(self, what: Ask, a: u32, b: u32) -> u32 {
        // SAFETY: whoever hands over a `Game` lets it be asked until the call is over.
        unsafe { (self.ask)(self.ctx, what, a, b) }
    }
    fn is(self, what: Ask) -> bool {
        self.ask(what, 0, 0) != 0
    }
}

/// `CBlend`: how the animation plays
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Playing {
    pub length: f32,
    pub speed: f32,
    pub stops_at_end: u32,
}

/// Where somebody is and who looks on
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Moment {
    pub place: Vec3,
    pub camera: Vec3,
    /// How far away steps are heard, and their dust is seen
    pub heard: f32,
    pub seen: f32,
    pub now: u32,
}

/// `SStepParam`: when each foot comes down in an animation, as part of a round, and how strongly
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Walk {
    rounds: u8,
    feet: [(f32, f32); MOST_LEGS],
}

/// `CStepManager`. What it asks the game may start another animation, so nothing is held meanwhile.
pub struct Steps {
    legs: Cell<usize>,
    walks: RefCell<HashMap<u32, Walk>>,
    bones: Cell<[u16; MOST_LEGS]>,
    /// None while an animation without steps plays
    walk: Cell<Option<Walk>>,
    started: Cell<u32>,
    round: Cell<u32>,
    done_in: Cell<[Option<u32>; MOST_LEGS]>,
    last_sound: Cell<u32>,
}

impl Default for Steps {
    fn default() -> Self {
        Steps {
            legs: Cell::new(0),
            walks: RefCell::default(),
            bones: Cell::new([NO_BONE; MOST_LEGS]),
            walk: Cell::new(None),
            started: Cell::new(0),
            round: Cell::new(1),
            done_in: Cell::default(),
            last_sound: Cell::new(NO_SOUND),
        }
    }
}

impl Steps {
    pub fn set_legs(&self, count: usize) {
        self.legs.set(count.min(MOST_LEGS));
    }

    /// A line of a mutant's `step_params`: the rounds in the animation, and for each foot when it comes down and how strongly.
    /// Of two lines for one animation the later one counts. False if there are no rounds.
    pub fn learn(&self, motion: Option<u32>, line: &[u8]) -> bool {
        let part = |i| item(line, i, line.len() + 1);
        let mut walk = Walk { rounds: atoi(part(0)) as u8, ..Walk::default() };
        for (i, foot) in walk.feet.iter_mut().enumerate().take(self.legs.get()) {
            *foot = (atof(part(1 + i * 2)) as f32, atof(part(2 + i * 2)) as f32);
        }
        if let Some(motion) = motion {
            self.walks.borrow_mut().insert(motion, walk);
        }
        walk.rounds != 0
    }

    /// Another model, and no animation
    pub fn forget_feet(&self) {
        self.bones.set([NO_BONE; MOST_LEGS]);
        self.started.set(0);
    }

    /// A line of `foot_bones`
    pub fn set_foot(&self, name: &[u8], bone: u16) {
        const NAMES: [&[u8]; MOST_LEGS] = [b"front_left", b"front_right", b"back_right", b"back_left"];
        if let Some(foot) = NAMES.iter().position(|&n| n == name) {
            let mut bones = self.bones.get();
            bones[foot] = bone;
            self.bones.set(bones);
        }
    }

    /// `on_animation_start`
    pub fn start(&self, motion: u32, now: u32) {
        self.started.set(now);
        self.walk.set(self.walks.borrow().get(&motion).copied());
        self.first_round();
    }

    fn first_round(&self) {
        self.round.set(1);
        self.done_in.set([None; MOST_LEGS]);
    }

    /// `update`
    pub fn update(&self, playing: &Playing, moment: &Moment, random: &Shared, game: Game) {
        let Some(walk) = self.walk.get() else { return };
        let near = |most| is_near(moment.place, moment.camera, most);
        let (is_heard, is_seen) = (near(moment.heard), near(moment.seen));
        let round_time = round_time(playing.length, playing.speed, walk.rounds as u32);
        let mut has_looked = false;
        for (i, &(part, power)) in walk.feet.iter().enumerate().take(self.legs.get()) {
            let round = self.round.get();
            if !is_due(self.done_in.get()[i], round, comes_down_at(self.started.get(), round_time, round, part), moment.now) {
                continue;
            }
            if !has_looked && !game.is(Ask::LookAtGround) {
                break;
            }
            has_looked = true;
            if is_heard && game.is(Ask::IsOnGround) {
                self.sound(power, random, game);
            }
            if is_seen {
                let count = game.ask(Ask::DustCount, 0, 0);
                if count != 0 {
                    game.ask(Ask::RaiseDust, random.rand_i_range(0, count as i32) as u32, self.bones.get()[i] as u32);
                }
            }
            game.ask(Ask::Shake, 0, 0);
            let mut done_in = self.done_in.get();
            done_in[i] = Some(self.round.get());
            self.done_in.set(done_in);
        }
        self.round.set(next_round(self.round.get(), walk.rounds as u32, self.started.get(), moment.now, round_time));
        if let Some(again) = starts_again(self.started.get(), playing.length, playing.speed, playing.stops_at_end != 0, moment.now) {
            self.started.set(again);
            self.first_round();
        }
    }

    fn sound(&self, power: f32, random: &Shared, game: Game) {
        let is_player = game.is(Ask::IsPlayer);
        if !is_player || game.ask(Ask::DoesScriptAllow, power.to_bits(), 0) != 0 {
            let count = game.ask(Ask::SoundCount, 0, 0);
            if count != 0 {
                let next = next_sound(self.last_sound.get(), game.is(Ask::IsSameGround), count, random);
                self.last_sound.set(next);
                game.ask(Ask::PlaySound, next, power.to_bits());
            }
        }
        if !is_player {
            game.ask(Ask::TellNpc, power.to_bits(), 0);
        }
    }
}

/// Seconds that one round of steps takes, of several in an animation.
fn round_time(length: f32, speed: f32, rounds: u32) -> f32 {
    length / speed / rounds as f32
}

/// When a foot comes down. `round` starts at 1, `part` says when in the round.
fn comes_down_at(started: u32, round_time: f32, round: u32, part: f32) -> u32 {
    let before = round_time * (round as i32 - 1) as f32;
    started.wrapping_add((1000.0 * (before + round_time * part)) as i64 as u32)
}

/// Whether a foot comes down now. Each one does so once in a round.
fn is_due(done_in: Option<u32>, round: u32, at: u32, now: u32) -> bool {
    done_in != Some(round) && at <= now
}

/// Which round it is now.
fn next_round(round: u32, rounds: u32, started: u32, now: u32, round_time: f32) -> u32 {
    if round >= rounds {
        return round;
    }
    let part = scalar::trunc(now.wrapping_sub(started) as f32 / (1000.0 * round_time)) as u8;
    1u8.wrapping_add(part) as u32
}

/// When an animation that goes on and on has started again, or nothing if it still plays.
fn starts_again(started: u32, length: f32, speed: f32, stops_at_end: bool, now: u32) -> Option<u32> {
    let end = started.wrapping_add((length / speed * 1000.0) as i64 as u32);
    (!stops_at_end && end < now).then_some(end)
}

/// Whether somebody is near enough to hear a step, or see its dust.
fn is_near(place: Vec3, camera: Vec3, most: f32) -> bool {
    place.distance_to(camera) < most
}

/// No step was heard yet.
const NO_SOUND: u32 = 0xff;

/// `material_sound::play_next`: which of `count` sounds is played, never the same twice in a row.
fn next_sound(last: u32, same_ground: bool, count: u32, random: &Shared) -> u32 {
    let next = if !same_ground || last == NO_SOUND {
        random.rand_i_range(0, count as i32) as u32
    } else {
        (last + 1 + random.rand_i_range(0, count as i32 - 1) as u32) % count
    };
    next & 0xff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_rounds() {
        // Two seconds, twice as fast
        let time = round_time(2.0, 2.0, 2);
        assert_eq!(time, 0.5);
        assert_eq!((comes_down_at(100, time, 1, 0.5), comes_down_at(100, time, 2, 0.5)), (350, 850));
        assert!(is_due(None, 1, 350, 350) && !is_due(None, 1, 350, 349) && !is_due(Some(1), 1, 350, 400));
        assert!(is_due(Some(1), 2, 850, 900));
        assert_eq!((next_round(1, 2, 100, 599, time), next_round(1, 2, 100, 600, time), next_round(2, 2, 100, 900, time)), (1, 2, 2));
        assert_eq!((starts_again(100, 2.0, 2.0, false, 1100), starts_again(100, 2.0, 2.0, false, 1101)), (None, Some(1100)));
        assert_eq!(starts_again(100, 2.0, 2.0, true, 5000), None);
    }

    #[test]
    fn never_the_same_sound_twice() {
        let random = Shared::new(7);
        let mut last = NO_SOUND;
        for _ in 0..100 {
            let next = next_sound(last, true, 3, &random);
            assert!(next < 3 && next != last);
            last = next;
        }
        assert_eq!(next_sound(0, true, 1, &random), 0);
    }
}
