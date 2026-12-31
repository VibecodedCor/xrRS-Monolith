//! Where things are in the inventory's grid of cells, and how items look. What lies in the cells is in
//! [`super::shelf`].

use crate::math::scalar::{i_ceil, i_floor};
use crate::math::{IRect, IVec2, Rect, Vec2, EPS};

/// The measures of a grid. An item covers one or more cells.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Grid {
    /// Columns and rows.
    pub capacity: IVec2,
    /// Of a cell, and between two cells.
    pub cell: IVec2,
    pub spacing: IVec2,
    /// Where an item alone in a list without cells goes, across and down: 1 is the middle, 2 the end,
    /// else the start.
    pub align: IVec2,
    /// Items stand on their side.
    pub is_upright: bool,
    /// Without cells: items have a size, but only one place.
    pub has_one_place: bool,
}

impl Grid {
    /// The cells an item covers, across and down.
    pub fn covered(&self, size: IVec2) -> IVec2 {
        if self.is_upright {
            IVec2::new(size.y, size.x)
        } else {
            size
        }
    }

    /// From one cell to the next.
    fn step(&self) -> IVec2 {
        self.cell.add(self.spacing)
    }

    /// `ValidCell`
    pub fn has(&self, p: IVec2) -> bool {
        p.x >= 0 && p.y >= 0 && p.x < self.capacity.x && p.y < self.capacity.y
    }

    pub fn index(&self, p: IVec2) -> usize {
        (self.capacity.x * p.y + p.x) as usize
    }

    /// `IsRoomFree`. `is_empty` is asked for places in the list of cells.
    pub fn is_free(&self, at: IVec2, size: IVec2, is_empty: impl Fn(usize) -> bool) -> bool {
        let size = self.covered(size);
        (at.x..at.x + size.x).all(|x| {
            (at.y..at.y + size.y).all(|y| {
                let p = IVec2::new(x, y);
                self.has(p) && is_empty(self.index(p))
            })
        })
    }

    /// The first place that is free for an item, row by row.
    pub fn find_free(&self, size: IVec2, is_empty: impl Fn(usize) -> bool) -> Option<IVec2> {
        let last = self.capacity.sub(self.covered(size));
        (0..=last.y).flat_map(|y| (0..=last.x).map(move |x| IVec2::new(x, y))).find(|p| self.is_free(*p, size, &is_empty))
    }

    /// `GetItemPos`: the first cell of an item, column by column.
    pub fn find(&self, is_item: impl Fn(usize) -> bool) -> Option<IVec2> {
        let c = self.capacity;
        (0..c.x).flat_map(|x| (0..c.y).map(move |y| IVec2::new(x, y))).find(|p| is_item(self.index(*p)))
    }

    /// Place and size of the window of an item. `at` is its first cell, `list` the size of the list.
    pub fn place(&self, at: IVec2, size: IVec2, list: Vec2) -> (Vec2, Vec2) {
        let (size, step) = (self.covered(size), self.step());
        let whole = size.mul_v(self.cell);
        let pos = if self.has_one_place {
            let align = |how, list: f32, length: i32| match how {
                1 => (list - length as f32) / 2.0,
                2 => list - length as f32,
                _ => 0.0,
            };
            let length = size.mul_v(step);
            Vec2::new(align(self.align.x, list.x, length.x), align(self.align.y, list.y, length.y))
        } else {
            let p = step.mul_v(at);
            Vec2::new(p.x as f32, p.y as f32)
        };
        (pos, Vec2::new(whole.x as f32, whole.y as f32))
    }

    /// `PickCell`: the cell under the cursor. `corner` is the grid's place on the screen. None:
    /// beside the grid, or it has no cells.
    pub fn pick(&self, corner: Vec2, cursor: Vec2) -> Option<IVec2> {
        let c = self.capacity;
        if c.x == 0 || c.y == 0 {
            return None;
        }
        let at = corner.sub(cursor).mul(-1.0);
        // Spacing belongs to the cells, spread evenly
        let step = |cell: i32, spacing: i32, count: i32| (cell + spacing * (count - 1) / count) as f32;
        let p = IVec2::new(i_floor(at.x / step(self.cell.x, self.spacing.x, c.x)), i_floor(at.y / step(self.cell.y, self.spacing.y, c.y)));
        self.has(p).then_some(p)
    }

    /// `ReinitSize`: the size of the whole grid.
    pub fn size(&self) -> Vec2 {
        let s = self.step().mul_v(self.capacity).sub(self.spacing);
        Vec2::new(s.x as f32, s.y as f32)
    }

    /// `TopVisibleCell`: the first row that is seen.
    pub fn top_row(&self, scroll: i32) -> i32 {
        i_floor(scroll as f32 / self.step().y as f32)
    }

    /// The cells that are drawn, the last ones included. `client` is where the list shows them.
    pub fn visible(&self, scroll: i32, client: &Rect) -> IRect {
        let (step, top) = (self.step(), self.top_row(scroll));
        let count = |length: f32, step: i32| i_floor((length + step as f32 - EPS) / step as f32);
        let end = |n: i32, count: i32| if n < 0 { 0 } else { n.min(count - 1) };
        let size = client.size();
        IRect::new(0, top, end(count(size.x, step.x), self.capacity.x), end(count(size.y, step.y) + top, self.capacity.y))
    }
}

/// What the scroll bar beside the grid does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub shown: u32,
    pub max: i32,
    pub step: i32,
}

