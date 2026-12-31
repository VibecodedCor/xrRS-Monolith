//! The animations of the whole body, the legs and the torso, and the moments of an animation that somebody waits for,
//! such as that of a hit: `CControlAnimation`

use super::act::Signal;
use super::host::Ask;
use super::{event, Animation, Game, Motion, Played, NO_MOTION};
use crate::mutants::control::{animation_share, has_event, next_event, place_in_cycle, Event};
use core::cell::{Cell, RefCell};
use core::ptr::null_mut;

/// `CBlend`, as far as it is needed here
#[repr(C)]
pub(in crate::mutants) struct Blend {
    amount: f32,
    pub time: Cell<f32>,
    pub length: Cell<f32>,
    of_the_model: [u32; 6],
    pub speed: Cell<f32>,
    is_playing: i32,
    calls_at_end: i32,
    stops_at_end: Cell<i32>,
}

impl Blend {
    fn is_cycle(&self) -> bool {
        self.stops_at_end.get() == 0
    }
}

#[derive(Default)]
pub(super) struct Tracks {
    is_frozen: Cell<bool>,
    /// How fast they went before the order of a speed, or before they froze
    speeds: [Cell<f32>; 3],
    signals: RefCell<Vec<(Motion, Vec<Event>)>>,
}

const WHOLE: usize = 0;
const LEGS: usize = 1;
const TORSO: usize = 2;
const ENDS: [u32; 3] = [event::ANIMATION_END, event::LEGS_END, event::TORSO_END];

impl Played {
    fn new() -> Self {
        Played { blend: null_mut::<Blend>().into(), is_actual: true.into(), started: 0.into(), motion: NO_MOTION.into() }
    }

    fn blend(&self) -> Option<&Blend> {
        // SAFETY: C++ promises that it lives while the animation plays.
        unsafe { self.blend.get().as_ref() }
    }

    fn reset(&self) {
        self.motion.set(NO_MOTION);
        self.blend.set(null_mut());
        self.is_actual.set(true);
        self.started.set(0);
    }
}

impl Animation {
    pub fn new() -> Self {
        Animation { speed: (-1.0).into(), whole: Played::new(), legs: Played::new(), torso: Played::new() }
    }

    fn parts(&self) -> [&Played; 3] {
        [&self.whole, &self.legs, &self.torso]
    }

    /// `reset_data`
    pub fn reset(&self) {
        self.parts().into_iter().for_each(Played::reset);
        self.speed.set(-1.0);
    }

    /// How long the one that plays takes
    pub fn time(&self) -> Option<f32> {
        self.whole.blend().map(|blend| blend.length.get() / blend.speed.get())
    }
}

impl Tracks {
    /// `add_anim_event`. Another one at about the same time is none.
    pub fn add_signal(&self, motion: Motion, share: f32, id: u32) {
        let mut signals = self.signals.borrow_mut();
        let place = signals.iter().position(|s| s.0 == motion).unwrap_or_else(|| {
            signals.push((motion, Vec::new()));
            signals.len() - 1
        });
        let events = &mut signals[place].1;
        if !has_event(events, share) {
            events.push(Event { share, id, is_over: false });
        }
    }

    fn with_signals<T>(&self, motion: Motion, f: impl FnOnce(&mut [Event]) -> T) -> Option<T> {
        self.signals.borrow_mut().iter_mut().find(|s| s.0 == motion).map(|s| f(&mut s.1))
    }
}

