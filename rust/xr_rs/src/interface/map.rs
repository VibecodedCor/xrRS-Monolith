//! The maps of the PDA and the minimap: `UIMap.cpp`, `UIMapWnd.cpp`, `map_location.cpp` and `map_spot.cpp`.
//!
//! A level map shows the part [`Map::bound`] of the world, in metres, on the window
//! [`Map::place`]. North is up in the world and down on the screen. The global map has no metres: its
//! level maps have rectangles on it. Of a map one sees what lies in [`Map::work`].
//!
//! The screen may be wider than the interface's 1024 x 768. `kx` is the factor that keeps things
//! as wide as they are high.

use crate::math::scalar::{clamp, i_floor, is_zero, max, min, similar};
use crate::math::{crt, Box2, Rect, Vec2, EPS_L, PI_MUL_2};

/// `CUICustomMap`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Map {
    /// In its parent window.
    pub place: Rect,
    /// In metres.
    pub bound: Rect,
    /// On the screen: what is seen.
    pub work: Rect,
    /// The point around which it turns, from its corner.
    pub pivot: Vec2,
    pub heading: f32,
    pub kx: f32,
    /// It turns with the player.
    pub turns: u32,
}

fn width(r: &Rect) -> f32 {
    r.x2 - r.x1
}

fn height(r: &Rect) -> f32 {
    r.y2 - r.y1
}

/// Of the circle in a window or a spot.
fn radius(r: &Rect) -> f32 {
    width(r) / 2.0
}

impl Map {
    /// `GetCurrentZoom`: pixels for a metre. x comes from the heights and is the one that counts.
    pub fn zoom(&self) -> Vec2 {
        Vec2::new(height(&self.place) / height(&self.bound), width(&self.place) / width(&self.bound))
    }

    /// `ConvertRealToLocalNoTransform`: from metres to pixels from the map's corner.
    pub fn place_plain(&self, at: Vec2, bound: &Rect) -> Vec2 {
        let zoom = self.zoom().x;
        Vec2::new((at.x - bound.x1) * zoom, (height(bound) - (at.y - bound.y1)) * zoom)
    }

    /// `ConvertRealToLocal`: the same with the map's heading and the shape of the screen.
    pub fn place(&self, at: Vec2, for_drawing: bool) -> Vec2 {
        if self.turns == 0 {
            let b = &self.bound;
            let p = self.place_plain(at, &Rect::new(b.x1 / self.kx, b.y1, b.x2 / self.kx, b.y2));
            return Vec2::new(p.x * self.kx, p.y);
        }
        let p = self.place_plain(at, &self.bound).sub(self.pivot);
        let (sin, cos) = (crt::sinf(self.heading), crt::cosf(self.heading));
        let kx = if for_drawing { self.kx } else { 1.0 };
        Vec2::new((p.x * cos + p.y * sin) * kx, p.y * cos - p.x * sin).add(self.pivot)
    }

    /// `CUIGlobalMap::ConvertRealToLocal`
    pub fn place_on_global(&self, at: Vec2) -> Vec2 {
        at.sub(self.bound.lt()).mul(self.zoom().x)
    }

    /// `ConvertLocalToReal`: from pixels to metres.
    pub fn real(&self, at: Vec2, bound: &Rect) -> Vec2 {
        let zoom = self.zoom().x;
        Vec2::new(bound.x1 + at.x / zoom, height(bound) + bound.y1 - at.y / zoom)
    }

    /// `SetActivePoint`: how far the map has to move so that a point of the world is in the middle, and
    /// where it is on the map. None: it is not on this map.
    pub fn center_on(&self, corner: Vec2, at: Vec2) -> Option<(Vec2, Vec2)> {
        self.bound.contains(at).then(|| {
            let on_map = self.place_plain(at, &self.bound);
            (self.work.center().sub(corner.add(on_map)), on_map)
        })
    }

