//! A row of tabs, from `ui/UITabControl_scroll.cpp`, `ui/UITabControl.cpp`, `ui/UITabButton.cpp` and
//! `ui/UITabScrollArrows.cpp`. Scripts can add tabs to a row of the layout file. First the gaps between tabs
//! are used up, and if that is not enough the row scrolls, with an arrow at each end.

use crate::math::scalar::{clamp, min};
use crate::math::{Rect, Vec2};

/// The least gap between tabs
const LEAST_GAP: f32 = 3.0;
/// The least width of an arrow made from the art of a tab, and of what is left of the tab
const LEAST_ARROW: f32 = 20.0;
/// How far the mouse wheel goes, in tabs
const WHEEL: f32 = 1.0 / 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Tab {
    pub x: f32,
    pub width: f32,
    /// How far the next tab lies on this one; a gap is negative.
    pub overlap: f32,
    /// Added by a script, not from the layout file
    pub is_added: u32,
    pub is_visible: u32,
}

impl Tab {
    /// Not in the row: it is only there to be told things.
    pub fn is_parked(&self) -> bool {
        self.width <= 0.0
    }
    /// The width of its slanted ends, if it lies on the next tab
    pub fn slant(&self) -> f32 {
        if self.overlap > 0.0 && self.overlap < self.width {
            self.overlap
        } else {
            0.0
        }
    }
    fn slack(&self) -> f32 {
        let gap = -self.overlap;
        if gap > LEAST_GAP {
            gap - LEAST_GAP
        } else {
            0.0
        }
    }
    /// The overlap when `squeeze` of the slack is used up
    fn laid_overlap(&self, squeeze: f32) -> f32 {
        self.overlap + self.slack() * squeeze
    }
    fn laid_pitch(&self, squeeze: f32) -> f32 {
        self.width - self.laid_overlap(squeeze)
    }
}

/// The row as a whole. Everything but the widths counts from the control's left edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Row {
    pub origin: f32,
    /// The width of all tabs
    pub all: f32,
    /// The width of those from the layout file, which is the room there is
    pub room: f32,
    /// What is seen, between the arrows
    pub left: f32,
    pub right: f32,
}

fn in_row(tabs: &[Tab]) -> impl Iterator<Item = &Tab> {
    tabs.iter().filter(|t| !t.is_parked())
}

fn first(tabs: &[Tab]) -> Option<&Tab> {
    in_row(tabs).next()
}

/// Reads the overlaps from where the layout file has put its tabs. The last tab gets that of the one before.
/// Returns the place of the first.
pub fn overlaps(tabs: &mut [Tab]) -> Option<f32> {
    let mut origin = None;
    let mut before: Option<usize> = None;
    let mut overlap = 0.0;
    for i in 0..tabs.len() {
        let tab = tabs[i];
        if tab.is_added != 0 || tab.is_parked() {
            continue;
        }
        match before {
            Some(b) => {
                overlap = tabs[b].x + tabs[b].width - tab.x;
                tabs[b].overlap = overlap;
            }
            None => origin = Some(tab.x),
        }
        before = Some(i);
    }
    if let Some(b) = before {
        tabs[b].overlap = overlap;
    }
    origin
}

/// Returns `all` and `room` of the row, and how much of the slack must be used up, 0 to 1.
pub fn measure(tabs: &[Tab]) -> [f32; 3] {
    let (mut all, mut room, mut slack) = (0.0, 0.0, 0.0);
    let (mut at, mut at_own) = (0.0f32, 0.0f32);
    let mut before: Option<&Tab> = None;
    for tab in in_row(tabs) {
        if at + tab.width > all {
            all = at + tab.width;
        }
        let pitch = tab.width - tab.overlap;
        if tab.is_added == 0 {
            if at_own + tab.width > room {
                room = at_own + tab.width;
            }
            at_own += pitch;
        }
        at += pitch;
        if let Some(b) = before {
            slack += b.slack();
        }
        before = Some(tab);
    }
    let missing = all - room;
    let mut squeeze = 0.0;
    if missing > 0.0 && slack > 0.0 {
        squeeze = if missing < slack { missing / slack } else { 1.0 };
        all -= slack * squeeze;
    }
    [all, room, squeeze]
}

pub fn can_scroll(all: f32, room: f32) -> bool {
    all > room + 0.5
}

/// Fills in `left` and `right`. `arrows` are the widths of the arrows, 0 for one that is not in the row.
pub fn view(tabs: &[Tab], row: &mut Row, arrows: [f32; 2]) {
    row.left = row.origin + arrows[0] - first(tabs).map_or(0.0, |t| t.laid_overlap(1.0));
    row.right = row.origin + row.room - arrows[1];
    if row.right < row.left {
        row.right = row.left;
    }
}

