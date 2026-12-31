//! What the interface is drawn with, as numbers: the corners of pictures, frames and lines, and which part
//! of a picture is shown. [`crate::interface::drawing`] keeps pictures and frames and draws them. From `UIStaticItem.cpp`, and `UIStatic.cpp`, `UIButton.cpp`,
//! `UIAnimatedStatic.cpp`, `UIFrameWindow.cpp` and `UIFrameLineWnd.cpp` in `src/xrGame/ui`.
//!
//! Places are in the numbers of the interface, 1024 by 768, until they are multiplied by the scale, which
//! gives pixels. In the world there are no pixels, and the scale is 1.

use crate::interface::xml::Animated;
use crate::math::scalar::{i_ceil, i_floor, max, min};
use crate::math::shape::Corner;
use crate::math::{crt, Rect, Vec2};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::f32::consts::{FRAC_PI_2, PI};

const EPS_L: f32 = 0.001;
/// Pixels and texels have their middle at different places.
const HALF_PIXEL: f32 = -0.5;

pub struct Picture {
    pub pos: Vec2,
    pub size: Vec2,
    pub texture_size: Vec2,
    pub scale: Vec2,
    /// The part of the texture that is shown.
    pub texture: Rect,
    /// Keeps the shape of the texture and cuts off what does not fit.
    pub is_cover: bool,
    pub in_world: bool,
    pub turned: Option<Turned>,
}

pub struct Turned {
    pub angle: f32,
    /// What it turns around, from its corner. Its middle, if it has none.
    pub pivot: Option<Vec2>,
    pub offset: Vec2,
    pub kx: f32,
}

/// To whole pixels, down.
fn align(v: Vec2, in_world: bool) -> Vec2 {
    if in_world {
        v
    } else {
        Vec2::new(i_floor(v.x) as f32, i_floor(v.y) as f32)
    }
}

impl Picture {
    fn shown(&self) -> Rect {
        let part = self.texture.size();
        if !self.is_cover || part.x <= 0.0 || part.y <= 0.0 || self.size.y <= 0.0 {
            return self.texture;
        }
        let aspect = self.size.x / self.size.y;
        let kept = if part.x / part.y > aspect {
            Vec2::new(part.y * aspect, part.y)
        } else {
            Vec2::new(part.x, part.x / aspect)
        };
        let lt = self.texture.lt().add(part.sub(kept).mul(0.5));
        Rect::from_corners(lt, lt.add(kept))
    }

    /// The corners in the order left top, right top, right bottom, left bottom.
    pub fn corners(&self) -> [Corner; 4] {
        let shown = self.shown();
        let mut uv = [shown.lt().div_v(self.texture_size), shown.rb().div_v(self.texture_size)];
        let at;
        if let Some(turned) = &self.turned {
            let half = Vec2::new(0.5 / self.texture_size.x, 0.5 / self.texture_size.y);
            uv = uv.map(|p| p.add(half));
            let (cos, sin) = (crt::cosf(turned.angle), crt::sinf(turned.angle));
            let pivot = turned.pivot.unwrap_or(self.size.div(2.0));
            let offset = self.pos.add(turned.offset);
            at = corners(Vec2::ZERO, self.size).map(|p| {
                let p = p.sub(pivot);
                let p = Vec2::new((p.x * cos + p.y * sin) * turned.kx, p.y * cos - p.x * sin);
                p.add(pivot).add(offset).mul_v(self.scale)
            });
        } else {
            let lt = align(self.pos.mul_v(self.scale), self.in_world);
            let rb = self.size.mul_v(self.scale).add(lt);
            let shift = if self.in_world { 0.0 } else { HALF_PIXEL };
            at = corners(lt, rb).map(|p| p.add_s(shift));
        }
        let uv = corners(uv[0], uv[1]);
        std::array::from_fn(|i| Corner { pt: at[i], uv: uv[i] })
    }
}

fn corners(lt: Vec2, rb: Vec2) -> [Vec2; 4] {
    [lt, Vec2::new(rb.x, lt.y), rb, Vec2::new(lt.x, rb.y)]
}

/// Where a static or a button has its picture.
pub struct Place {
    pub rect: Rect,
    pub offset: Vec2,
    /// Of the part that is shown.
    pub texture_size: Vec2,
    /// In the size of the texture.
    pub is_native: bool,
    pub is_turned: bool,
    /// Turns around its left top corner.
    pub keeps_corner: bool,
    pub is_button: bool,
    pub is_pushed: bool,
}

