//! The game's HUD: what it shows, how large and in which color. From `ui/UIHudStatesWnd.cpp`,
//! `ui/UIMainIngameWnd.cpp`, `ui/UIMotionIcon.cpp`, `ui/UIProgressBar.cpp`,
//! `ui/UIDoubleProgressBar.cpp`, `ui/UIProgressShape.cpp`,
//! `ui/UIActorStateInfo.cpp`, `HitMarker.cpp` and `UIZoneMap.cpp`.
//!
//! Only numbers: the C++ asks the player, the zones and the items, and shows the answers. What bars,
//! round scales and marks remember is in [`super::gauges`]. What is on the minimap is in [`super::map`], the crosshair in [`crate::crosshair`].

use crate::math::color::{argb_f, get_a, rgba, subst_alpha, Color};
use crate::math::scalar::{clamp, clamp_i, i_ceil, i_floor, is_zero, min, similar};
use crate::math::{crt, Rect, Vec2, Vec3, EPS};

/// The side of a cell of the picture with all items' icons
const CELL: f32 = 50.0;
/// The size of the screen that layout files are made for
const SCREEN_HEIGHT: f32 = 768.0;

// ---- bars ----

/// How a bar grows
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Grows {
    Right = 0,
    Up = 1,
    Left = 2,
    Down = 3,
}

/// A progress bar
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bar {
    /// What it shows now, on the way to `target`
    pub now: f32,
    pub target: f32,
    pub low: f32,
    pub high: f32,
    /// See [`Grows`]
    pub grows: u32,
    pub size: Vec2,
    /// Its color changes with what it shows: 0 no, 1 always the last of `colors`, 2 gliding from the
    /// first to the last
    pub coloring: u32,
    pub colors: [Color; 3],
}

/// How a bar is drawn
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct BarLook {
    /// Its range, which must not be empty
    pub high: f32,
    pub length: f32,
    /// If it has a color of its own
    pub color: u32,
}

impl Bar {
    pub fn grows(&self) -> Option<Grows> {
        [Grows::Right, Grows::Up, Grows::Left, Grows::Down].into_iter().find(|&g| g as u32 == self.grows)
    }

    fn high(&self) -> f32 {
        if similar(self.high, self.low, EPS) {
            self.high + EPS
        } else {
            self.high
        }
    }

    /// `CUIProgressBar::UpdateProgressBar`. The length does not allow for a range that starts
    /// above 0, as in the C++.
    pub fn look(&self) -> BarLook {
        let high = self.high();
        let part = self.now * (1.0 / (high - self.low));
        let length = match self.grows() {
            Some(Grows::Right | Grows::Left) => self.size.x * part,
            Some(Grows::Up | Grows::Down) => self.size.y * part,
            None => 0.0,
        };
        let [first, middle, last] = self.colors;
        let color = match self.coloring {
            0 => 0,
            1 => last.to_u32(),
            _ => Color::lerp3(first, middle, last, part).to_u32(),
        };
        BarLook { high, length, color }
    }

    pub fn within(&self, value: f32) -> f32 {
        clamp(value, self.low, self.high)
    }

    /// `CUIProgressBar::Update`: what it shows `dt` seconds later. None: it is there.
    pub fn glide(&self, inertia: f32, snaps: bool, dt: f32) -> Option<f32> {
        if similar(self.now, self.target, EPS) {
            return None;
        }
        let way = self.target - self.now;
        let step = (self.high() - self.low) * (1.0 - inertia) * dt;
        let step = min(step.abs(), way.abs()) * if way > 0.0 { 1.0 } else { -1.0 };
        Some(if snaps { self.target } else { self.now + step })
    }
}

/// The part of a bar of this size that is filled, from the bar's corner.
pub fn filled(grows: Grows, size: Vec2, length: f32) -> Rect {
    match grows {
        Grows::Right => Rect::new(0.0, 0.0, length, size.y),
        Grows::Up => Rect::new(0.0, size.y - length, size.x, size.y),
        Grows::Left => Rect::new(size.x - length * 1.01, 0.0, size.x, size.y),
        Grows::Down => Rect::new(0.0, 0.0, size.x, length),
    }
}

/// Two bars that compare a value with another
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Compared {
    /// The one behind and the one in front
    pub behind: f32,
    pub front: f32,
    /// 0: the same, 1: less, 2: more
    pub how: u32,
}

/// `CUIDoubleProgressBar::SetTwoPos`
pub fn compared(value: f32, other: f32) -> Compared {
    if value < other {
        Compared { behind: other, front: value, how: 1 }
    } else if value > other {
        Compared { behind: value, front: other, how: 2 }
    } else {
        Compared { behind: value, front: value, how: 0 }
    }
}

