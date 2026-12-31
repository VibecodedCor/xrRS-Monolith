//! The rules of windows: `UIWindow.cpp`, `UIWindow.h` and the coordinates of `ui_base.cpp`. The tree
//! itself is in [`super::window_tree`].

use crate::math::scalar::i_floor;
use crate::math::{IRect, Rect, Vec2, EPS_S};

pub const SCREEN: Rect = Rect::new(0.0, 0.0, 1024.0, 768.0);
/// Milliseconds between the two clicks of a double click.
const DOUBLE_CLICK_TIME: u32 = 250;

/// What a window says about itself.
#[derive(Clone, Copy, Default)]
pub struct Window {
    /// Inside its parent.
    pub pos: Vec2,
    pub size: Vec2,
    /// `pos` is the middle, not the left and upper corner.
    pub centered: bool,
    pub enabled: bool,
    pub shown: bool,
    /// The cursor was over it in its last update.
    pub under_cursor: bool,
    /// Something else draws it, not its parent.
    pub custom_draw: bool,
}

impl Window {
    /// `GetWndRect`
    #[inline]
    pub fn rect(&self) -> Rect {
        let (p, s) = (self.pos, self.size);
        if self.centered {
            let half = Vec2::new(s.x / 2.0, s.y / 2.0);
            Rect::new(p.x - half.x, p.y - half.y, p.x + half.x, p.y + half.y)
        } else {
            Rect::new(p.x, p.y, p.x + s.x, p.y + s.y)
        }
    }

    /// One step of `GetAbsoluteRect`, from the parent's left and upper corner on the screen to this
    /// window's rectangle.
    #[inline]
    pub fn on_screen(&self, parent: Option<Vec2>) -> Rect {
        let r = self.rect();
        let Some(p) = parent else { return r };
        let (x, y) = (p.x + r.x1, p.y + r.y1);
        Rect::new(x, y, x + self.size.x, y + self.size.y)
    }
}

/// `HitClipPass`: whether a point is inside a convex shape, whichever way round its corners go.
pub fn in_hit_area(corners: &[Vec2], p: Vec2) -> bool {
    if corners.len() < 3 {
        return true;
    }
    let mut side = 0.0;
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross != 0.0 {
            if side == 0.0 {
                side = cross;
            } else if (cross < 0.0) != (side < 0.0) {
                return false;
            }
        }
    }
    true
}

/// Why the children of a window are visited.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Visit {
    /// A mouse action, at a place in the parent and on the screen.
    Mouse { at: Vec2, cursor: Vec2 },
    /// `GetChildMouseHandler`
    MouseHandler { at: Vec2 },
    Key,
    Message,
    Update,
    Draw,
}

/// The next child that is visited after `last` (None: the first one). `child` gives the child at a
/// place, None if there is none there, and `in_hit_area` whether a point on the screen is inside that
/// child's hit area. Drawing goes from the first child to the last, so clicks and keys go from the
/// last, which is on top, to the first.
#[inline]
pub fn next(
    visit: Visit,
    count: usize,
    last: Option<usize>,
    child: impl Fn(usize) -> Option<Window>,
    in_hit_area: impl Fn(usize, Vec2) -> bool,
) -> Option<usize> {
    let up = || last.map_or(0, |i| i + 1)..count;
    let down = || (0..last.unwrap_or(count).min(count)).rev();
    // One loop for each reason, so that none asks for the reason at every child
    match visit {
        Visit::Mouse { at, cursor } => down().find(|&i| {
            child(i).is_some_and(|w| w.enabled && (w.rect().contains(at) && in_hit_area(i, cursor) || w.under_cursor))
        }),
        Visit::MouseHandler { at } => down().find(|&i| child(i).is_some_and(|w| w.enabled && (w.rect().contains(at) || w.under_cursor))),
        Visit::Key => down().find(|&i| child(i).is_some_and(|w| w.enabled)),
        Visit::Message => up().find(|&i| child(i).is_some_and(|w| w.enabled)),
        Visit::Update => up().find(|&i| child(i).is_some_and(|w| w.shown)),
        Visit::Draw => up().find(|&i| child(i).is_some_and(|w| w.shown && !w.custom_draw)),
    }
}

/// Turns the second of two quick clicks into a double click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clicks {
    /// Of this window, in milliseconds.
    pub last_time: u32,
    /// The frame of the last double click on any window: one click gives only one.
    pub last_double_frame: u32,
}

impl Clicks {
    /// For every press of the left button. True: it is a double click.
    pub fn click(&mut self, now: u32, frame: u32) -> bool {
        let double = self.last_double_frame != frame && now.wrapping_sub(self.last_time) < DOUBLE_CLICK_TIME;
        if double {
            self.last_double_frame = frame;
        }
        self.last_time = now;
        double
    }
}