/// Puts the tabs in their places and hides those that are out of the row.
pub fn place(tabs: &mut [Tab], row: &Row, scroll: f32, squeeze: f32) {
    let scrolls = can_scroll(row.all, row.room);
    let left = if scrolls { row.left } else { row.origin };
    let end = row.origin + row.room;
    let mut at = 0.0;
    for tab in tabs.iter_mut().filter(|t| !t.is_parked()) {
        tab.x = at - scroll + left;
        tab.is_visible = (!scrolls || (tab.x + tab.width > row.origin && tab.x < end)).into();
        at += tab.laid_pitch(squeeze);
    }
}

fn scroll_now(tabs: &[Tab], row: &Row) -> f32 {
    first(tabs).map_or(0.0, |t| row.left - t.x)
}

/// `scroll`, but not beyond the ends
fn limited(tabs: &[Tab], row: &Row, scroll: f32) -> Option<f32> {
    if !can_scroll(row.all, row.room) || tabs.is_empty() {
        return None;
    }
    let most = first(tabs).map_or(0.0, |t| row.all + row.left - row.right - t.laid_overlap(1.0));
    Some(clamp(scroll, 0.0, if most > 0.0 { most } else { 0.0 }))
}

/// How far an arrow goes
pub fn step(tabs: &[Tab]) -> f32 {
    first(tabs).map_or(0.0, |t| t.laid_pitch(1.0))
}

pub fn wheel_step(tabs: &[Tab]) -> f32 {
    step(tabs) * WHEEL
}

/// The new scroll, if the row scrolls
pub fn scroll_by(tabs: &[Tab], row: &Row, by: f32) -> Option<f32> {
    limited(tabs, row, scroll_now(tabs, row) + by)
}

/// The scroll that shows the tab at `place` as a whole
pub fn scroll_to(tabs: &[Tab], row: &Row, place: usize) -> Option<f32> {
    let tab = tabs.get(place).filter(|t| !t.is_parked())?;
    let mut at = 0.0;
    for t in in_row(&tabs[..place]) {
        at += t.laid_pitch(1.0);
    }
    let mut scroll = scroll_now(tabs, row);
    if at - scroll < 0.0 {
        scroll = at;
    } else {
        let need = at + row.left + tab.width - row.right - tab.laid_overlap(1.0);
        if scroll < need {
            scroll = need;
        }
    }
    limited(tabs, row, scroll)
}

// ---- slanted tabs ----

/// The outline of a tab whose sides are slanted by `slant`: bottom left, bottom right, top right, top left
pub fn outline(at: Vec2, size: Vec2, slant: f32) -> [Vec2; 4] {
    let right = at.x + size.x - slant;
    let bottom = at.y + size.y;
    [Vec2::new(at.x, bottom), Vec2::new(right, bottom), Vec2::new(right + slant, at.y), Vec2::new(at.x + slant, at.y)]
}

/// Moves each side into the row. The bottom end of a side decides, the top one goes with it.
pub fn into_row(outline: &mut [Vec2; 4], left: f32, right: f32) {
    let [a, b] = [outline[0].x, outline[1].x];
    let mut slide = |bottom: usize, top: usize, to: f32| {
        let by = to - outline[bottom].x;
        outline[bottom].x += by;
        outline[top].x += by;
    };
    if a < left {
        slide(0, 3, left);
    } else if a > right {
        slide(0, 3, right);
    }
    if b > right {
        slide(1, 2, right);
    } else if b < left {
        slide(1, 2, left);
    }
}

/// What is drawn of a row that scrolls, `[from, to]` for the tabs and for their texts. `x` is the control's
/// left edge on the screen.
pub fn drawn(first: &Tab, row: &Row, x: f32) -> [f32; 4] {
    let laid = first.laid_overlap(1.0);
    let tuck = if laid > 0.0 { laid } else { 0.0 };
    let (from, to) = (x + row.left, x + row.right + laid);
    [from, to, from + tuck, to - tuck]
}

/// Whether a slanted end of the row cuts a tab
pub fn is_cut(tab: &Tab, row: &Row, slant: f32) -> bool {
    slant > 0.0 && (tab.x < row.left || tab.x + tab.width - slant > row.right)
}

// ---- icons and arrows ----

/// The width of the slanted end of a tab in the art, on the screen. The art does not say it, so it is taken to
/// be as wide as the art is high.
pub fn cap(art: &Rect, width: f32) -> f32 {
    let art_width = art.x2 - art.x1;
    if art_width > 0.0 {
        (art.y2 - art.y1) * width / art_width
    } else {
        0.0
    }
}

/// The width of an arrow, and whether it is made from the two ends of a tab
pub fn arrow(has_art: bool, cap: f32, tab_width: f32) -> (f32, bool) {
    let width = 2.0 * cap;
    if has_art && width >= LEAST_ARROW && tab_width - width >= LEAST_ARROW {
        (width, true)
    } else {
        (LEAST_ARROW, false)
    }
}