/// How full the bar of health, stamina or mind is, 0..100 in 3500 steps. Only health may be outside.
pub fn vital(value: f32, is_limited: bool) -> f32 {
    let value = if is_limited { clamp(value, 0.0, 1.0) } else { value };
    i_ceil(value * 100.0 * 35.0) as f32 / 35.0
}

/// If health has changed so much since the last time that its bar blinks.
pub fn is_felt(health: f32, last: f32, limit: f32) -> bool {
    (health - last).abs() > limit
}

/// The bars of the inventory: `value` of `most`, in whole sticks.
pub fn sticks(value: f32, most: f32, count: f32) -> f32 {
    (value / most * count).floor() / count
}

// ---- round scales ----

/// A round scale of sectors that light up one after the other
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dial {
    /// Its place on the screen, and that of its picture, in points of a texture of the size `texture`
    pub place: Rect,
    pub picture: Rect,
    pub texture: Vec2,
    pub from: f32,
    pub to: f32,
    pub value: f32,
    pub is_clockwise: u32,
    pub is_soft: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialPoint {
    pub at: Vec2,
    pub color: u32,
    pub uv: Vec2,
}

/// `calc_color`: how bright sector `i` is, the first being 1.
fn brightness(i: u32, count: u32, value: f32, is_soft: bool) -> f32 {
    let lit = value / 1.0 * (count.wrapping_add(1)) as f32;
    if is_soft {
        1.0 / (crt::expf((i as f32 - lit) * 0.9) + 1.0)
    } else if (i as f32) < lit {
        1.0
    } else {
        0.0
    }
}

impl Dial {
    /// `CUIProgressShape::Draw`: a triangle for each sector.
    pub fn draw(&self, to: &mut [DialPoint]) {
        let count = (to.len() / 3) as u32;
        let middle = self.place.center();
        let picture = Rect::from_corners(self.picture.lt().div_v(self.texture), self.picture.rb().div_v(self.texture));
        let middle_uv = picture.center();
        let radius = -((self.place.x2 - self.place.x1) / 2.0);
        let radius_uv = -((picture.x2 - picture.x1) / 2.0);
        let edge = |angle: f32| {
            let (sin, cos) = (crt::sinf(angle), crt::cosf(angle));
            let on = |radius: f32, middle: Vec2| Vec2::new(radius * sin, radius * cos).add(middle);
            (on(radius, middle), on(radius_uv, middle_uv))
        };
        let range = (self.to - self.from).abs();
        let range = if self.is_clockwise != 0 { -range } else { range };

        let mut angle = self.from;
        let mut before = edge(angle);
        for (i, points) in (1..).zip(to.chunks_exact_mut(3)) {
            let color = argb_f(brightness(i, count, self.value, self.is_soft != 0), 1.0, 1.0, 1.0);
            angle += range / count as f32;
            let after = edge(angle);
            let (a, b) = if self.is_clockwise != 0 { (before, after) } else { (after, before) };
            for (point, (at, uv)) in points.iter_mut().zip([(middle, middle_uv), a, b]) {
                *point = DialPoint { at, color, uv };
            }
            before = after;
        }
    }
}

// ---- the item in the hands and icons ----

/// Where an icon is on the picture with all of them. `cells` are its corner and size.
pub fn icon(cells: &Rect) -> Rect {
    let corner = Vec2::new(cells.x1 * CELL, cells.y1 * CELL);
    Rect::from_corners(corner, Vec2::new(cells.x2 * CELL, cells.y2 * CELL).add(corner))
}

/// The size of the ammo's icon. Wide ones are made narrower.
pub fn ammo_icon_size(picture: &Rect, kx: f32) -> Vec2 {
    let size = Vec2::new(picture.x2 - picture.x1, picture.y2 - picture.y1);
    let width = if size.x > 2.01 * CELL { CELL * 1.5 } else { size.x * 0.8 };
    Vec2::new(width * kx, size.y * 0.8)
}

/// The colors of the numbers of three kinds of ammo and of grenades. `kind` is the one in use.
pub fn ammo_colors(kind: u32, throws_grenades: bool) -> [u32; 4] {
    [kind == 0, kind == 1, kind == 2, throws_grenades].map(|is_on| rgba(238, 155, 23, if is_on { 255 } else { 150 }))
}

/// The icon of an item on the ground
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PickUp {
    pub picture: Rect,
    pub size: Vec2,
    pub at: Vec2,
}

/// `CUIMainIngameWnd::UpdatePickUpItem`. `frame` is where it must fit, corner and size. It is
/// never enlarged.
pub fn pick_up(cells: [i32; 4], frame: [f32; 4], kx: f32) -> PickUp {
    let [x, y, width, height] = cells.map(|v| v as f32 * CELL);
    let [left, top, room_x, room_y] = frame;
    let fit = |room: f32, size: f32| if room / size > 1.0 { 1.0 } else { room / size };
    let (scale_x, scale_y) = (fit(room_x, width), fit(room_y, height));
    let scale = if scale_x < scale_y { scale_x } else { scale_y };
    let size = Vec2::new(width * scale * kx, height * scale);
    PickUp {
        picture: Rect::new(x, y, width + x, height + y),
        size,
        at: Vec2::new(left + (room_x - size.x) / 2.0, top + (room_y - size.y) / 2.0),
    }
}

/// The colors of a quick slot: its number and its icon.
pub fn quick_slot(is_set: bool, count: u32) -> [u32; 2] {
    let white = |alpha| rgba(255, 255, 255, alpha);
    match (is_set, count) {
        (false, _) => [white(255), white(0)],
        (true, 0) => [white(0), white(100)],
        (true, _) => [white(255); 2],
    }
}

/// The name of a quick slot's key: the first letters, but only one if a comma is the third.
pub fn key_name(text: &[u8]) -> &[u8] {
    match text {
        [_, _, b',', ..] => &text[..1],
        _ => &text[..text.len().min(3)],
    }
}

// ---- zones ----

/// `ALife::EHitType`, as far as zones have it
pub mod hit {
    pub const BURN: u32 = 0;
    pub const SHOCK: u32 = 1;
    pub const CHEMICAL_BURN: u32 = 2;
    pub const RADIATION: u32 = 3;
    pub const TELEPATIC: u32 = 4;
    pub const LIGHT_BURN: u32 = 10;
}
/// `ALife::EInfluenceType`: radiation, fire, acid, mind, electricity
pub const ZONES: usize = 5;

/// `CUIHudStatesWnd::get_indik_type`. [`ZONES`]: no zone does that.
pub fn zone_of(hit: u32) -> u32 {
    match hit {
        hit::RADIATION => 0,
        hit::BURN | hit::LIGHT_BURN => 1,
        hit::CHEMICAL_BURN => 2,
        hit::TELEPATIC => 3,
        hit::SHOCK => 4,
        _ => ZONES as u32,
    }
}

/// `EBoostParams`: what the player can take against a hit. None: nothing.
pub fn remedy(hit: u32) -> Option<u32> {
    match hit {
        hit::CHEMICAL_BURN => Some(7),
        hit::RADIATION => Some(5),
        hit::TELEPATIC => Some(6),
        _ => None,
    }
}

/// How strong a zone is with a source of this power added.
pub fn stronger(now: f32, power: f32) -> f32 {
    let power = clamp(power, 0.0, 1.1);
    if now < power {
        power
    } else {
        now
    }
}

/// What was felt of a zone fades.
pub fn fade(power: f32, dt: f32) -> f32 {
    let power = if dt < 1.0 { power * (0.9 * (1.0 - dt)) } else { power };
    if power < 0.01 {
        0.0
    } else {
        power
    }
}

/// A zone nearby and the detector that ticks
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Near {
    pub dist: f32,
    pub radius: f32,
    /// How far such a zone is felt. 5 metres for those that are none of [`ZONES`]
    pub reach: f32,
    pub power: f32,
    /// Seconds between two ticks, close and far
    pub fast: f32,
    pub slow: f32,
    /// Seconds since the last
    pub since: f32,
    pub is_known: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Tick {
    pub period: f32,
    pub since: f32,
    pub is_due: u32,
}

/// A part of `CUIHudStatesWnd::UpdateZones`: when the detector ticks.
pub fn tick(zone: &Near, dt: f32) -> Tick {
    let power = clamp(zone.power, 0.0, 1.1);
    // The C++ means to divide by the radius and the reach, but this is what it does.
    let unknown = zone.is_known == 0;
    let by = if zone.radius + unknown as u32 as f32 != 0.0 { 5.0 } else { zone.reach + 0.1 };
    let mut far = zone.dist / by - 0.1;
    if zone.dist < zone.radius + 0.9 * zone.reach {
        far *= 0.6;
        if zone.dist < zone.radius {
            far *= 0.3;
            far *= 2.5 - 2.0 * power;
        }
    }
    let far = clamp(far, 0.0, 1.0);
    let period = zone.fast + (zone.slow - zone.fast) * (far * far);
    let is_due = zone.since > period;
    Tick { period, since: if is_due { 0.0 } else { zone.since + dt }, is_due: is_due as u32 }
}

/// The light of a zone
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Danger {
    /// 0: out, 1: green, 2: yellow, 3: red
    pub light: u32,
    pub harm: f32,
}

/// `CUIHudStatesWnd::UpdateIndicatorType` and `FakeUpdateIndicatorType`, where scripts give the power
/// as a part of `most`, and the player's protection is turned into one.
pub fn danger(power: f32, protection: f32, limit: f32, most: f32, is_fake: bool) -> Danger {
    let protection = if is_fake { protection / most } else { protection };
    let is_safe = if is_fake { power < protection } else { power <= protection };
    let light = if power < EPS {
        0
    } else if is_safe {
        1
    } else if power - protection < limit {
        2
    } else {
        let over = power - protection;
        return Danger { light: 3, harm: if is_fake { over } else { over / most } };
    };
    Danger { light, harm: 0.0 }
}

// ---- lights of the player's state: 0 out, 1 green, 2 yellow, 3 red ----

/// Bleeding and radiation
pub fn wound_light(value: f32) -> u32 {
    if is_zero(value, EPS) {
        0
    } else if value < 0.35 {
        1
    } else if value < 0.7 {
        2
    } else {
        3
    }
}

pub fn hunger_light(satiety: f32, critical: f32) -> u32 {
    let part = (satiety - critical) / if satiety >= critical { 1.0 - critical } else { critical };
    if part > 0.5 {
        0
    } else if part > 0.0 {
        1
    } else if part > -0.5 {
        2
    } else {
        3
    }
}

/// Outfit and helmet
pub fn wear_light(condition: f32) -> u32 {
    light_below(condition, 0.75, 0.5, 0.25)
}

/// A weapon that misfires from the condition `start` on, and most often from `end` on
pub fn weapon_light(condition: f32, start: f32, end: f32) -> u32 {
    light_below(condition, start, (start + end) / 2.0, end)
}

// Written this way round for numbers that are none.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn light_below(condition: f32, start: f32, yellow: f32, red: f32) -> u32 {
    if !(condition < start) {
        0
    } else if condition > yellow {
        1
    } else if condition > red {
        2
    } else {
        3
    }
}

/// Too much to carry
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn weight_light(weight: f32, most: f32) -> u32 {
    if !(weight >= most - 10.0) {
        0
    } else if weight > most {
        3
    } else {
        2
    }
}

/// `CUIMainIngameWnd::UpdateBoosterIndicators`: which icon stands for something the player has taken:
/// mind, radiation, chemicals, wounds, weight, health, strength, cleaning. None: it has none.
pub fn booster_icon(kind: u32) -> Option<u32> {
    Some(match kind {
        0 => 5,
        1 => 6,
        2 => 7,
        3 => 3,
        4 => 4,
        10 | 5 => 1,
        11 | 6 => 0,
        12 | 7 => 2,
        _ => return None,
    })
}

/// It blinks before it ends.
pub fn is_ending(time: f32) -> bool {
    time <= 3.0
}

/// The color of the icon for files being read: it goes out within a second. None: it is out.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn disk_light(start: f32, now: f32) -> Option<u32> {
    let alpha = clamp_i(i_floor(255.0 * (1.0 - (now - start) / 1.0)), 0, 255);
    (!(start + 1.0 < now)).then(|| rgba(255, 255, 255, alpha as u32))
}

