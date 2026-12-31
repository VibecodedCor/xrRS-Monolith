//! Pseudogiants: when one stomps, and what that does to everybody around it: `CPseudoGigant`

use super::burer::thing;
use super::fades;
use crate::math::scalar::clamp;
use crate::mutants::settings;
use core::cell::Cell;

/// `SGigant`
#[repr(C)]
pub struct Giant {
    pub(in crate::mutants) settings: Cell<settings::Gigant>,
    /// When it may stomp again
    pub(in crate::mutants) next_stomp: Cell<u32>,
}

/// What it asks and has done: [`Kind`](crate::mutants::kind::Kind) does it
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GiantAsk {
    ThreatSound,
    /// From, below
    Roll,
    /// How many things are around it?
    Look,
    /// The thing with that number: `burer::thing`
    Thing,
    /// To the thing with that number (float)
    Distance,
    /// Tells scripts that the thing with that number is about to be stomped.
    TellThing,
    /// Number, power (float)
    HitThing,
    /// Number
    Push,
    ShowStomp,
    /// `mod actor`, if that is the enemy
    Actor,
    /// (float)
    ActorDistance,
    /// Power (float)
    HitActor,
}

/// Its two numbers go with a question.
#[derive(Clone, Copy)]
pub struct Host<'a>(pub &'a dyn Fn(GiantAsk, u32, u32) -> u32);

impl Host<'_> {
    fn ask(self, what: GiantAsk, a: u32, b: u32) -> u32 {
        (self.0)(what, a, b)
    }
    fn number(self, what: GiantAsk) -> u32 {
        self.ask(what, 0, 0)
    }
    fn number_of(self, what: GiantAsk, a: u32) -> u32 {
        self.ask(what, a, 0)
    }
    fn float_of(self, what: GiantAsk, a: u32) -> f32 {
        f32::from_bits(self.ask(what, a, 0))
    }
    fn act(self, what: GiantAsk, a: u32) {
        self.ask(what, a, 0);
    }
}

/// `EStomped`: what the enemy is like
mod actor {
    pub const IS_ENEMY: u32 = 1;
    pub const JUMPS: u32 = 1 << 1;
    pub const FALLS: u32 = 1 << 2;
}

impl Giant {
    /// `check_start_conditions`: with an enemy so far away, or with none
    pub fn may_stomp(&self, now: u32, enemy: Option<f32>) -> bool {
        let [nearest, farthest] = self.settings.get().distance;
        self.next_stomp.get() <= now && enemy.is_some_and(|distance| !(distance > farthest || distance < nearest))
    }

    /// `on_activate_control`
    pub fn begin(&self, now: u32, game: Host) {
        game.act(GiantAsk::ThreatSound, 0);
        let [least, most] = self.settings.get().delay;
        self.next_stomp.set(now.wrapping_add(game.ask(GiantAsk::Roll, least, most)));
        for i in 0..game.number(GiantAsk::Look) {
            if game.number_of(GiantAsk::Thing, i) & thing::IS_OTHER != 0 {
                game.act(GiantAsk::TellThing, i);
            }
        }
    }

    /// `on_threaten_execute`
    pub fn stomp(&self, hits_things: bool, misses_falling: bool, game: Host) {
        for i in 0..game.number(GiantAsk::Look) {
            if hits_things && game.number_of(GiantAsk::Thing, i) & thing::IS_OTHER != 0 {
                let power = self.power(game.float_of(GiantAsk::Distance, i));
                game.ask(GiantAsk::HitThing, i, power.to_bits());
            }
            // Whoever has just died of that has a body now.
            if thing::is_pushed(game.number_of(GiantAsk::Thing, i)) {
                game.act(GiantAsk::Push, i);
            }
        }
        game.act(GiantAsk::ShowStomp, 0);

        let enemy = game.number(GiantAsk::Actor);
        let is = |what| enemy & what != 0;
        if is(actor::IS_ENEMY) && !is(actor::JUMPS) && !(misses_falling && is(actor::FALLS)) {
            let power = self.power(game.float_of(GiantAsk::ActorDistance, 0));
            game.act(GiantAsk::HitActor, power.to_bits());
        }
    }

    /// From 0 to 1
    fn power(&self, distance: f32) -> f32 {
        let s = self.settings.get();
        clamp(fades(s.kick_damage, distance, s.distance[1]), 0.0, 1.0)
    }
}

/// `event_on_step`: how much a step shakes the camera of the player so far away, or 0
pub fn step(distance: f32) -> f32 {
    const FARTHEST: f32 = 60.0;
    if distance < FARTHEST {
        (FARTHEST - distance) / (1.2 * FARTHEST)
    } else {
        0.0
    }
}
