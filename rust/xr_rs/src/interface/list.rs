//! The rules of lists that scroll and of their bars: where the knob is, what is seen, how far a step goes.
//!
//! "Along" is the direction in which a scroll bar moves, whether it lies or stands. The controls
//! themselves are in [`super::scroll`].

use crate::math::scalar::{i_floor, max, min};
use crate::math::{IVec2, Rect, Vec2};

/// `clamp`: the lower end wins.
fn clamp<T: PartialOrd>(v: T, low: T, high: T) -> T {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// `CUIScrollBar` with its two buttons and the box between them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bar {
    /// The positions it can have. The last page has only its first position.
    pub low: i32,
    pub high: i32,
    pub page: i32,
    pub step: i32,
    pub pos: i32,
    /// Between the buttons, in whole pixels.
    pub work: i32,
    /// Of the whole bar.
    pub along: f32,
    pub across: f32,
    /// Lengths of the buttons.
    pub dec: f32,
    pub inc: f32,
    /// Between the buttons and the box, only for `CUIFixedScrollBar`.
    pub gap: f32,
}

/// Where the box goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Box {
    /// The highest position: at least one more than the lowest.
    pub high: i32,
    /// There is something to scroll. If not, the rest means nothing.
    pub relevant: bool,
    pub at: i32,
    pub length: f32,
}

/// `SetWidth`, `SetHeight`: the room between the buttons.
pub fn work_area(along: f32, dec: f32, inc: f32) -> i32 {
    max(along - dec - inc, 0.0) as i32
}

impl Bar {
    /// `ScrollSize`
    fn range(&self) -> i32 {
        self.high.wrapping_sub(self.low).wrapping_sub(self.page).wrapping_add(1).max(1)
    }

    /// `SetScrollPosClamped`
    pub fn clamp(&self, pos: i32) -> i32 {
        clamp(pos, self.low, self.high.wrapping_sub(self.page).wrapping_add(1))
    }

    /// `IsRelevant`
    pub fn is_relevant(&self) -> bool {
        self.pos <= self.high.wrapping_sub(self.page) || self.pos > self.low
    }

    /// `SetPosScrollFromView`: the position that belongs to a place of the box.
    pub fn pos_from_view(&self, at: f32, length: f32, offset: f32) -> i32 {
        let room = self.work as f32 - length;
        let pos = if room != 0.0 { i_floor((at - offset) / room * self.range() as f32 + self.low as f32) } else { 0 };
        self.clamp(pos)
    }

    /// `UpdateScrollBar`
    pub fn place_box(&self) -> Box {
        let mut bar = *self;
        if bar.high == bar.low {
            bar.high = bar.high.wrapping_add(1);
        }
        let mut to = Box { high: bar.high, relevant: bar.is_relevant(), ..Default::default() };
        if to.relevant {
            let room = self.along - self.inc - self.dec;
            let page = if self.page != 0 { self.page } else { 1 };
            let length = self.work as f32 * page as f32 / bar.high.wrapping_sub(bar.low) as f32;
            to.length = clamp(length, min(self.across, room), room - 2.0 * self.gap);
            // `PosViewFromScroll`
            let room = self.work.wrapping_sub(i_floor(to.length));
            let range = bar.range();
            let at = self.pos.wrapping_mul(room).wrapping_add(range.wrapping_mul(i_floor(self.across)));
            to.at = at.wrapping_sub(self.low.wrapping_mul(room)).wrapping_div(range);
        }
        to
    }

    /// `ClampByViewRect`: keeps the box between the buttons. None: it is there already. `inc_at` is
    /// where the second button begins.
    pub fn keep_box(&self, start: f32, end: f32, length: f32, inc_at: f32) -> Option<f32> {
        if start <= self.dec + self.gap {
            Some(self.gap + self.dec)
        } else if end >= inc_at - self.gap {
            Some(inc_at - length - self.gap)
        } else {
            None
        }
    }

    /// `ScrollInc`, `ScrollDec`: the next position, still to be clamped. None: it is at the end
    /// already.
    pub fn scroll(&self, forward: bool, far: bool) -> Option<i32> {
        let step = self.step.wrapping_mul(if far { 4 } else { 1 });
        if forward {
            (self.pos <= self.high.wrapping_sub(self.page).wrapping_add(1)).then(|| self.pos.wrapping_add(step))
        } else {
            (self.pos > self.low).then(|| if self.pos > self.step { self.pos.wrapping_sub(step) } else { 0 })
        }
    }
}