impl Game<'_> {
    /// `reinit`
    pub(super) fn begin_tracks(self) {
        let tracks = &self.own.tracks;
        self.own.animation.reset();
        self.host.act(Ask::FindModel, 0);
        tracks.signals.borrow_mut().clear();
        self.own.ended.iter().for_each(|ended| ended.set(false));
        tracks.is_frozen.set(false);
    }

    /// `update_frame`
    pub fn play_tracks(self) {
        if self.own.tracks.is_frozen.get() {
            return;
        }
        self.host.act(Ask::MoveTracks, 0);
        self.tell_ends();
        self.start_new_ones();
        [WHOLE, TORSO, LEGS].into_iter().for_each(|n| self.tell_signals(n));
    }

    /// `check_callbacks`
    fn tell_ends(self) {
        for (ended, end) in self.own.ended.iter().zip(ENDS) {
            if ended.get() {
                self.tell(end);
                ended.set(false);
            }
        }
    }

    /// `play`
    fn start_new_ones(self) {
        let tracks = &self.own.tracks;
        let orders = &self.own.animation;
        for (n, played) in orders.parts().into_iter().enumerate() {
            if played.is_actual.get() {
                continue;
            }
            self.start_one(n);
            if let (WHOLE, Some(blend)) = (n, played.blend()) {
                tracks.speeds[WHOLE].set(blend.speed.get());
            }
        }
        if let Some(blend) = orders.whole.blend() {
            let wanted = orders.speed.get();
            blend.speed.set(if wanted > 0.0 { wanted } else { tracks.speeds[WHOLE].get() });
        }
    }

    /// `play_part`: if both the old and the new one are cycles, it goes on at the same place.
    fn start_one(self, n: usize) {
        let tracks = &self.own.tracks;
        let played = self.own.animation.parts()[n];
        let place = played.blend().filter(|blend| blend.is_cycle()).map_or(-1.0, |blend| place_in_cycle(blend.time.get(), blend.length.get()));
        let motion = played.motion.get();
        played.blend.set(self.host.start_motion(motion, n as u32));
        if let Some(blend) = played.blend().filter(|blend| place > 0.0 && blend.is_cycle()) {
            blend.time.set(blend.length.get() * place);
        }
        played.started.set(self.host.now);
        played.is_actual.set(true);
        self.tell(event::ANIMATION_START);
        if played.motion.get() != self.own.animation.torso.motion.get() && played.blend().is_some() {
            self.host.step_with(played.motion.get(), played.blend.get());
        }
        tracks.with_signals(played.motion.get(), |events| events.iter_mut().for_each(|event| event.is_over = false));
    }

    /// `check_events`
    fn tell_signals(self, n: usize) {
        let tracks = &self.own.tracks;
        let played = self.own.animation.parts()[n];
        let motion = played.motion.get();
        let Some(blend) = played.blend().filter(|_| motion != NO_MOTION && played.is_actual.get()) else { return };
        let share = animation_share(self.host.now, played.started.get(), blend.length.get(), blend.speed.get());
        let mut from = 0;
        while let Some(Some((place, event))) = tracks.with_signals(motion, |events| {
            let place = next_event(events, from, share)?;
            events[place].is_over = true;
            Some((place, events[place]))
        }) {
            let signal = Signal { motion: played.motion.get(), share: event.share, id: event.id };
            // SAFETY: that is what goes with it.
            unsafe { self.tell_with(event::ANIMATION_SIGNAL, (&raw const signal).cast()) };
            from = place + 1;
        }
    }

    /// `freeze`, `unfreeze`
    pub(super) fn freeze(self, on: bool) {
        let tracks = &self.own.tracks;
        if tracks.is_frozen.replace(on) == on {
            return;
        }
        for (played, before) in self.own.animation.parts().into_iter().zip(&tracks.speeds) {
            let Some(blend) = played.blend() else { continue };
            if on {
                before.set(blend.speed.replace(0.0));
            } else {
                blend.speed.set(before.get());
            }
        }
    }

    /// `restart`: the model is another one now.
    pub(super) fn restart_tracks(self) {
        self.host.act(Ask::FindModel, 0);
        for (n, played) in self.own.animation.parts().into_iter().enumerate() {
            let Some(time) = played.blend().map(|blend| blend.time.get()) else { continue };
            played.blend.set(self.host.start_motion(played.motion.get(), n as u32));
            if let Some(blend) = played.blend() {
                blend.time.set(time);
            }
        }
    }
}