    /// `ClipByVisRect`: where the global map has to be so that it fills the window.
    pub fn keep_in_view(&self) -> Vec2 {
        let one = |start: f32, end: f32, view: f32| {
            let start = if end < view { start + (view - end) } else { start };
            if start > 0.0 {
                0.0
            } else {
                start
            }
        };
        let r = &self.place;
        Vec2::new(one(r.x1, r.x2, width(&self.work)), one(r.y1, r.y2, height(&self.work)))
    }

    /// `CalcOpenRect`: the place of the global map when it is zoomed so that a point of it is in the
    /// middle of the window `view`, and how far the middle moves.
    pub fn open(&self, center: Vec2, view: Vec2, zoom: f32) -> (Rect, f32) {
        let r = Rect::new(0.0, 0.0, width(&self.bound) * zoom, height(&self.bound) * zoom);
        let r = r.sub(center.x * zoom - view.x * 0.5, center.y * zoom - view.y * 0.5);
        let one = |start: f32, end: f32, view: f32| {
            let to = if start > 0.0 {
                0.0
            } else if end < view {
                start + (view - end)
            } else {
                start
            };
            to - start
        };
        let moved = Vec2::new(one(r.x1, r.x2, view.x), one(r.y1, r.y2, view.y));
        let r = r.add(moved.x, moved.y);
        let now = self.zoom().x;
        (r, self.place.div(now, now).center().distance_to(r.div(zoom, zoom).center()))
    }
}

/// `FitToWidth`, `FitToHeight` and `OptimalFit`: the largest size with the right shape.
pub fn fit(bound: &Rect, into: &Rect) -> Vec2 {
    let k = width(bound) / height(bound);
    if height(bound) / height(into) < width(bound) / width(into) {
        Vec2::new(k * height(into), height(into))
    } else {
        Vec2::new(width(into), width(into) / k)
    }
}

/// `GetPointerTo`: the arrow at the window's edge that points to a spot, and its heading. `map` is the
/// map on the screen. `whole`: to whole pixels.
pub fn pointer_to(work: &Rect, map: &Rect, spot: Vec2, radius: f32, whole: bool) -> Option<(Vec2, f32)> {
    if !work.intersected(map) {
        return None;
    }
    let r = work.sub(map.x1, map.y1);
    let edges = Box2 { min: r.lt(), max: r.rb() };
    let dir = edges.center().sub(spot).normalize_safe();
    let at = edges.pick2(spot, dir)?.mad(dir, radius);
    let at = if whole { Vec2::new(i_floor(at.x) as f32, i_floor(at.y) as f32) } else { at };
    Some((at, -dir.h()))
}

/// The same for a round minimap.
pub fn round_pointer_to(work: &Rect, pivot: Vec2, spot: Vec2, kx: f32) -> (Vec2, f32) {
    let heading = -pivot.sub(spot).h();
    let r = -radius(work);
    (Vec2::new(r * crt::sinf(heading) * kx, r * crt::cosf(heading)).add(pivot), heading)
}

/// `NeedShowPointer`: a spot is out of view. `corner` is the map's on the screen, `margin` a part of
/// the window's size, or 5 pixels if it is 0.
pub fn needs_pointer(work: &Rect, corner: Vec2, spot: &Rect, margin: f32) -> bool {
    let (x, y) = if margin == 0.0 { (5.0, 5.0) } else { (width(work) * margin, height(work) * margin) };
    !work.shrink(x, y).intersected(&spot.add(corner.x, corner.y))
}

/// `NeedShowPointer` of a round minimap: a spot is not wholly in the circle.
pub fn round_needs_pointer(work: &Rect, pivot: Vec2, spot: &Rect) -> bool {
    pivot.distance_to(spot.center()) + radius(spot) > radius(work)
}

/// `IsRectVisible`
pub fn is_visible(work: &Rect, corner: Vec2, spot: &Rect) -> bool {
    work.intersected(&spot.add(corner.x, corner.y))
}

/// `IsRectVisible` of a round minimap.
pub fn round_is_visible(work: &Rect, pivot: Vec2, spot: &Rect) -> bool {
    pivot.distance_to(spot.center()) + radius(spot) < radius(work)
}

