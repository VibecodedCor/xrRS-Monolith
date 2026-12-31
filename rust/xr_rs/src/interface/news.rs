//! Which day the page of news on the PDA shows, which news belong there, and which of them still wait for their line. The page itself
//! is in [`super::news_page`], and the sums are in [`super::pda`].

use super::pda::{batch, day, day_after, day_before, is_listed, key, sort_news, Key};

#[derive(Default)]
pub struct News {
    /// Places in the player's list of news. The last one is next.
    waiting: Vec<u32>,
    /// The first day of the game, and the day that is shown.
    start: u64,
    shown: u64,
    needs_reload: bool,
    holds_control: bool,
}

impl News {
    pub fn start_at(&mut self, time: u64) {
        self.start = day(time, 0);
    }
    /// The day that is shown
    pub fn day(&self) -> u64 {
        self.shown
    }
    pub fn needs_reload(&self) -> bool {
        self.needs_reload
    }
    pub fn reload(&mut self) {
        self.needs_reload = true;
    }

    /// The page is opened or closed.
    pub fn show(&mut self, is_shown: bool, now: u64) {
        self.holds_control = false;
        if is_shown {
            self.shown = day(now, 0);
            self.needs_reload = true;
        }
    }

    pub fn turn(&mut self, forwards: bool, now: u64) {
        let to = if forwards { day_after(self.shown, now) } else { day_before(self.shown, self.start) };
        self.needs_reload |= to != self.shown;
        self.shown = to;
    }

    /// What a key does that was just pressed or let go. Anything but a key of this page lets go of the control key.
    pub fn key(&mut self, pressed: i32, is_press: bool) -> Key {
        let does = if is_press { key(pressed, self.holds_control) } else { Key::Other };
        match does {
            Key::Control => self.holds_control = true,
            Key::Other => self.holds_control = false,
            _ => (),
        }
        does
    }

    /// What a key does that is still pressed
    pub fn held_key(&self, held: i32) -> Key {
        match key(held, self.holds_control) {
            Key::Control => Key::Other,
            does => does,
        }
    }

    pub fn forget(&mut self) {
        self.waiting.clear();
        self.needs_reload = false;
    }

    /// Chooses the news of the day. `order` gets the places of all news, sorted by their times, and `waiting` counts in that
    /// order. Returns whether any news has to move for it.
    pub fn choose(&mut self, times: &[u64], kinds: &[u32], shows: [bool; 2], order: &mut [u32]) -> bool {
        self.forget();
        sort_news(times, false, order);
        let next_day = day(self.shown, 1);
        let is_here = |&i: &u32| is_listed(kinds[i as usize], times[i as usize], self.shown, next_day, shows);
        self.waiting.extend((0..).zip(&*order).filter(|(_, i)| is_here(i)).map(|(place, _)| place));
        !order.is_sorted()
    }

    /// Takes the news that get their line in this frame. Returns how many places it wrote.
    pub fn take(&mut self, to: &mut [u32; 20]) -> u32 {
        let count = batch(self.waiting.len() as u32);
        for (to, place) in to.iter_mut().zip(self.waiting.drain(self.waiting.len() - count as usize..).rev()) {
            *to = place;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1000;

    #[test]
    fn newest_come_first_in_batches() {
        let mut page = News::default();
        page.show(true, 3 * DAY + 5);
        let times: Vec<u64> = (0..30).map(|i| 3 * DAY + 100 - i).chain([DAY]).collect();
        let mut kinds = vec![0; 31];
        kinds[0] = 1;
        let mut order = [0; 31];
        assert!(page.choose(&times, &kinds, [true, false], &mut order));
        assert_eq!((order[0], order[1], order[30]), (30, 29, 0));
        assert!(!page.needs_reload);
        let mut to = [0; 20];
        assert_eq!((page.take(&mut to), to[0], to[19]), (20, 29, 10));
        assert_eq!((page.take(&mut to), to[0], to[8]), (9, 9, 1));
        assert_eq!(page.take(&mut to), 0);
    }

    #[test]
    fn days_and_keys() {
        let mut page = News { start: DAY, ..News::default() };
        page.show(true, 2 * DAY + 5);
        page.forget();
        page.turn(true, 2 * DAY + 5);
        assert!(!page.needs_reload);
        page.turn(false, 0);
        assert!(page.needs_reload && page.shown == DAY);
        assert_eq!(page.key(0x1D, true), Key::Control);
        assert_eq!(page.held_key(0xC9), Key::Begin);
        assert_eq!(page.held_key(0x1D), Key::Other);
        assert_eq!(page.key(0xC9, false), Key::Other);
        assert_eq!(page.key(0xC9, true), Key::PageUp);
    }
}