/// Who has taken the mouse, as seen from the window at the root of a tree.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Taken {
    /// Nobody, or a window of another tree.
    No,
    ByRoot,
    /// By a window of this tree, or by one that is in no tree.
    ByOther,
}

/// `parent` gives the parent of a window, 0 for none. Windows are only numbers here.
pub fn who_took(root: usize, top: Option<usize>, parent: impl Fn(usize) -> usize) -> Taken {
    let Some(w) = top else { return Taken::No };
    if w == root {
        return Taken::ByRoot;
    }
    let mut r = w;
    while parent(r) != 0 {
        r = parent(r);
    }
    if r == root || r == w {
        Taken::ByOther
    } else {
        Taken::No
    }
}

/// Whether `w` is `tree` or inside it.
pub fn is_inside(w: usize, tree: usize, parent: impl Fn(usize) -> usize) -> bool {
    let mut p = w;
    while p != 0 {
        if p == tree {
            return true;
        }
        p = parent(p);
    }
    false
}

/// Where a mouse action goes that reaches the root of a tree. None: past it. Else the place inside.
pub fn at_root(rect: &Rect, at: Vec2, taken: Taken) -> Option<Vec2> {
    (rect.contains(at) || taken == Taken::ByRoot).then(|| Vec2::new(at.x - rect.x1, at.y - rect.y1))
}

/// `FeedCursorDelta`: how far the mouse moved, if it did.
pub fn moved(cursor: Vec2, last: Vec2) -> Option<Vec2> {
    let d = cursor.sub(last);
    (d.x.abs() > EPS_S || d.y.abs() > EPS_S).then_some(d)
}

/// `b` is inside `a`, without touching its border.
fn is_in(a: &Rect, b: &Rect) -> bool {
    a.x1 < b.x1 && a.x2 > b.x2 && a.y1 < b.y1 && a.y2 > b.y2
}

fn hint_rect(size: Vec2, border: f32) -> Rect {
    Rect::new(-border, -border, size.x - 2.0 * border, size.y - 2.0 * border)
}

/// `fit_in_rect`: where a hint of this size goes, beside the cursor and inside `area`. None: the
/// cursor is outside.
pub fn place_hint(size: Vec2, area: &Rect, border: f32, cursor: Vec2) -> Option<Vec2> {
    const CURSOR_HEIGHT: f32 = 43.0;
    if !area.contains(cursor) {
        return None;
    }
    let width = |r: &Rect| r.x2 - r.x1;
    let height = |r: &Rect| r.y2 - r.y1;
    let mut r = hint_rect(size, border).add(cursor.x, cursor.y);
    r = r.sub(0.0, height(&r) - border);
    if !is_in(area, &r) {
        r = r.sub(width(&r) - border, 0.0);
    }
    if !is_in(area, &r) {
        r = r.add(0.0, height(&r) - border);
    }
    if !is_in(area, &r) {
        r = r.add(width(&r) - border, CURSOR_HEIGHT);
    }
    let up = r.y1 - height(area) + height(&r) - border + CURSOR_HEIGHT;
    if !is_in(area, &r) {
        r = r.sub(0.0, up);
    }
    if !is_in(area, &r) {
        r = r.sub(width(&r) - border, 0.0);
    }
    Some(r.lt())
}

/// `fit_in_rect2`: the same for the map: towards the middle of the area, and moved up or down if it
/// does not fit.
pub fn place_hint_inwards(size: Vec2, area: &Rect, border: f32, cursor: Vec2) -> Option<Vec2> {
    const CURSOR_SIZE: f32 = 21.0;
    if !area.contains(cursor) {
        return None;
    }
    let side = |at: f32, from: f32, length: f32, hint: f32| {
        if at - from < length / 2.0 - CURSOR_SIZE {
            at + CURSOR_SIZE
        } else {
            at - hint - border
        }
    };
    let mut r = hint_rect(size, border)
        .add(side(cursor.x, area.x1, area.x2 - area.x1, size.x), 0.0)
        .add(0.0, side(cursor.y, area.y1, area.y2 - area.y1, size.y));
    if r.y1 < area.y1 {
        r = r.add(0.0, area.y1 - r.y1);
    }
    if r.y2 > area.y2 {
        r = r.add(0.0, area.y2 - r.y2);
    }
    Some(r.lt())
}

/// How wide a screen is for the layout files: 0 is 4:3, 1 is 16:9 and 2 is 21:9.
pub fn screen_mode(width: f32, height: f32) -> u8 {
    let r = width / height;
    if r > 2.05 {
        2
    } else {
        (r > SCREEN.x2 / SCREEN.y2 + 0.01) as u8
    }
}