/// Place and size of an icon in a tab. It fills `room` but keeps its shape, if it has any.
pub fn icon(art: Vec2, tab: Vec2, room: Vec2, at: Vec2, anchor: Vec2) -> [Vec2; 2] {
    let mut size = room;
    if art.x > 0.0 && art.y > 0.0 {
        let scale = min(room.x / art.x, room.y / art.y);
        size = Vec2::new(art.x * scale, art.y * scale);
    }
    [Vec2::new((tab.x - size.x) * anchor.x + at.x, (tab.y - size.y) * anchor.y + at.y), size]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(x: f32, width: f32, overlap: f32, is_added: u32) -> Tab {
        Tab { x, width, overlap, is_added, is_visible: 1 }
    }
    fn laid(tabs: &mut [Tab], origin: f32) -> Row {
        let [all, room, squeeze] = measure(tabs);
        let mut row = Row { origin, all, room, left: 0.0, right: 0.0 };
        view(tabs, &mut row, if can_scroll(all, room) { [10.0, 10.0] } else { [0.0, 0.0] });
        place(tabs, &row, 0.0, squeeze);
        row
    }

    #[test]
    fn overlaps_come_from_places() {
        let mut tabs = [tab(5.0, 0.0, 9.0, 0), tab(10.0, 100.0, 0.0, 0), tab(120.0, 100.0, 0.0, 0), tab(215.0, 100.0, 0.0, 0)];
        assert_eq!(overlaps(&mut tabs), Some(10.0));
        assert_eq!(tabs.map(|t| t.overlap), [9.0, -10.0, 5.0, 5.0]);
        assert_eq!(overlaps(&mut [tab(1.0, 5.0, 0.0, 1)]), None);
    }

    #[test]
    fn gaps_go_first() {
        // Two gaps of 23 have 20 to give each; the added tab needs 30 with its own gap.
        let mut tabs = [tab(0.0, 100.0, -23.0, 0), tab(0.0, 100.0, -23.0, 0), tab(0.0, 7.0, -23.0, 1), tab(0.0, 100.0, -23.0, 0)];
        let row = laid(&mut tabs, 0.0);
        assert!(!can_scroll(row.all, row.room));
        assert_eq!(row.room, 346.0);
        assert_eq!(tabs[0].x, 0.0);
        assert!((tabs[3].x + 100.0 - 346.0).abs() < 0.01);
        assert_eq!(scroll_by(&tabs, &row, 10.0), None);
    }

    #[test]
    fn then_it_scrolls() {
        let mut tabs = [tab(0.0, 100.0, 0.0, 0), tab(0.0, 100.0, 0.0, 0), tab(0.0, 100.0, 0.0, 1), tab(0.0, 100.0, 0.0, 1)];
        let row = laid(&mut tabs, 20.0);
        assert_eq!(row, Row { origin: 20.0, all: 400.0, room: 200.0, left: 30.0, right: 210.0 });
        assert_eq!(tabs.map(|t| (t.x, t.is_visible)), [(30.0, 1), (130.0, 1), (230.0, 0), (330.0, 0)]);
        assert_eq!(scroll_by(&tabs, &row, -5.0), Some(0.0));
        assert_eq!(scroll_by(&tabs, &row, 999.0), Some(220.0));
        assert_eq!(scroll_to(&tabs, &row, 1), Some(20.0));
        assert_eq!(scroll_to(&tabs, &row, 3), Some(220.0));
        assert_eq!(scroll_to(&tabs, &row, 0), Some(0.0));
    }

    #[test]
    fn shapes() {
        let mut o = outline(Vec2::new(10.0, 5.0), Vec2::new(50.0, 20.0), 8.0);
        assert_eq!(o, [Vec2::new(10.0, 25.0), Vec2::new(52.0, 25.0), Vec2::new(60.0, 5.0), Vec2::new(18.0, 5.0)]);
        into_row(&mut o, 12.0, 40.0);
        assert_eq!(o.map(|p| p.x), [12.0, 40.0, 48.0, 20.0]);
        assert_eq!(cap(&Rect::new(0.0, 0.0, 100.0, 20.0), 50.0), 10.0);
        assert_eq!([arrow(true, 12.0, 90.0), arrow(true, 12.0, 40.0), arrow(false, 12.0, 90.0)], [(24.0, true), (20.0, false), (20.0, false)]);
        let v = Vec2::new;
        assert_eq!(icon(v(40.0, 20.0), v(100.0, 30.0), v(20.0, 20.0), v(1.0, 2.0), v(0.5, 0.5)), [v(41.0, 12.0), v(20.0, 10.0)]);
    }
}