/// How loud the player is, for the scale around the minimap: 0..1.
pub fn noise(loudness: f32) -> f32 {
    clamp(i_floor(loudness * 100.0) as i16 as f32, 0.0, 100.0) / 100.0
}

// ---- marks of hits and grenades ----

/// The heading of something seen from the player.
pub fn heading_to(at: Vec3, player: Vec3) -> f32 {
    at.sub(player).normalize().h()
}

/// Where a hit that flew this way came from.
pub fn heading_from(dir: Vec3) -> f32 {
    dir.mul(-1.0).h()
}

/// If a mark's animation goes on after `time` seconds. Those of grenades are `speed` times as fast.
pub fn is_mark_active(time: f32, speed: f32, length: f32) -> bool {
    speed * time < length
}

/// A mark's color with the brightness of its animation.
pub fn mark_color(color: u32, animation: u32) -> u32 {
    subst_alpha(color, get_a(animation))
}

/// The heading of what turns with the camera: the minimap, the compass and the marks.
pub fn camera_heading(dir: Vec3) -> f32 {
    -dir.h()
}

// ---- the minimap ----

/// The minimap's frame, and the picture around it
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Frame {
    pub at: Vec2,
    pub size: Vec2,
    pub around: Vec2,
}

/// A part of `CUIZoneMap::Init`: parts of the screen's height become points. `kx` makes up for wide
/// screens, and is 1 if the layout file does not want that.
pub fn minimap(at: Vec2, size: Vec2, around_height: f32, kx: f32, mode: i32, is_round: bool) -> Frame {
    let size = if mode == 1 {
        let size = if is_round {
            let side = if size.x < size.y { size.x } else { size.y };
            Vec2::new(side, side)
        } else {
            Vec2::new(size.x * kx, size.y)
        };
        size.mul(SCREEN_HEIGHT)
    } else {
        let height = size.y * (SCREEN_HEIGHT * kx);
        Vec2::new(height / kx, height)
    };
    let height = around_height * SCREEN_HEIGHT;
    Frame { at: at.mul(SCREEN_HEIGHT), size, around: Vec2::new(height * kx, height) }
}