/// `get_current_kx`: how much narrower than high the interface's units are on this screen.
pub fn aspect(width: f32, height: f32) -> f32 {
    (height / width) / (SCREEN.y2 / SCREEN.x2)
}

/// `PushScissor`: the part of `target` inside `outer`, nothing if they do not meet.
pub fn scissor(target: &Rect, outer: &Rect) -> Rect {
    outer.intersection(target).unwrap_or_default()
}

/// The pixels of a scissor. `scale` is from the interface's 1024 by 768 to the screen. When a scissor
/// comes back because the one inside it ended, the engine does not round its end up.
pub fn scissor_pixels(r: &Rect, scale: Vec2, comes_back: bool) -> IRect {
    let r = r.mul(scale.x, scale.y);
    let up = if comes_back { 0.0 } else { 0.5 };
    IRect::new(i_floor(r.x1), i_floor(r.y1), i_floor(r.x2 + up), i_floor(r.y2 + up))
}



#[cfg(test)]
mod tests {
    use super::*;

    fn window(x: f32, y: f32, w: f32, h: f32) -> Window {
        Window { pos: Vec2::new(x, y), size: Vec2::new(w, h), enabled: true, shown: true, ..Default::default() }
    }

    #[test]
    fn places() {
        let outer = window(10.0, 20.0, 100.0, 100.0);
        let inner = Window { centered: true, ..window(50.0, 50.0, 20.0, 10.0) };
        assert_eq!(inner.rect(), Rect::new(40.0, 45.0, 60.0, 55.0));
        assert_eq!(inner.on_screen(Some(outer.on_screen(None).lt())), Rect::new(50.0, 65.0, 70.0, 75.0));
    }

    #[test]
    fn the_window_on_top_gets_the_click() {
        let all = [window(0.0, 0.0, 50.0, 50.0), window(20.0, 20.0, 50.0, 50.0), Window { enabled: false, ..window(0.0, 0.0, 99.0, 99.0) }];
        let child = |i: usize| all.get(i).copied();
        let next = |visit, count, last| next(visit, count, last, child, |_, _| true);
        let at = |x, y| Visit::Mouse { at: Vec2::new(x, y), cursor: Vec2::new(x, y) };
        assert_eq!(next(at(30.0, 30.0), 3, None), Some(1));
        assert_eq!(next(at(30.0, 30.0), 3, Some(1)), Some(0));
        assert_eq!(next(at(30.0, 30.0), 3, Some(0)), None);
        assert_eq!(next(at(5.0, 5.0), 3, None), Some(0));
        assert_eq!(next(Visit::Update, 3, Some(1)), Some(2));
        assert_eq!(next(Visit::Message, 3, Some(1)), None);
        // The list got shorter meanwhile
        assert_eq!(next(Visit::Key, 1, Some(2)), Some(0));
    }

    #[test]
    fn hit_areas() {
        let triangle = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0)];
        let back: Vec<_> = triangle.iter().rev().copied().collect();
        for corners in [&triangle[..], &back] {
            assert!(in_hit_area(corners, Vec2::new(2.0, 2.0)));
            assert!(!in_hit_area(corners, Vec2::new(8.0, 8.0)));
        }
    }

    #[test]
    fn double_clicks() {
        let mut c = Clicks { last_time: 0, last_double_frame: 0 };
        assert!(!c.click(1000, 50));
        assert!(c.click(1249, 60));
        assert!(!c.click(1300, 60));
        assert!(!c.click(1550, 70));
    }

    #[test]
    fn taking_the_mouse() {
        // 3 is in 2 is in 1, 9 is alone, 5 is in 4
        let parent = |w| match w { 3 => 2, 2 => 1, 5 => 4, _ => 0 };
        let took = |top| who_took(1, top, parent);
        assert_eq!([took(None), took(Some(1)), took(Some(3)), took(Some(9)), took(Some(5))], [Taken::No, Taken::ByRoot, Taken::ByOther, Taken::ByOther, Taken::No]);
        assert!(is_inside(3, 1, parent) && !is_inside(1, 3, parent));
    }

    #[test]
    fn hints_stay_inside() {
        let area = Rect::new(0.0, 0.0, 1024.0, 768.0);
        let size = Vec2::new(200.0, 100.0);
        for (x, y) in [(5.0, 5.0), (1020.0, 5.0), (5.0, 760.0), (1020.0, 760.0), (500.0, 400.0)] {
            let p = place_hint_inwards(size, &area, 0.0, Vec2::new(x, y)).unwrap();
            assert!(p.x >= 0.0 && p.y >= 0.0 && p.x + size.x <= 1024.0 && p.y + size.y <= 768.0);
            assert!(place_hint(size, &area, 0.0, Vec2::new(x, y)).is_some());
        }
        assert_eq!(place_hint(size, &area, 0.0, Vec2::new(-1.0, 0.0)), None);
    }
}
