//! What the maps of the PDA and the minimap remember. A [`super::map_view::View`] has a [`State`], that of a level a [`Level`] too,
//! and [`super::map_window`] has the [`Flight`]: how far it is zoomed, and the way to where it should be. The sums are in
//! [`super::map`].

use super::map::{glide, glide_time, is_near_view, middle, under_cursor, zoom_to, Map};
use crate::math::scalar::similar;
use crate::math::{Rect, Vec2};

/// What `CUICustomMap` remembered
#[derive(Clone, Copy, Debug)]
pub struct State {
    /// The part of the world that it shows, in metres.
    pub bound: Rect,
    /// On the screen: what is seen of it.
    pub work: Rect,
    /// Pixels for a metre, only for the global map.
    pub least_zoom: f32,
    pub most_zoom: f32,
    /// Its window is a circle.
    pub is_round: bool,
    /// It turns with the player.
    pub turns: bool,
    /// Its window is a few hundredths of a unit wide, so nothing in it goes to whole units.
    pub is_fine: bool,
}

impl Default for State {
    fn default() -> Self {
        let none = Rect::default();
        State { bound: none, work: none, least_zoom: 1.0, most_zoom: 1.0, is_round: false, turns: false, is_fine: false }
    }
}

/// `XrRsMapStand`: how the window of a map stands. It belongs to the tree of windows and to the picture.
#[repr(C)]
#[derive(Clone, Debug, Default)]
pub struct Stand {
    /// In its parent window.
    pub place: Rect,
    /// The point around which it turns, from its corner.
    pub pivot: Vec2,
    pub heading: f32,
    pub kx: f32,
    /// It has a heading.
    pub turns: u32,
}

impl State {
    pub fn map(&self, s: &Stand) -> Map {
        Map { place: s.place, bound: self.bound, work: self.work, pivot: s.pivot, heading: s.heading, kx: s.kx, turns: s.turns }
    }
}

/// What `CUILevelMap` remembered besides
#[derive(Clone, Copy, Debug, Default)]
pub struct Level {
    /// On the global map.
    pub place: Rect,
    /// The zoom at which its name disappears. 0: never.
    pub label_until: f32,
    pub label_offset: Vec2,
}