/// `CMapActionZoomControl::init_internal`: how long the global map glides, in seconds.
pub fn glide_time(dist: f32, zoom: f32, to_zoom: f32) -> f32 {
    /// Pixels a second.
    const SPEED: f32 = 350.0;
    const ZOOM: f32 = 0.5;
    const LEAST: f32 = 0.25;
    if !similar(to_zoom, zoom, EPS_L) {
        ZOOM
    } else if !is_zero(dist, EPS_L) {
        min(max(dist / SPEED, LEAST), ZOOM)
    } else {
        0.0
    }
}

/// `CMapActionZoomControl::execute`: the next place on the way, which still takes `left` seconds.
pub fn glide(now: &Rect, to: &Rect, left: f32, frame: f32) -> Rect {
    let dt = min(frame, left);
    let one = |a: f32, b: f32| a + (b - a) / left * dt;
    Rect::new(one(now.x1, to.x1), one(now.y1, to.y1), one(now.x2, to.x2), one(now.y2, to.y2))
}

/// `CEvaluatorTargetMapShown`: a point of the global map is not far from the window.
pub fn is_near_view(at: Vec2, corner: Vec2, zoom: Vec2, view: &Rect) -> bool {
    view.grow(width(view), height(view)).contains(at.mul_v(zoom).add(corner))
}

/// The point of the global map in the middle of the window.
pub fn middle(view: &Rect, corner: Vec2, zoom: Vec2) -> Vec2 {
    view.center().sub(corner).div_v(zoom)
}

/// `GetGlobalMapCoordsForMouse`: the point of the global map under the cursor, with a minus.
pub fn under_cursor(cursor: Vec2, view: Vec2, corner: Vec2, work: Vec2, zoom: Vec2) -> Vec2 {
    let on_window = cursor.sub(view).mul(-1.0).div_v(zoom);
    Vec2::new(0.0, 0.0).add(corner.sub(work).div_v(zoom)).add(on_window)
}

/// `UpdateZoom`: the new middle, halfway to the point under the cursor or as far away from it.
pub fn zoom_to(middle: Vec2, cursor: Vec2, zoom_in: bool) -> Vec2 {
    let way = middle.add(cursor).div(2.0).sub(middle);
    middle.add(if zoom_in { way } else { way.mul(-1.0) })
}

/// `AddRightClickMapProperties`: where in the world of a level map the cursor is.
pub fn real_under_cursor(map: &Map, corner: Vec2, view: Vec2, cursor: Vec2) -> Vec2 {
    let zoom = map.zoom();
    let at = under_cursor(cursor, view, corner, map.work.lt(), zoom);
    let real = map.real(at.mul(-1.0).mul_v(zoom), &map.bound);
    Vec2::new(real.x / map.kx, real.y)
}

/// `CUILevelMap::Draw`: how large a spot is that grows with the map.
pub fn spot_scale(zoom: f32, low: f32, high: f32) -> f32 {
    if zoom > high {
        high
    } else if zoom < low {
        low
    } else {
        zoom
    }
}

/// `UpdateSpotPointer`: the farther the target, the paler the arrow.
pub fn pointer_alpha(dist: f32) -> u32 {
    const STEPS: [(f32, u32); 3] = [(10.0, 255), (50.0, 200), (100.0, 150)];
    STEPS.iter().find(|s| dist >= 0.0 && dist < s.0).map_or(100, |s| s.1)
}

/// `CMiniMapSpot::Draw`: a spot on another floor has another icon. 1: it is below the player, 2: above.
pub fn floor(player: f32, spot: f32) -> u32 {
    const STOREY: f32 = 1.8;
    let d = player - spot;
    if d > STOREY {
        1
    } else if d < -STOREY {
        2
    } else {
        0
    }
}

/// `CMapSpot::OnMouseAction`: the cursor has hardly moved, so it was a click and not a drag of the map.
pub fn is_click(down: Vec2, up: Vec2) -> bool {
    const FAR: f32 = 25.0;
    up.sub(down).square_magnitude() < FAR
}

/// `CUILevelMap::Update`: the name of a level, in the middle of its map or beside it.
pub fn label(map: Vec2, label: Vec2, offset: Vec2, zoom: f32, kx: f32) -> Vec2 {
    Vec2::new((map.x - label.x) * 0.5 + offset.x * zoom * kx, (map.y - label.y) * 0.5 - offset.y * zoom)
}

