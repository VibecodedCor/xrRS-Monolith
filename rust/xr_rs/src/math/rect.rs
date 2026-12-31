use super::scalar::{max, min, similar};
use super::{IVec2, Vec2, EPS};

/// `Frect`: a rectangle on the screen.
///
/// Not here: `valide` and `is_empty`, which do not compile in C++.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Rect {
    /// `invalidate`, `set_empty`
    pub const EMPTY: Rect = Rect::new(f32::MAX, f32::MAX, f32::MIN, f32::MIN);

    #[inline(always)]
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Rect {
        Rect { x1, y1, x2, y2 }
    }
    /// `set(mn, mx)`
    #[inline]
    pub fn from_corners(lt: Vec2, rb: Vec2) -> Rect {
        Rect::new(lt.x, lt.y, rb.x, rb.y)
    }
    /// `lt`: left and top.
    #[inline]
    pub fn lt(&self) -> Vec2 {
        Vec2::new(self.x1, self.y1)
    }
    /// `rb`: right and bottom.
    #[inline]
    pub fn rb(&self) -> Vec2 {
        Vec2::new(self.x2, self.y2)
    }
    #[inline]
    pub fn add(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 + x, self.y1 + y, self.x2 + x, self.y2 + y)
    }
    #[inline]
    pub fn sub(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 - x, self.y1 - y, self.x2 - x, self.y2 - y)
    }
    #[inline]
    pub fn mul(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 * x, self.y1 * y, self.x2 * x, self.y2 * y)
    }
    #[inline]
    pub fn div(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 / x, self.y1 / y, self.x2 / x, self.y2 / y)
    }
    /// `in`: the border belongs to it.
    #[inline]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x1 && p.x <= self.x2 && p.y >= self.y1 && p.y <= self.y2
    }
    /// `cmp`
    #[inline]
    pub fn similar(&self, r: &Rect) -> bool {
        similar(self.x1, r.x1, EPS)
            && similar(self.y1, r.y1, EPS)
            && similar(self.x2, r.x2, EPS)
            && similar(self.y2, r.y2, EPS)
    }
    /// `getcenter`
    #[inline]
    pub fn center(&self) -> Vec2 {
        self.rb().add(self.lt()).div(2.0)
    }
    /// `getsize`, `width`, `height`
    #[inline]
    pub fn size(&self) -> Vec2 {
        self.rb().sub(self.lt())
    }
    #[inline]
    pub fn shrink(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 + x, self.y1 + y, self.x2 - x, self.y2 - y)
    }
    #[inline]
    pub fn grow(&self, x: f32, y: f32) -> Rect {
        Rect::new(self.x1 - x, self.y1 - y, self.x2 + x, self.y2 + y)
    }
    /// `intersected`: touching counts.
    #[inline]
    pub fn intersected(&self, b: &Rect) -> bool {
        !(self.x1 > b.x2 || self.x2 < b.x1 || self.y1 > b.y2 || self.y2 < b.y1)
    }
    /// `intersection(b1, b2)`: the common part. C++ leaves the result as it was if there is none.
    #[inline]
    pub fn intersection(&self, b: &Rect) -> Option<Rect> {
        self.intersected(b).then(|| {
            Rect::new(max(self.x1, b.x1), max(self.y1, b.y1), min(self.x2, b.x2), min(self.y2, b.y2))
        })
    }
}

/// `Irect`. Too large results wrap around.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IRect {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl IRect {
    /// `invalidate`, `set_empty`
    pub const EMPTY: IRect = IRect::new(i32::MAX, i32::MAX, -i32::MAX, -i32::MAX);

    #[inline(always)]
    pub const fn new(x1: i32, y1: i32, x2: i32, y2: i32) -> IRect {
        IRect { x1, y1, x2, y2 }
    }
    /// `lt`: left and top.
    #[inline]
    pub fn lt(&self) -> IVec2 {
        IVec2::new(self.x1, self.y1)
    }
    /// `rb`: right and bottom.
    #[inline]
    pub fn rb(&self) -> IVec2 {
        IVec2::new(self.x2, self.y2)
    }
    #[inline]
    fn from_corners(lt: IVec2, rb: IVec2) -> IRect {
        IRect::new(lt.x, lt.y, rb.x, rb.y)
    }
    #[inline]
    pub fn add(&self, x: i32, y: i32) -> IRect {
        let by = IVec2::new(x, y);
        IRect::from_corners(self.lt().add(by), self.rb().add(by))
    }
    #[inline]
    pub fn sub(&self, x: i32, y: i32) -> IRect {
        let by = IVec2::new(x, y);
        IRect::from_corners(self.lt().sub(by), self.rb().sub(by))
    }
    /// `in`: the border belongs to it.
    #[inline]
    pub fn contains(&self, p: IVec2) -> bool {
        p.x >= self.x1 && p.x <= self.x2 && p.y >= self.y1 && p.y <= self.y2
    }
    /// `getcenter`
    #[inline]
    pub fn center(&self) -> IVec2 {
        self.rb().add(self.lt()).div(2)
    }
    /// `getsize`, `width`, `height`
    #[inline]
    pub fn size(&self) -> IVec2 {
        self.rb().sub(self.lt())
    }
    #[inline]
    pub fn shrink(&self, x: i32, y: i32) -> IRect {
        let by = IVec2::new(x, y);
        IRect::from_corners(self.lt().add(by), self.rb().sub(by))
    }
    #[inline]
    pub fn grow(&self, x: i32, y: i32) -> IRect {
        let by = IVec2::new(x, y);
        IRect::from_corners(self.lt().sub(by), self.rb().add(by))
    }
    /// `intersected`: touching counts.
    #[inline]
    pub fn intersected(&self, b: &IRect) -> bool {
        !(self.x1 > b.x2 || self.x2 < b.x1 || self.y1 > b.y2 || self.y2 < b.y1)
    }
    /// `intersection(b1, b2)`: the common part. C++ leaves the result as it was if there is none.
    #[inline]
    pub fn intersection(&self, b: &IRect) -> Option<IRect> {
        self.intersected(b).then(|| IRect::from_corners(self.lt().max(b.lt()), self.rb().min(b.rb())))
    }
}