/// What a press of the mouse on a scroll bar does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Nothing,
    /// One of the buttons. `forward` or back.
    Button { forward: bool },
    /// Between a button and the box.
    Beside { forward: bool },
}

/// `OnMouseDownEx`. `held`: the way it scrolls since the button is down, 1 back, 2 forward, else 0.
/// It does not turn round until the button is let go.
pub fn press(horizontal: bool, dec: &Rect, inc: &Rect, bar: &Rect, cursor: Vec2, held: i32) -> Press {
    let (back, forward) = (held != 2, held != 1);
    if back && dec.contains(cursor) {
        return Press::Button { forward: false };
    }
    if forward && inc.contains(cursor) {
        return Press::Button { forward: true };
    }
    let (before, after) = if horizontal {
        (Rect::new(dec.x2, dec.y1, bar.x1, bar.y2), Rect::new(bar.x2, bar.y1, inc.x1, inc.y2))
    } else {
        (Rect::new(dec.x1, dec.y2, bar.x2, bar.y1), Rect::new(bar.x1, bar.y2, inc.x2, inc.y1))
    };
    if back && before.contains(cursor) {
        Press::Beside { forward: false }
    } else if forward && after.contains(cursor) {
        Press::Beside { forward: true }
    } else {
        Press::Nothing
    }
}

/// `OnKeyboardHold`: whether a button that is held down scrolls again.
pub fn repeats(last: u32, delay: f32, now: u32) -> bool {
    last as f32 + delay < now as f32
}

/// `CUIScrollBox::OnMouseAction`: a box that is dragged follows the cursor this far beside it.
pub fn is_near(at: Vec2, size: Vec2) -> bool {
    const BORDER: f32 = 512.0;
    let near = |at: f32, size: f32| at >= -BORDER && at < size + BORDER;
    near(at.x, size.x) && near(at.y, size.y)
}

/// `CUIScrollView`: a window with items one below the other.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub size: Vec2,
    pub left: f32,
    pub right: f32,
    pub up: f32,
    pub down: f32,
    /// Between two items.
    pub interval: f32,
    /// The scroll bar's.
    pub bar: Vec2,
    /// The scroll bar is always there.
    pub fixed_bar: bool,
}

impl View {
    /// `RecalcSize`: the places of the items, and the size of all together. (The engine puts them as
    /// far from the left as the right indention says.)
    pub fn lay_out(&self, sizes: impl Iterator<Item = Vec2>, mut place: impl FnMut(usize, Vec2)) -> Vec2 {
        let mut at = Vec2::new(self.right, self.interval + self.up);
        let mut all = Vec2::new(0.0, 0.0 + self.up + self.down);
        for (i, s) in sizes.enumerate() {
            place(i, at);
            at.y += s.y;
            at.y += self.interval;
            all.y += s.y;
            all.y += self.interval;
            all.x = max(all.x, s.x);
        }
        all
    }

    /// `UpdateScroll`: the highest position of the scroll bar, and the one it has now. `pad`: the
    /// place of all items and their height.
    pub fn scroll(&self, pad_y: f32, pad_height: f32) -> IVec2 {
        // `Scroll2ViewV`
        let scale = (self.bar.y + (self.up + self.down)) / self.bar.y;
        IVec2::new(i_floor(pad_height * scale), i_floor(-pad_y))
    }

    /// `GetVisibleRect`
    pub fn visible(&self, on_screen: &Rect) -> Rect {
        Rect::new(on_screen.x1, on_screen.y1 + self.up, on_screen.x2, on_screen.y2 - self.down)
    }

    /// `NeedShowScrollBar`
    pub fn shows_bar(&self, pad_height: f32) -> bool {
        self.fixed_bar || self.size.y < pad_height
    }

    /// `GetDesiredChildWidth`
    pub fn item_width(&self, pad_height: f32) -> f32 {
        let width = if self.shows_bar(pad_height) { self.size.x - self.bar.x } else { self.size.x };
        width - self.right - self.left
    }

    /// The items are dragged with the mouse.
    pub fn drag(&self, pad_y: f32, by: f32, pad_height: f32) -> f32 {
        let most = max(0.0, pad_height - self.size.y);
        clamp(pad_y + by, -most, 0.0)
    }