impl Level {
    /// Where its window is in the global map's.
    pub fn on_global(&self, global: &Map) -> Rect {
        let (lt, rb) = (global.place_on_global(self.place.lt()), global.place_on_global(self.place.rb()));
        Rect::new(lt.x, lt.y, rb.x, rb.y)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Doing {
    Nothing,
    Resting,
    Gliding,
    /// The target is far away, so the map gets small first.
    Shrinking,
}

/// The zoom and the glide of the PDA's map
pub struct Flight {
    /// The zoom that it should have.
    pub zoom: f32,
    /// How far a key moves the map.
    pub step: f32,
    /// The point of the global map that should be in the middle.
    pub center: Vec2,
    /// Where the player was when the map went to them last.
    pub player: Vec2,
    /// The place of the global map at the end of the glide, its zoom there, and when that is.
    to: Rect,
    to_zoom: f32,
    end: f32,
    doing: Doing,
    /// Nothing is left to do.
    is_settled: bool,
    /// The target has come near the window.
    is_seen: bool,
    has_arrived: bool,
}

/// The global map and the window through which it is seen, both on the screen.
pub struct Sight {
    pub map: Map,
    pub corner: Vec2,
    pub view: Rect,
}

impl Sight {
    /// The point of the global map in the middle of the window.
    pub fn middle(&self) -> Vec2 {
        middle(&self.view, self.corner, self.map.zoom())
    }

    /// The point of the global map under the cursor, with a minus.
    pub fn under_cursor(&self, cursor: Vec2) -> Vec2 {
        under_cursor(cursor, self.view.lt(), self.corner, self.map.work.lt(), self.map.zoom())
    }
}

impl Default for Flight {
    fn default() -> Self {
        Flight {
            zoom: 1.0,
            step: 10.0,
            center: Vec2::ZERO,
            player: Vec2::ZERO,
            to: Rect::default(),
            to_zoom: 1.0,
            end: 0.0,
            doing: Doing::Nothing,
            is_settled: false,
            is_seen: false,
            has_arrived: false,
        }
    }
}

impl Flight {
    pub fn set_zoom(&mut self, zoom: f32, global: &State) {
        self.zoom = if zoom < global.least_zoom {
            global.least_zoom
        } else if zoom > global.most_zoom {
            global.most_zoom
        } else {
            zoom
        };
    }

    /// `ResetActionPlanner`: it sets off to a point of the global map.
    pub fn go_to(&mut self, center: Vec2) {
        self.center = center;
        (self.is_settled, self.is_seen, self.has_arrived) = (false, false, false);
    }

    /// The map was moved by hand and stays there.
    pub fn stay(&mut self, sight: &Sight) {
        self.center = sight.middle();
        (self.is_settled, self.is_seen, self.has_arrived) = (true, false, false);
    }

    /// `UpdateZoom`: one step of the zoom. With a cursor it goes towards that point or away from it. Returns whether
    /// the zoom changed.
    pub fn zoom_step(&mut self, global: &State, sight: &Sight, zoom_in: bool, cursor: Option<Vec2>) -> bool {
        const STEP: f32 = 1.2;
        let before = self.zoom;
        self.set_zoom(if zoom_in { before * STEP } else { before / STEP }, global);
        if similar(before, self.zoom, crate::math::EPS) {
            return false;
        }
        let middle = sight.middle();
        self.go_to(cursor.map_or(middle, |c| zoom_to(middle, sight.under_cursor(c).mul(-1.0), zoom_in)));
        true
    }

    /// The player has gone on since the map went to them.
    pub fn has_walked(&self, player: Vec2) -> bool {
        const FAR: f32 = 3.0;
        player.distance_to(self.player) > FAR
    }

    fn set_off(&mut self, sight: &Sight, now: f32) {
        let (to, dist) = sight.map.open(self.center, sight.view.size(), self.to_zoom);
        self.to = to;
        self.end = now + glide_time(dist, sight.map.zoom().x, self.to_zoom);
    }

    /// Once a frame: the next place of the global map, if it is on its way. `frame` is how long the last one took, in
    /// seconds as `now`.
    pub fn update(&mut self, sight: &Sight, least_zoom: f32, now: f32, frame: f32) -> Option<Rect> {
        const SHRINK_TIME: f32 = 0.5;
        if !self.is_settled && !self.is_seen {
            self.is_seen = is_near_view(self.center, sight.corner, sight.map.zoom(), &sight.view);
        }
        let next = if !self.is_settled && !self.is_seen {
            Doing::Shrinking
        } else if !self.is_settled && !self.has_arrived {
            Doing::Gliding
        } else {
            Doing::Resting
        };
        let is_new = core::mem::replace(&mut self.doing, next) != next;
        if next == Doing::Resting {
            (self.is_settled, self.is_seen, self.has_arrived) = (true, false, false);
            return None;
        }
        if is_new {
            self.to_zoom = if next == Doing::Gliding { self.zoom } else { least_zoom };
            self.set_off(sight, now);
            if next == Doing::Shrinking {
                self.end = now + SHRINK_TIME;
            }
        }
        if !similar(self.zoom, self.to_zoom, crate::math::EPS) {
            self.to_zoom = self.zoom;
            self.set_off(sight, now);
        }
        if self.end > now {
            return Some(glide(&sight.map.place, &self.to, self.end - now, frame));
        }
        self.has_arrived = true;
        Some(self.to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sight() -> (State, Sight) {
        // One pixel for a metre in a window of 100 x 100
        let state = State { bound: Rect::new(0.0, 0.0, 100.0, 100.0), work: Rect::new(0.0, 0.0, 100.0, 100.0), most_zoom: 4.0, ..Default::default() };
        let map = state.map(&Stand { place: Rect::new(0.0, 0.0, 100.0, 100.0), kx: 1.0, ..Default::default() });
        (state, Sight { map, corner: Vec2::ZERO, view: Rect::new(0.0, 0.0, 100.0, 100.0) })
    }

    #[test]
    fn a_flight() {
        let (state, mut s) = sight();
        let mut f = Flight::default();
        f.stay(&s);
        assert_eq!((f.update(&s, 1.0, 0.0, 0.1), f.update(&s, 1.0, 0.1, 0.1)), (None, None));
        assert!(f.zoom_step(&state, &s, true, None));
        assert!(!f.is_settled && f.center == Vec2::new(50.0, 50.0));
        f.set_zoom(9.0, &state);
        assert_eq!(f.zoom, 4.0);
        assert!(!f.zoom_step(&state, &s, true, None));
        let half = f.update(&s, 1.0, 1.0, 0.25).unwrap();
        assert_eq!(half, Rect::new(-75.0, -75.0, 175.0, 175.0));
        s.map.place = half;
        assert_eq!(f.update(&s, 1.0, 1.5, 0.25), Some(Rect::new(-150.0, -150.0, 250.0, 250.0)));
        assert_eq!((f.update(&s, 1.0, 1.6, 0.1), f.is_settled), (None, true));
    }

    #[test]
    fn far_away_it_shrinks_first() {
        let (_, mut s) = sight();
        s.corner = Vec2::new(-900.0, 0.0);
        let mut f = Flight::default();
        assert!(f.update(&s, 1.0, 0.0, 0.1).is_some());
        assert_eq!((f.doing, f.end), (Doing::Shrinking, 0.5));
        s.corner = Vec2::ZERO;
        f.update(&s, 1.0, 0.1, 0.1);
        assert_eq!(f.doing, Doing::Gliding);
        assert!(f.has_walked(Vec2::new(0.0, 3.1)) && !f.has_walked(Vec2::new(0.0, 3.0)));
    }
}