/// `CUIMiniMapWidget::set_active_point`: the nearest point on the map, and if it was on it.
pub fn on_map(bound: &Rect, at: Vec2) -> (Vec2, bool) {
    const INSET: f32 = 0.1;
    let p = Vec2::new(clamp(at.x, bound.x1 + INSET, bound.x2 - INSET), clamp(at.y, bound.y1 + INSET, bound.y2 - INSET));
    (p, bound.contains(at))
}

/// `CUIMiniMapWidget::place_global`: size and place of the global map behind a level map so that both
/// show the same, and the pivot around which it turns.
pub fn behind(size: Vec2, at: Vec2, pivot: Vec2, level: &Rect, canvas: &Rect) -> (Vec2, Vec2, Vec2) {
    let k = Vec2::new(size.x / width(level), size.y / height(level));
    let corner = at.sub(level.lt().sub(canvas.lt()).mul_v(k));
    (canvas.size().mul_v(k), corner, pivot.add(at.sub(corner)))
}

/// A corner of the round minimap.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corner {
    pub at: Vec2,
    pub uv: Vec2,
}

/// `CUIMiniMap::Draw`: the round minimap as a polygon, turned by `heading`. `screen`: pixels for a unit
/// of the interface.
pub fn circle(map: &Map, size: Vec2, screen: Vec2, to: &mut [Corner]) {
    let part = PI_MUL_2 / to.len() as f32;
    let (r, center) = (radius(&map.work), map.work.center());
    let uv_r = r / size.x;
    let shape = size.x / size.y;
    let uv_center = map.pivot.div_v(size);
    for (i, c) in to.iter_mut().enumerate() {
        let a = part * i as f32;
        let turned = a + map.heading;
        let at = Vec2::new(r * crt::cosf(turned) * map.kx, -r * crt::sinf(turned));
        c.at = at.add(center).mul_v(screen);
        c.uv = Vec2::new(uv_r * crt::cosf(a), -uv_r * crt::sinf(a) * shape).add(uv_center);
    }
}