impl Place {
    /// The place and the size.
    pub fn find(&self) -> (Vec2, Vec2) {
        // A pushed button moves to the right and down.
        let pushed = if self.is_pushed { 1.0 } else { 0.0 };
        let size = if self.is_native {
            self.texture_size
        } else if !self.is_button && self.is_turned && self.keeps_corner {
            // The sides change places. They are taken from the rectangle again, which rounds them.
            let (lt, size) = (self.rect.lt(), self.rect.size());
            lt.add(Vec2::new(size.y, size.x)).sub(lt)
        } else {
            self.rect.size()
        };
        (self.rect.lt().add_s(pushed).add(self.offset), size)
    }
}

/// A static that is a line between two places
pub struct LineTo {
    /// 0: too short to be seen.
    pub length: f32,
    pub angle: f32,
    pub pos: Vec2,
    pub size: Vec2,
}

impl LineTo {
    pub fn between(from: Vec2, to: Vec2, thickness: f32) -> LineTo {
        let way = to.sub(from);
        let length = way.magnitude();
        if length < EPS_L {
            return LineTo { length: 0.0, angle: 0.0, pos: Vec2::ZERO, size: Vec2::new(0.0, thickness) };
        }
        let size = Vec2::new(length, thickness);
        LineTo { length, angle: crt::atan2f(-way.x, -way.y) + FRAC_PI_2, pos: from.add(way.mul(0.5)).sub(size.mul(0.5)), size }
    }
}

/// Whether borders, in texels, fit into a picture of this size: left, top, right, bottom.
pub fn borders_fit([l, t, r, b]: [i32; 4], size: Vec2) -> bool {
    [l, t, r, b].iter().all(|&side| side >= 0) && (l + r) as f32 <= size.x && (t + b) as f32 <= size.y
}

/// A picture whose parts are shown one after the other. `XrRsFilm`
#[repr(C)]
pub struct Film {
    /// Of the first frame in the texture.
    at: Vec2,
    frame_size: Vec2,
    count: u32,
    /// How many are next to each other.
    columns: u32,
    /// In milliseconds, like all times here.
    duration: u32,
    elapsed: u32,
    last_time: u32,
    frame: u32,
    is_changed: bool,
    is_cyclic: bool,
    is_playing: bool,
}

const NO_FRAME: u32 = u32::MAX;

/// How long a frame is shown. As in the original, all films have that of the one that was changed last.
static FRAME_TIME: AtomicU32 = AtomicU32::new(0);

/// Both return the part to show if it is another one now.
impl Default for Film {
    fn default() -> Self {
        Film {
            at: Vec2::ZERO,
            frame_size: Vec2::ZERO,
            count: 0,
            columns: u32::MAX,
            duration: 0,
            elapsed: 0,
            last_time: 0,
            frame: NO_FRAME,
            is_changed: true,
            is_cyclic: true,
            is_playing: false,
        }
    }
}

impl Film {
    /// Goes to its begin. If it was there, nothing new is shown.
    pub fn start(&mut self, how: &Animated, now: u32) -> Option<Rect> {
        self.at = how.offset;
        self.frame_size = how.frame;
        self.count = how.frames as u32;
        self.columns = how.columns as u32;
        self.duration = how.duration as u32;
        self.is_changed = true;
        self.is_cyclic = how.cyclic != 0;
        if how.play != 0 {
            self.is_playing = true;
            self.last_time = now;
        }
        self.go_to(0)
    }

    pub fn play(&mut self, now: u32) -> Option<Rect> {
        if !self.is_playing {
            return None;
        }
        let mut begin = None;
        if self.is_changed && self.count != 0 {
            FRAME_TIME.store(i_ceil(self.duration as f32 / self.count as f32) as u32, Relaxed);
            begin = Some(self.part(0));
            self.is_changed = false;
        }
        self.elapsed = self.elapsed.wrapping_add(now.wrapping_sub(self.last_time));
        self.last_time = now;
        if self.elapsed > self.duration {
            self.frame = NO_FRAME;
            self.elapsed = 0;
            self.is_playing = self.is_cyclic;
        }
        self.go_to(self.elapsed.checked_div(FRAME_TIME.load(Relaxed)).unwrap_or(0)).or(begin)
    }

    fn go_to(&mut self, frame: u32) -> Option<Rect> {
        (frame != self.frame).then(|| {
            self.frame = frame;
            self.part(frame)
        })
    }