/// The size of the level's map in the minimap. `zoom` is the level's own, or 1.
pub fn minimap_size(frame_width: f32, zoom: f32, bound: &Rect) -> Vec2 {
    let zoom = frame_width / 100.0 * zoom;
    Vec2::new((bound.x2 - bound.x1) * zoom, (bound.y2 - bound.y1) * zoom)
}

/// The scales of light and noise around the minimap: their middle and their size.
pub fn scales(frame: Vec2, part: f32, kx: f32) -> (Vec2, Vec2) {
    (Vec2::new(frame.x / 2.0, frame.y / 2.0), frame.mul(part * kx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(now: f32, grows: Grows) -> Bar {
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        Bar { now, target: 100.0, low: 0.0, high: 100.0, grows: grows as u32, size: Vec2::new(200.0, 10.0), coloring: 1, colors: [white; 3] }
    }

    #[test]
    fn bars() {
        assert_eq!(bar(50.0, Grows::Right).look(), BarLook { high: 100.0, length: 100.0, color: 0xffff_ffff });
        assert_eq!(bar(50.0, Grows::Up).look().length, 5.0);
        assert_eq!(bar(50.0, Grows::Up).glide(0.0, false, 0.25), Some(75.0));
        assert_eq!(bar(50.0, Grows::Up).glide(0.0, true, 0.25), Some(100.0));
        assert_eq!(bar(100.0, Grows::Up).glide(0.0, true, 0.25), None);
        assert_eq!(filled(Grows::Up, Vec2::new(200.0, 10.0), 4.0), Rect::new(0.0, 6.0, 200.0, 10.0));
        assert_eq!(vital(1.5, true), 100.0);
        assert_eq!(sticks(0.5, 1.0, 31.0), 15.0 / 31.0);
        assert_eq!(compared(1.0, 2.0), Compared { behind: 2.0, front: 1.0, how: 1 });
    }

    #[test]
    fn lights() {
        assert_eq!([0.0, 0.1, 0.35, 0.7].map(wound_light), [0, 1, 2, 3]);
        assert_eq!([0.8, 0.6, 0.4, 0.1].map(wear_light), [0, 1, 2, 3]);
        assert_eq!([39.0, 40.0, 50.0, 50.1].map(|w| weight_light(w, 50.0)), [0, 2, 2, 3]);
        assert_eq!([0.9, 0.6, 0.3, 0.1].map(|s| hunger_light(s, 0.5)), [0, 1, 2, 3]);
    }

    #[test]
    fn zones() {
        assert_eq!(danger(0.0, 0.0, 0.1, 1.0, false).light, 0);
        assert_eq!(danger(0.5, 0.5, 0.1, 1.0, false).light, 1);
        assert_eq!(danger(0.5, 0.5, 0.1, 1.0, true).light, 2);
        assert_eq!(danger(1.0, 0.5, 0.1, 2.0, false), Danger { light: 3, harm: 0.25 });
        let zone = Near { dist: 0.0, radius: 3.0, reach: 5.0, power: 1.0, fast: 0.1, slow: 2.0, since: 0.2, is_known: 1 };
        assert_eq!(tick(&zone, 0.1), Tick { period: 0.1, since: 0.0, is_due: 1 });
        assert_eq!(fade(0.01, 0.1), 0.0);
    }

    #[test]
    fn keys() {
        assert_eq!(key_name(b"F1, x"), b"F");
        assert_eq!(key_name(b"F1"), b"F1");
        assert_eq!(key_name(b"Numpad"), b"Num");
        assert_eq!(key_name(b""), b"");
    }
}
