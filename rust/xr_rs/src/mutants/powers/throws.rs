//! How a poltergeist lifts things and throws them at the actor: `CPolterTele`

use super::ghost::Ghost;
use super::is_over;
use crate::handles::Sound;
use crate::mutants::body::{between, flight_time};
use crate::mutants::controls::host::{Ask, Place, Somebody};
use crate::mutants::kind::{noise, sound, Call, Deed, Hits, Liftable, Player, Raising};
use crate::mutants::settings;
use core::cell::Cell;
use core::ptr::null;

/// `CPolterTele::ETeleState`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Raises,
    Holds,
    Throws,
    Waits,
}

pub struct Throws {
    settings: settings::Tele,
    /// They are in memory before they are needed.
    _sounds: [Sound; 2],
    state: Cell<State>,
    since: Cell<u32>,
    /// How long until the next thing
    next: Cell<u32>,
}

impl Throws {
    pub fn new(settings: settings::Tele) -> Throws {
        let sounds = [settings.hold_sound, settings.throw_sound].map(|name| sound(name, noise::WORLD));
        Throws { settings, _sounds: sounds, state: State::Waits.into(), since: 0.into(), next: 0.into() }
    }

    fn enter(&self, state: State, now: u32) {
        self.state.set(state);
        self.since.set(now);
    }

    /// The next one comes after half the time and a random part of the other half.
    fn pause(&self, time: u32, call: &Call) {
        self.since.set(call.host.now);
        self.next.set((time / 2).wrapping_add(call.host.number(Ask::Roll, time / 2, 0)));
    }

    /// `update_schedule`: raises thing after thing, holds them all for a while and throws them.
    pub fn update(&self, ghost: &Ghost, call: &Call) {
        let (s, now) = (&self.settings, call.host.now);
        if !call.host.is(Ask::IsAlive, 0) || ghost.ignores_actor() {
            return;
        }
        let Some(actor) = call.player() else { return };
        let is_far = actor.place.distance_to(call.host.place()) > s.distance;
        if is_far || ghost.is_unaware() {
            return;
        }
        match self.state.get() {
            State::Raises => {
                if is_over(self.since.get(), self.next.get(), now) {
                    if !self.raise(&actor, call) {
                        self.state.set(State::Holds);
                    }
                    self.pause(s.between_raised, call);
                }
                if call.ask(Deed::LiftedCount, 0, 0) >= s.count {
                    self.enter(State::Holds, now);
                }
            }
            State::Holds => {
                if self.since.get().wrapping_add(s.hold_time) > now {
                    return;
                }
                self.enter(State::Throws, now);
                self.next.set(0);
                self.throw(&actor, call);
            }
            State::Throws => self.throw(&actor, call),
            State::Waits if is_over(self.since.get(), s.wait_time, now) => {
                self.next.set(0);
                self.state.set(State::Raises);
            }
            State::Waits => {}
        }
    }

    /// `tele_fire_objects`: the first one that is still up
    fn throw(&self, actor: &Player, call: &Call) {
        let (s, now) = (&self.settings, call.host.now);
        if is_over(self.since.get(), self.next.get(), now) {
            let mut thing: Somebody = null();
            call.tells(Deed::FirstLifted, &mut thing);
            if !thing.is_null() {
                let time = flight_time(call.host.place_of(Place::Feet, thing), actor.head, s.fly_speed);
                call.throw(thing, actor.head, time, Hits::Hurts(s.damage));
            }
            self.pause(s.between_things, call);
        }
        if call.ask(Deed::LiftedCount, 0, 0) == 0 {
            self.enter(State::Waits, now);
        }
    }

    /// `tele_raise_objects`: the thing that is nearest to the actor
    fn raise(&self, actor: &Player, call: &Call) -> bool {
        let s = &self.settings;
        let here = call.host.place();
        let mut best: Option<(f32, Somebody)> = None;
        for around in [actor.place, here, between(here, actor.place)] {
            for i in 0..call.at(Deed::Look, s.radius.to_bits(), 0, around) {
                if may_lift(i, s, actor, call) {
                    let distance = f32::from_bits(call.at(Deed::ThingDistance, i, 0, actor.place));
                    if best.is_none_or(|(nearest, _)| distance < nearest) {
                        let mut thing: Somebody = null();
                        call.tells_of(Deed::WhichThing, i, &mut thing);
                        best = Some((distance, thing));
                    }
                }
            }
        }
        if let Some((_, thing)) = best {
            call.raise(&Raising {
                speed: s.raise_speed,
                height: s.height,
                time: s.keep_time,
                rotates: false,
                is_grenade: false,
                hold_sound: s.hold_sound,
                throw_sound: s.throw_sound,
            }, thing);
        }
        best.is_some()
    }
}

/// `tele_find_objects`: is it a thing that it can lift and throw at the actor?
fn may_lift(i: u32, s: &settings::Tele, actor: &Player, call: &Call) -> bool {
    let what = Liftable::of(call.ask(Deed::WhatIs, i, 0));
    if what.is_too_much() {
        return false;
    }
    let mass = f32::from_bits(call.ask(Deed::MassOf, i, 0));
    if mass < s.min_mass || mass > s.max_mass || !what.is_free() {
        return false;
    }
    let sees = |place| call.at(Deed::Sees, i, 0, place) != 0;
    sees(actor.center) || sees(actor.head)
}