    fn part(&self, frame: u32) -> Rect {
        let row = frame.checked_div(self.columns).unwrap_or(0) as i32;
        let column = frame.checked_rem(self.columns).unwrap_or(0) as i32;
        let lt = self.at.add(Vec2::new(column as f32, row as f32).mul_v(self.frame_size));
        Rect::from_corners(lt, self.frame_size.add(lt))
    }
}

/// Which part of a picture of the day is shown for sleeping. `XrRsNight`
#[repr(C)]
#[derive(Default)]
pub struct Night {
    pub(crate) hours: u32,
    pub(crate) first_hour: i32,
    pub(crate) kx: f32,
    pub(crate) pos: Vec2,
    pub(crate) rect: [Rect; 2],
    pub(crate) size: [Vec2; 2],
    pub(crate) at: [Vec2; 2],
    /// Goes around the end of the picture.
    pub(crate) is_split: u32,
}

impl Night {
    const HOUR: u32 = 85;
    const WIDTH: u32 = 2048;
    const HEIGHT: f32 = 128.0;
    const HOURS_SHOWN: u32 = 7;

    pub fn find(&mut self) {
        let mut hour = self.hours.wrapping_add(self.first_hour as u32).wrapping_sub(1);
        if hour >= 24 {
            hour = hour.wrapping_sub(24);
        }
        let from = hour.wrapping_mul(Self::HOUR);
        let to = hour.wrapping_add(Self::HOURS_SHOWN).wrapping_mul(Self::HOUR);
        let part = |from: u32, to: u32| {
            let size = Vec2::new(i_floor(to.wrapping_sub(from) as f32 * self.kx) as f32, Self::HEIGHT);
            (Rect::new(from as f32, 0.0, to as f32, Self::HEIGHT), size)
        };
        let first = part(from, to.min(Self::WIDTH));
        let second = (to > Self::WIDTH).then(|| part(0, to - Self::WIDTH));
        (self.rect[0], self.size[0]) = first;
        self.at[0] = self.pos;
        self.is_split = second.is_some() as u32;
        match second {
            Some(second) => {
                (self.rect[1], self.size[1]) = second;
                self.at[1] = Vec2::new(self.pos.x + self.size[0].x, self.pos.y);
            }
            None => self.size[1] = Vec2::new(1.0, 1.0),
        }
    }
}

/// A rectangle on the screen with its part of the texture. `XrRsQuad`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Quad {
    pub lt: Vec2,
    pub rb: Vec2,
    pub uv_lt: Vec2,
    pub uv_rb: Vec2,
}

impl Quad {
    pub fn corners(&self) -> [Corner; 4] {
        let (at, uv) = (corners(self.lt, self.rb), corners(self.uv_lt, self.uv_rb));
        std::array::from_fn(|i| Corner { pt: at[i], uv: uv[i] })
    }
}

/// Where the quads go.
pub struct Quads<'a> {
    pub to: &'a mut Vec<Quad>,
    /// Of the texture that is drawn.
    pub texture_size: Vec2,
    pub in_world: bool,
}

impl Quads<'_> {
    fn add(&mut self, at: Rect, texels: Rect) {
        // Also in the world by half a pixel, unlike pictures
        let place = |p| align(p, self.in_world).add_s(HALF_PIXEL);
        self.to.push(Quad {
            lt: place(at.lt()),
            rb: place(at.rb()),
            uv_lt: texels.lt().div_v(self.texture_size),
            uv_rb: texels.rb().div_v(self.texture_size),
        });
    }
}

/// A window with a frame around it.
pub struct Frame<'a> {
    /// In pixels.
    pub rect: Rect,
    /// By [`part`], in texels, which are as large as pixels.
    pub texture: &'a [Rect; 9],
}

/// `CUIFrameWindow::EFramePart`
pub mod part {
    pub const BACK: usize = 0;
    pub const L: usize = 1;
    pub const R: usize = 2;
    pub const T: usize = 3;
    pub const B: usize = 4;
    pub const LT: usize = 5;
    pub const RB: usize = 6;
    pub const RT: usize = 7;
    pub const LB: usize = 8;
}