/// `ReinitScroll`
pub fn scroll(grid_height: f32, list_height: f32, always: bool, cell_height: i32) -> Scroll {
    let beyond = grid_height - list_height;
    Scroll { shown: (beyond > 0.0 || always) as u32, max: if beyond < 0.0 { 0 } else { i_floor(beyond) }, step: cell_height / 3 }
}

/// What makes items look equal, so that they share a cell. Texts are numbers: equal texts have the
/// same one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Looks {
    pub texts: [usize; 4],
    pub icon: IRect,
    pub upgrade_icon: IRect,
    pub condition: f32,
    pub can_be_eaten: u32,
    /// Something has been eaten of it.
    pub started: u32,
}

/// `CUIInventoryCellItem::EqualTo`. Whether they have the same upgrades is up to the caller.
pub fn look_equal(a: &Looks, b: &Looks) -> bool {
    a.texts == b.texts
        && (a.condition - b.condition).abs() < 0.01
        && a.icon == b.icon
        && a.upgrade_icon == b.upgrade_icon
        && !(a.can_be_eaten != 0 && b.can_be_eaten != 0 && (a.started != 0 || b.started != 0))
}

/// The bar that shows the condition of an item.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub pos: Vec2,
    pub progress: f32,
    /// It shows portions, not a condition.
    pub portions: u32,
    pub no_background: u32,
}

impl Grid {
    /// `UpdateConditionProgressBar`. `portions`: how many can be eaten, and how many are left.
    pub fn bar(&self, size: IVec2, bar_height: f32, condition: f32, portions: Option<(u8, u8)>) -> Bar {
        let portions = portions.filter(|p| p.0 > 0);
        let shown = match portions {
            None => condition,
            Some((_, 0)) => 0.0,
            Some((most, left)) if most > 10 => left as f32 / most as f32,
            Some((_, left)) => left as f32 * 0.1 - 0.05,
        };
        Bar {
            pos: Vec2::new(1.0, (self.covered(size).y * self.step().y) as f32 - bar_height - 2.0),
            progress: i_ceil(shown * 13.0) as f32 / 13.0,
            portions: portions.is_some() as u32,
            no_background: portions.is_some_and(|p| p.0 < 10) as u32,
        }
    }
}

/// `CreateDragItem`: the picture of an item that stands on its side turns back around the cursor.
pub fn turn_back(r: &Rect, aspect: f32, cursor: Vec2) -> Rect {
    let size = r.size();
    let (width, height) = (size.y * aspect, size.x);
    let (x, y) = (cursor.x - width / 2.0, cursor.y - height / 2.0);
    Rect::new(x, y, x + width, y + height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid { capacity: IVec2::new(4, 3), cell: IVec2::new(50, 40), spacing: IVec2::new(2, 4), ..Default::default() }
    }

    #[test]
    fn free_places() {
        let g = grid();
        // An item of 2 by 1 in the first row
        let cells = |i: usize| !(i == 0 || i == 1);
        assert_eq!(g.find_free(IVec2::new(2, 1), cells), Some(IVec2::new(2, 0)));
        assert_eq!(g.find_free(IVec2::new(3, 1), cells), Some(IVec2::new(0, 1)));
        assert_eq!(g.find_free(IVec2::new(3, 3), cells), None);
        assert_eq!(g.find_free(IVec2::new(5, 1), cells), None);
        let on_side = Grid { is_upright: true, ..g };
        assert_eq!(on_side.find_free(IVec2::new(3, 1), cells), Some(IVec2::new(2, 0)));
        assert_eq!(g.find(|i| !cells(i)), Some(IVec2::new(0, 0)));
    }

    #[test]
    fn places() {
        let g = grid();
        assert_eq!(g.place(IVec2::new(2, 1), IVec2::new(2, 1), Vec2::ZERO), (Vec2::new(104.0, 44.0), Vec2::new(100.0, 40.0)));
        assert_eq!(g.size(), Vec2::new(206.0, 128.0));
        assert_eq!(g.pick(Vec2::new(10.0, 10.0), Vec2::new(120.0, 60.0)), Some(IVec2::new(2, 1)));
        assert_eq!(g.pick(Vec2::new(10.0, 10.0), Vec2::new(5.0, 60.0)), None);
        assert_eq!(Grid::default().pick(Vec2::ZERO, Vec2::ZERO), None);
        let v = Grid { has_one_place: true, align: IVec2::new(1, 2), ..g };
        assert_eq!(v.place(IVec2::new(0, 0), IVec2::new(2, 1), Vec2::new(400.0, 300.0)).0, Vec2::new(148.0, 256.0));
    }

    #[test]
    fn what_is_seen() {
        let g = grid();
        let r = g.visible(50, &Rect::new(0.0, 0.0, 400.0, 60.0));
        assert_eq!(r, IRect::new(0, 1, 3, 2));
        assert_eq!(scroll(200.0, 100.5, false, 50), Scroll { shown: 1, max: 99, step: 16 });
        assert_eq!(scroll(100.0, 200.0, false, 50), Scroll { shown: 0, max: 0, step: 16 });
    }

    #[test]
    fn items() {
        let a = Looks { condition: 0.5, can_be_eaten: 1, ..Default::default() };
        assert!(look_equal(&a, &Looks { condition: 0.505, ..a }));
        assert!(!look_equal(&a, &Looks { condition: 0.52, ..a }));
        assert!(!look_equal(&a, &Looks { started: 1, ..a }));
        let b = grid().bar(IVec2::new(1, 2), 5.0, 1.0, Some((3, 2)));
        assert_eq!((b.pos.y, b.portions, b.no_background), (81.0, 1, 1));
        assert_eq!(b.progress, 2.0 / 13.0);
    }
}
