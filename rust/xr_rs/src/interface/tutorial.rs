//! The rules for steps of tutorials: when a step began, when it may end, which pictures it shows, and what becomes of the game's
//! clock. [`super::tutorial_run`] has the windows, sounds and scripts. The sums are in [`super::screens`].

use super::screens::{film_start, is_picture_there, is_step_playing, may_end, pause, step_part, step_start, word, Pause, Word};
use crate::math::scalar::max;

/// How a tutorial or a step wants the game's clock while it is there
#[derive(Default, Clone, Copy)]
pub struct Clock {
    needs_pause: bool,
    needs_clock: bool,
    was_paused: bool,
}

impl Clock {
    /// `state` is a word from the layout.
    pub fn new(state: &[u8]) -> Self {
        Clock { needs_pause: word(state) == Word::On, needs_clock: word(state) == Word::Off, was_paused: false }
    }

    pub fn begin(&mut self, is_paused: bool) -> Pause {
        self.was_paused = is_paused;
        pause(self.needs_pause, self.needs_clock, is_paused, true)
    }

    pub fn end(&self) -> Pause {
        pause(self.needs_pause, self.needs_clock, self.was_paused, false)
    }
}

/// A text or picture of a step
struct Picture {
    from: f32,
    length: f32,
    is_there: bool,
}

/// When a step begins and ends
#[derive(Default)]
pub struct Timing {
    pictures: Vec<Picture>,
    /// Actions whose keys do nothing meanwhile
    disabled: Vec<i32>,
    /// In seconds, below zero as long as it has not been drawn
    start: f32,
    length: f32,
    /// The key it waits for, see [`may_end`].
    guard: i32,
    clock: Clock,
    pub(super) pauses_sound: bool,
    pub(super) can_end: bool,
    pub(super) grabs_input: bool,
}

pub const NO_KEY: i32 = -1;

impl Timing {
    pub fn load(&mut self, clock: &[u8], grabs_input: &[u8], length: f32, guard: i32) {
        self.clock = Clock::new(clock);
        self.pauses_sound = self.clock.needs_pause;
        self.grabs_input = matches!(word(grabs_input), Word::On | Word::One);
        self.length = length;
        self.guard = guard;
        self.can_end = guard == NO_KEY;
    }

    pub fn load_film(&mut self, clock: &[u8], can_end: &[u8]) {
        self.clock = Clock::new(clock);
        self.pauses_sound = self.clock.needs_pause;
        self.grabs_input = true;
        self.can_end = word(can_end) == Word::On;
    }

    pub fn disable(&mut self, action: i32) {
        self.disabled.push(action);
    }

    pub fn allows(&self, action: i32) -> bool {
        !self.disabled.contains(&action)
    }

    pub fn add_picture(&mut self, from: f32, length: f32) {
        self.pictures.push(Picture { from, length, is_there: false });
    }

    pub fn begin(&mut self, is_paused: bool) -> Pause {
        self.clock.begin(is_paused)
    }

    pub fn end(&self) -> Pause {
        self.clock.end()
    }

    /// Its time counts from the second time it is drawn.
    pub fn wait_for_drawing(&mut self) {
        self.start = -3.0;
    }

    pub fn draw(&mut self, now: u32) {
        self.start = step_start(self.start, now);
    }

    pub fn is_playing(&self, now: u32) -> bool {
        is_step_playing(self.start, self.length, now)
    }

    pub fn part(&self, now: u32) -> f32 {
        step_part(self.start, self.length, now)
    }

    /// The first picture that comes or goes now, and whether it comes. Ask again until there is none.
    pub fn next_change(&mut self, now: u32) -> Option<(usize, bool)> {
        let start = self.start;
        let is_wrong = |p: &Picture| is_picture_there(start, p.from, p.length, now) != p.is_there;
        let i = self.pictures.iter().position(is_wrong)?;
        let picture = &mut self.pictures[i];
        picture.is_there = !picture.is_there;
        Some((i, picture.is_there))
    }

    /// The key it waits for, any key, or an action without a key.
    pub fn press(&mut self, key: i32) {
        self.can_end |= may_end(self.guard, key);
    }
}

/// When a film begins and ends
#[derive(Default)]
pub struct Film {
    delay: f32,
    start: u32,
    /// Where the sound is, which the film follows
    pub(super) sync: u32,
    pub(super) is_playing: bool,
    /// The film itself has not begun.
    needs_start: bool,
    /// Its windows are not there yet.
    is_delayed: bool,
    pub(super) shows_back: bool,
    pub(super) has_hidden_cursor: bool,
}

/// Whether the windows of a film are there
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Windows {
    Wait,
    /// Only once
    Appear,
    AreThere,
}

/// What a film does in a frame
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FilmStep {
    GoesOn,
    Begins,
    Ends,
}

impl Film {
    pub fn load(&mut self, shows_back: &[u8], delay: f32) {
        self.shows_back = word(shows_back) == Word::On;
        self.delay = max(delay, 0.0);
    }

    pub fn begin(&mut self, now: u32) {
        *self = Film { start: film_start(now, self.delay), sync: 0, is_playing: true, needs_start: true, is_delayed: true, ..*self };
    }

    pub fn has_begun(&self, now: u32) -> bool {
        now >= self.start
    }

    pub fn windows(&mut self, now: u32) -> Windows {
        if !self.has_begun(now) {
            Windows::Wait
        } else if core::mem::take(&mut self.is_delayed) {
            Windows::Appear
        } else {
            Windows::AreThere
        }
    }

    /// `runs`: the sound is heard, or without a sound the film is seen.
    pub fn update(&mut self, runs: bool) -> FilmStep {
        if runs {
            FilmStep::GoesOn
        } else if core::mem::take(&mut self.needs_start) {
            FilmStep::Begins
        } else {
            self.is_playing = false;
            FilmStep::Ends
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_waits_for_its_key_and_drawing() {
        let mut step = Timing::default();
        step.load(b"on", b"off", 2.0, 57);
        step.add_picture(1.0, 1.0);
        step.disable(8);
        assert!(!step.allows(8) && step.allows(9) && !step.grabs_input && step.pauses_sound);
        assert_eq!((step.begin(false), step.end()), (Pause::Stop, Pause::GoOn));
        step.wait_for_drawing();
        step.draw(5000);
        step.draw(5000);
        assert_eq!(step.next_change(5500), None);
        assert_eq!((step.next_change(6500), step.next_change(6500)), (Some((0, true)), None));
        assert_eq!(step.next_change(7500), Some((0, false)));
        assert!(step.is_playing(6900) && !step.is_playing(7000));
        step.press(1);
        assert!(!step.can_end);
        step.press(57);
        step.press(1);
        assert!(step.can_end);
    }

    #[test]
    fn film_comes_begins_and_ends() {
        let mut film = Film::default();
        film.load(b"on", 0.5);
        film.begin(1000);
        assert_eq!((film.windows(1400), film.windows(1500), film.windows(1500)), (Windows::Wait, Windows::Appear, Windows::AreThere));
        assert_eq!((film.update(false), film.update(true), film.is_playing), (FilmStep::Begins, FilmStep::GoesOn, true));
        assert_eq!((film.update(false), film.is_playing), (FilmStep::Ends, false));
        assert!(film.shows_back);
    }
}