    /// `InitScrollView`: step and page of the scroll bar.
    pub fn steps(&self) -> IVec2 {
        IVec2::new(i_floor(self.size.y / 10.0).max(1), i_floor(self.size.y))
    }
}

/// `CUIScrollView::Draw`: the first and the last item that is seen, or -1, -1. `item` gives the place
/// of an item on the screen, None after the last one.
pub fn seen(visible: &Rect, mut item: impl FnMut(usize) -> Option<Rect>) -> IVec2 {
    let mut found = IVec2::new(-1, -1);
    let mut i = 0;
    while let Some(r) = item(i) {
        if visible.intersected(&r) {
            if found.x == -1 {
                found.x = i as i32;
            }
            found.y = i as i32;
        } else if found.x != -1 {
            break;
        }
        i += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> Bar {
        Bar { low: 0, high: 200, page: 100, step: 10, pos: 0, work: 80, along: 100.0, across: 10.0, dec: 10.0, inc: 10.0, gap: 0.0 }
    }

    #[test]
    fn the_box_and_back() {
        let b = bar();
        let first = b.place_box();
        assert_eq!(first, Box { high: 200, relevant: true, at: 10, length: 40.0 });
        let last = Bar { pos: 101, ..b }.place_box();
        assert_eq!(last.at, 50);
        assert_eq!(b.pos_from_view(last.at as f32, 40.0, b.across), 101);
        assert_eq!(b.keep_box(5.0, 45.0, 40.0, 90.0), Some(10.0));
        assert_eq!(b.keep_box(60.0, 100.0, 40.0, 90.0), Some(50.0));
        assert_eq!(b.keep_box(20.0, 60.0, 40.0, 90.0), None);
        let nothing = Bar { high: 0, ..b }.place_box();
        assert_eq!((nothing.high, nothing.relevant), (1, false));
    }

    #[test]
    fn scrolling() {
        let b = Bar { pos: 25, ..bar() };
        assert_eq!([b.scroll(true, false), b.scroll(true, true), b.scroll(false, false), b.scroll(false, true)], [Some(35), Some(65), Some(15), Some(-15)]);
        assert_eq!(Bar { pos: 0, ..b }.scroll(false, false), None);
        assert_eq!(Bar { pos: 98, ..b }.scroll(true, false), Some(108));
        assert_eq!(Bar { pos: 102, ..b }.scroll(true, false), None);
        assert!(repeats(1000, 50.0, 1051) && !repeats(1000, 50.0, 1050));
    }

    #[test]
    fn presses() {
        let (dec, inc, b) = (Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(0.0, 90.0, 10.0, 100.0), Rect::new(0.0, 40.0, 10.0, 60.0));
        let at = |y, held| press(false, &dec, &inc, &b, Vec2::new(5.0, y), held);
        assert_eq!(at(5.0, 0), Press::Button { forward: false });
        assert_eq!(at(5.0, 2), Press::Nothing);
        assert_eq!(at(20.0, 0), Press::Beside { forward: false });
        assert_eq!(at(50.0, 0), Press::Nothing);
        assert_eq!(at(70.0, 2), Press::Beside { forward: true });
    }

    #[test]
    fn views() {
        let v = View { size: Vec2::new(100.0, 50.0), left: 1.0, right: 2.0, up: 3.0, down: 4.0, interval: 5.0, bar: Vec2::new(10.0, 50.0), fixed_bar: false };
        let mut places = Vec::new();
        let all = v.lay_out([Vec2::new(30.0, 20.0), Vec2::new(40.0, 10.0)].into_iter(), |_, p| places.push(p));
        assert_eq!(places, [Vec2::new(2.0, 8.0), Vec2::new(2.0, 33.0)]);
        assert_eq!(all, Vec2::new(40.0, 47.0));
        assert_eq!((v.item_width(47.0), v.item_width(60.0)), (97.0, 87.0));
        assert_eq!((v.drag(-5.0, 20.0, 60.0), v.drag(-5.0, -20.0, 60.0)), (0.0, -10.0));
        assert_eq!(v.steps(), IVec2::new(5, 50));
        let items = |i: usize| (i < 5).then(|| Rect::new(0.0, i as f32 * 10.0, 5.0, i as f32 * 10.0 + 9.0));
        assert_eq!(seen(&Rect::new(0.0, 12.0, 10.0, 25.0), items), IVec2::new(1, 2));
        assert_eq!(seen(&Rect::new(0.0, 100.0, 10.0, 125.0), items), IVec2::new(-1, -1));
    }
}