impl Frame<'_> {
    /// Not smaller than its corners are in pixels.
    pub fn fit(texture: &[Rect; 9], mut size: Vec2, scale: Vec2) -> Vec2 {
        let [lt, rt, lb] = [part::LT, part::RT, part::LB].map(|part| texture[part].size());
        let least = Vec2::new(lt.x + rt.x, lt.y + lb.y);
        let pixels = size.mul_v(scale);
        if pixels.x < least.x {
            size.x = least.x / scale.x;
        }
        if pixels.y < least.y {
            size.y = least.y / scale.y;
        }
        size
    }

    /// For how many points there has to be room in the vertex buffer.
    pub fn draw(&self, quads: &mut Quads) -> u32 {
        use part::*;
        let Rect { x1, y1, x2, y2 } = self.rect;
        let size = |part: usize| self.texture[part].size();
        let left = self.rect.size().sub(size(LT));
        let left = Vec2::new(left.x - size(RT).x, left.y - size(RB).y);
        let (is_wide, is_high) = (left.x > 0.0, left.y > 0.0);

        self.tile(Vec2::new(x1, y1), self.rect.rb(), LT, quads);
        self.tile(Vec2::new(x1, y2 - size(LB).y), self.rect.rb(), LB, quads);
        self.tile(Vec2::new(x2 - size(RT).x, y1), self.rect.rb(), RT, quads);
        self.tile(Vec2::new(x2 - size(RB).x, y2 - size(RB).y), self.rect.rb(), RB, quads);
        if is_wide {
            self.row(Rect::new(x1 + size(LT).x, y1, x2 - size(RT).x, y1 + size(T).y), T, quads);
            self.row(Rect::new(x1 + size(LT).x, y2 - size(B).y, x2 - size(RT).x, y2), B, quads);
        }
        if is_high {
            self.column(Rect::new(x1, y1 + size(LT).y, x1 + size(L).x, y2 - size(LB).y), L, quads);
            self.column(Rect::new(x2 - size(R).x, y1 + size(RT).y, x2, y2 - size(RB).y), R, quads);
        }
        if is_wide && is_high {
            let mut inside = Rect::new(x1 + size(LT).x, y1 + size(LT).y, x2 - size(RB).x, y2 - size(RB).y);
            while inside.x1 + EPS_L < inside.x2 {
                self.column(inside, BACK, quads);
                let next = min(inside.x1 + size(BACK).x, inside.x2);
                if next <= inside.x1 {
                    break; // a texture without a width
                }
                inside.x1 = next;
            }
        }
        self.points(left)
    }

    /// The count of one kind stays for the next, if there is none of that: more room than needed.
    fn points(&self, left: Vec2) -> u32 {
        let (is_wide, is_high) = (left.x > 0.0, left.y > 0.0);
        let along = |part: usize| i_ceil(left.x / self.texture[part].size().x);
        let down = |part: usize| i_ceil(left.y / self.texture[part].size().y);
        let mut of_kind = 0i32;
        let mut all = 4i32;
        if is_wide {
            of_kind = along(part::T).wrapping_mul(2);
        }
        all = all.wrapping_add(of_kind);
        if is_high {
            of_kind = down(part::L).wrapping_mul(2);
        }
        all = all.wrapping_add(of_kind);
        if is_wide && is_high {
            of_kind = along(part::BACK).wrapping_mul(down(part::BACK));
        }
        all.wrapping_add(of_kind).wrapping_mul(6) as u32
    }

    /// One picture from `at` on, cut off at `end`. Returns where it ends.
    fn tile(&self, at: Vec2, end: Vec2, part: usize, quads: &mut Quads) -> Vec2 {
        let mut texels = self.texture[part];
        let size = texels.size();
        let mut to = at.add(size);
        let room = end.sub(at).sub(size);
        if room.x < 0.0 {
            texels.x2 += room.x;
            to.x += room.x;
        }
        if room.y < 0.0 {
            texels.y2 += room.y;
            to.y += room.y;
        }
        quads.add(Rect::from_corners(at, to), texels);
        to
    }

    fn row(&self, mut rect: Rect, part: usize, quads: &mut Quads) {
        while rect.x1 + EPS_L < rect.x2 {
            let next = self.tile(rect.lt(), rect.rb(), part, quads).x;
            if next <= rect.x1 {
                break; // a texture without a width
            }
            rect.x1 = next;
        }
    }

    fn column(&self, mut rect: Rect, part: usize, quads: &mut Quads) {
        while rect.y1 + EPS_L < rect.y2 {
            let next = self.tile(rect.lt(), rect.rb(), part, quads).y;
            if next <= rect.y1 {
                break; // a texture without a height
            }
            rect.y1 = next;
        }
    }
}