/// `clean_hint_title`: the first line of a hint without its colours, at most 50 letters.
pub fn hint_title(hint: &[u8]) -> Vec<u8> {
    const MOST: usize = 50;
    if hint == b"no hint" {
        return Vec::new();
    }
    let find = |s: &[u8], what: &[u8]| s.windows(what.len()).position(|w| w == what);
    let mut s = hint.to_vec();
    // From the start again each time: what is left may join to another one
    while let Some(b) = find(&s, b"%c[") {
        let Some(n) = s[b..].iter().position(|&c| c == b']') else { break };
        s.drain(b..=b + n);
    }
    while let Some(b) = find(&s, b"\\n") {
        s.splice(b..b + 2, *b"\n");
    }
    let Some(start) = s.iter().position(|c| !b" \t\r\n".contains(c)) else { return Vec::new() };
    let mut line = s[start..].split(|&c| c == b'\n').next().unwrap_or_default().to_vec();
    while line.last().is_some_and(|c| b" \t\r".contains(c)) {
        line.pop();
    }
    if line.len() > MOST {
        line.truncate(MOST - 3);
        line.extend(b"...");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Map {
        // Two pixels for a metre
        Map {
            place: Rect::new(-20.0, -40.0, 180.0, 360.0),
            bound: Rect::new(-50.0, -100.0, 50.0, 100.0),
            work: Rect::new(10.0, 10.0, 110.0, 110.0),
            pivot: Vec2::new(100.0, 200.0),
            heading: 0.0,
            kx: 1.0,
            turns: 0,
        }
    }

    #[test]
    fn metres_and_pixels() {
        let m = map();
        assert_eq!(m.zoom(), Vec2::new(2.0, 2.0));
        assert_eq!(m.place(Vec2::new(0.0, 0.0), true), Vec2::new(100.0, 200.0));
        assert_eq!(m.place(Vec2::new(-50.0, 100.0), true), Vec2::new(0.0, 0.0));
        assert_eq!(m.real(Vec2::new(0.0, 0.0), &m.bound), Vec2::new(-50.0, 100.0));
        let turned = Map { turns: 1, heading: crate::math::PI_DIV_2, ..m };
        assert!(turned.place(Vec2::new(10.0, 0.0), false).similar(Vec2::new(100.0, 180.0), 0.001));
        assert_eq!(m.center_on(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)), Some((Vec2::new(-40.0, -140.0), Vec2::new(100.0, 200.0))));
        assert_eq!(m.center_on(Vec2::new(0.0, 0.0), Vec2::new(60.0, 0.0)), None);
        let back = real_under_cursor(&m, Vec2::new(-20.0, -40.0), Vec2::new(10.0, 10.0), Vec2::new(80.0, 160.0));
        assert_eq!(back, Vec2::new(0.0, 0.0));
    }

    #[test]
    fn arrows() {
        let (work, on_screen) = (Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(-50.0, -50.0, 200.0, 200.0));
        let (at, _) = pointer_to(&work, &on_screen, Vec2::new(200.0, 100.0), 5.0, true).unwrap();
        assert_eq!(at, Vec2::new(145.0, 100.0));
        assert!(pointer_to(&work, &Rect::new(200.0, 200.0, 300.0, 300.0), Vec2::new(0.0, 0.0), 5.0, true).is_none());
        let corner = Vec2::new(0.0, 0.0);
        assert!(!needs_pointer(&work, corner, &Rect::new(90.0, 90.0, 97.0, 97.0), 0.0));
        assert!(needs_pointer(&work, corner, &Rect::new(96.0, 90.0, 99.0, 97.0), 0.0));
        assert!(!needs_pointer(&work, corner, &Rect::new(96.0, 90.0, 99.0, 97.0), 0.02));
        assert_eq!([0.0, 9.0, 10.0, 70.0, 100.0].map(pointer_alpha), [255, 255, 200, 150, 100]);
        assert_eq!([floor(5.0, 0.0), floor(0.0, 5.0), floor(1.0, 0.0)], [1, 2, 0]);
    }

    #[test]
    fn zooming() {
        let m = map();
        assert_eq!(m.keep_in_view(), Vec2::new(-20.0, -40.0));
        assert_eq!(Map { place: Rect::new(5.0, -390.0, 205.0, 10.0), ..m }.keep_in_view(), Vec2::new(0.0, -300.0));
        let (r, _) = m.open(Vec2::new(50.0, 100.0), Vec2::new(100.0, 100.0), 2.0);
        assert_eq!(r, Rect::new(-50.0, -150.0, 150.0, 250.0));
        assert_eq!(fit(&m.bound, &Rect::new(0.0, 0.0, 300.0, 300.0)), Vec2::new(300.0, 600.0));
        assert_eq!([glide_time(0.0, 1.0, 2.0), glide_time(0.0, 1.0, 1.0), glide_time(35.0, 1.0, 1.0)], [0.5, 0.0, 0.25]);
        assert_eq!(glide(&Rect::new(0.0, 0.0, 10.0, 10.0), &Rect::new(10.0, 20.0, 10.0, 10.0), 1.0, 0.5), Rect::new(5.0, 10.0, 10.0, 10.0));
        assert_eq!(zoom_to(Vec2::new(0.0, 0.0), Vec2::new(10.0, 4.0), true), Vec2::new(5.0, 2.0));
        assert_eq!(zoom_to(Vec2::new(0.0, 0.0), Vec2::new(10.0, 4.0), false), Vec2::new(-5.0, -2.0));
    }

    #[test]
    fn titles() {
        let t = |s: &str| String::from_utf8(hint_title(s.as_bytes())).unwrap();
        assert_eq!(t("no hint"), "");
        assert_eq!(t(" \n %c[255,1,2,3]Sidorovich \\n Trader"), "Sidorovich");
        assert_eq!(t("%c[open"), "%c[open");
        assert_eq!(t(&"x".repeat(60)), "x".repeat(47) + "...");
    }
}