/// A bar with two ends and a middle that repeats.
pub struct FrameLine<'a> {
    /// In pixels.
    pub rect: Rect,
    /// In the numbers of the interface.
    pub ui_rect: Rect,
    /// First end, middle, second end.
    pub texture: &'a [Rect; 3],
    /// Left, top, right, bottom of each: how many texels are a border.
    pub border: &'a [[i32; 4]; 3],
    pub is_horizontal: bool,
    /// The ends get larger with the bar.
    pub is_cap_scaled: bool,
    pub has_border: bool,
}

pub const FIRST: usize = 0;
pub const MIDDLE: usize = 1;
pub const SECOND: usize = 2;

/// How large texels are on the screen.
struct Sizes {
    content: f32,
    border: f32,
    /// Borders keep whole pixels.
    is_crisp: bool,
}

/// From where to where in pixels, and in texels.
#[derive(Clone, Copy)]
struct Span {
    px: [f32; 2],
    texel: [f32; 2],
}

/// One direction of a picture that has a border.
struct Axis {
    texel: [f32; 2],
    origin: f32,
    length: f32,
    span: f32,
    /// Texels of the border at both ends.
    bands: [i32; 2],
    inside: [f32; 2],
    has_inside: bool,
}

impl Axis {
    /// None: there is no room for the border.
    fn new(extent: Span, bands: [i32; 2]) -> Option<Axis> {
        let all = (bands[0] + bands[1]) as f32;
        let origin = i_floor(extent.px[0]) as f32;
        let mut axis = Axis {
            texel: extent.texel,
            origin,
            length: i_floor(extent.px[1]) as f32 - origin,
            span: extent.texel[1] - extent.texel[0],
            bands,
            inside: [0.0; 2],
            has_inside: false,
        };
        if axis.span <= EPS_L || all > axis.length || all > axis.span + EPS_L {
            return None;
        }
        let from = axis.lead(bands[0]);
        axis.inside = [from, max(axis.trail(bands[1]), from)];
        axis.has_inside = axis.span - all > EPS_L && axis.inside[1] > from;
        (axis.count() > 0).then_some(axis)
    }

    fn count(&self) -> i32 {
        self.bands[0] + self.bands[1] + self.has_inside as i32
    }

    /// Every texel gets its part of the pixels, give or take one.
    fn cut(&self, texel: f32) -> f32 {
        i_floor(texel * self.length / self.span + 0.5) as f32
    }

    fn lead(&self, band: i32) -> f32 {
        max(self.cut(band as f32), band as f32)
    }

    fn trail(&self, band: i32) -> f32 {
        min(self.cut(self.span - band as f32), self.length - band as f32)
    }

    fn at(&self, i: i32) -> Span {
        let [lead, trail] = self.bands;
        let px = |from: f32, to: f32| [self.origin + from, self.origin + to];
        if i < lead {
            let to = if i + 1 == lead { self.inside[0] } else { self.lead(i + 1) };
            let texel = self.texel[0] + i as f32 + 0.5;
            return Span { px: px(self.lead(i), to), texel: [texel; 2] };
        }
        if self.has_inside && i == lead {
            // Half a texel away from a border, so that its color does not get in
            let inset = |band: i32| if band > 0 { 0.5 } else { 0.0 };
            let from = self.texel[0] + lead as f32 + inset(lead);
            let to = self.texel[1] - trail as f32 - inset(trail);
            return Span { px: px(self.inside[0], self.inside[1]), texel: [from, to] };
        }
        let i = i - lead - self.has_inside as i32;
        let from = if i == 0 { self.inside[1] } else { self.trail(trail - i) };
        let texel = self.texel[1] - (trail - i) as f32 + 0.5;
        Span { px: px(from, self.trail(trail - i - 1)), texel: [texel; 2] }
    }
}

impl FrameLine<'_> {
    /// Along the bar, and across it.
    fn along(&self, v: Vec2) -> f32 {
        if self.is_horizontal {
            v.x
        } else {
            v.y
        }
    }

    fn across(&self, v: Vec2) -> f32 {
        if self.is_horizontal {
            v.y
        } else {
            v.x
        }
    }

    fn sizes(&self) -> Sizes {
        let ui = self.ui_rect.size();
        let across = self.across(self.texture[FIRST].size());
        let is_scaled = (self.is_cap_scaled || self.has_border) && ui.x > 0.0 && ui.y > 0.0 && across > 0.0;
        if !is_scaled {
            return Sizes { content: 1.0, border: 1.0, is_crisp: false };
        }
        let of_texture = self.across(ui) / across;
        let pixels = self.rect.size();
        let is_crisp = self.has_border;
        Sizes {
            content: of_texture * (self.along(pixels) / self.along(ui)),
            border: if is_crisp { i_floor(of_texture * (pixels.y / ui.y) + 0.5).max(1) as f32 } else { 1.0 },
            is_crisp,
        }
    }

    /// The length of an end in pixels.
    fn cap(&self, part: usize, sizes: &Sizes) -> f32 {
        let all = self.along(self.texture[part].size());
        let [l, t, r, b] = self.border[part];
        let bands = if self.is_horizontal { l + r } else { t + b };
        if !sizes.is_crisp || bands == 0 {
            return all * sizes.content;
        }
        let bands = bands as f32;
        let inside = all - bands;
        bands * sizes.border + if inside > 0.0 { inside * sizes.content } else { 0.0 }
    }

    /// The most quads that one picture can need.
    fn cells(&self, part: usize, sizes: &Sizes) -> u32 {
        if !sizes.is_crisp {
            return 1;
        }
        let [l, t, r, b] = self.border[part];
        ((l + r + 1) as u32).wrapping_mul((t + b + 1) as u32)
    }

    fn slice(&self, part: usize, at: Rect, texels: Rect, sizes: &Sizes, quads: &mut Quads) {
        let [l, t, r, b] = self.border[part];
        let axes = || {
            if !sizes.is_crisp || self.border[part] == [0; 4] {
                return None;
            }
            let x = Axis::new(Span { px: [at.x1, at.x2], texel: [texels.x1, texels.x2] }, [l, r])?;
            Some((x, Axis::new(Span { px: [at.y1, at.y2], texel: [texels.y1, texels.y2] }, [t, b])?))
        };
        let Some((x, y)) = axes() else {
            return quads.add(at, texels);
        };
        for down in (0..y.count()).map(|i| y.at(i)) {
            for along in (0..x.count()).map(|i| x.at(i)) {
                quads.add(
                    Rect::new(along.px[0], down.px[0], along.px[1], down.px[1]),
                    Rect::new(along.texel[0], down.texel[0], along.texel[1], down.texel[1]),
                );
            }
        }
    }

    /// Like [`Frame::draw`].
    pub fn draw(&self, quads: &mut Quads) -> u32 {
        let sizes = &self.sizes();
        let [first, second] = [FIRST, SECOND].map(|part| self.cap(part, sizes));
        let tile = max(1.0, self.along(self.texture[MIDDLE].size()) * sizes.content);

        let mut rect = self.rect;
        let left = self.along(rect.size()) - first - second;
        if left < 0.0 {
            // The ends do not fit: it gets longer.
            *if self.is_horizontal { &mut rect.x2 } else { &mut rect.y2 } -= left;
        }
        let mut points = self.cells(FIRST, sizes).wrapping_add(self.cells(SECOND, sizes)).wrapping_mul(6);
        if left > 0.0 {
            points = points.wrapping_add(self.cells(MIDDLE, sizes).wrapping_mul(6).wrapping_mul(i_ceil(left / tile) as u32));
        }

        let end = self.along(rect.rb());
        let mut at = self.along(rect.lt());
        let mut put = |part: usize, from: f32, to: f32, texels: Rect| {
            let place = if self.is_horizontal { Rect::new(from, rect.y1, to, rect.y2) } else { Rect::new(rect.x1, from, rect.x2, to) };
            self.slice(part, place, texels, sizes, quads);
        };
        put(FIRST, at, at + first, self.texture[FIRST]);
        at += first;
        while at + second + EPS_L < end {
            let mut texels = self.texture[MIDDLE];
            let mut size = tile;
            if at + tile > end - second {
                // The last one is cut off.
                size = end - second - at;
                let shown = size / (tile / self.along(texels.size()));
                if self.is_horizontal {
                    texels.x2 = texels.x1 + shown;
                } else {
                    texels.y2 = texels.y1 + shown;
                }
            }
            put(MIDDLE, at, at + size, texels);
            at += size;
        }
        put(SECOND, at, at + second, self.texture[SECOND]);
        points
    }
}

/// A light turns by its alpha and stretches by its red: how much for one step of both.
pub fn swing(alpha: u32, red: u32) -> (f32, f32) {
    (PI * 2.0 / 255.0 * alpha as f32, red as f32 / 64.0)
}

// ---- C interface, declared in `src/xrGame/xr_rs_controls.h` ----

