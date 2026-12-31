//! The rules of zones, from `CustomZone.cpp` and the kinds of zone built on it: how hard a zone hits and pulls at which distance, when
//! it goes on and off, how the wind and the flash of a blowout go. What a zone does with them is in [`super`].
//!
//! Distances and powers are computed operation for operation as in C++.

use crate::collide_form::{Zone, ZoneShape};
use crate::math::scalar::{clamp, is_zero, max};
use crate::math::{crt, Matrix, Vec3, EPS, EPS_L, EPS_S};

/// `CCustomZone::EZoneState`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Idle,
    /// Something has come in.
    Awaking,
    Blowout,
    /// It gathers strength after a blowout.
    Accumulate,
    Disabled,
}

impl State {
    /// As an event says it
    pub fn of(number: u8) -> Option<State> {
        [State::Idle, State::Awaking, State::Blowout, State::Accumulate, State::Disabled].get(usize::from(number)).copied()
    }

    /// What comes after it. `is_busy`: something in the zone keeps it going.
    pub fn next(self, is_busy: bool) -> State {
        match self {
            State::Awaking => State::Blowout,
            State::Blowout => State::Accumulate,
            State::Accumulate if is_busy => State::Blowout,
            _ => State::Idle,
        }
    }
}

/// `UpdateOnOffState`: for zones that go on and off by the clock. All times in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timetable {
    pub start: u32,
    pub shift: u32,
    pub on: u32,
    pub off: u32,
}

impl Timetable {
    pub fn is_on(&self, now: u32) -> bool {
        let round = self.on.wrapping_add(self.off);
        // the C++ stopped at a round of no time
        let t = now.wrapping_sub(self.start).wrapping_add(self.shift).checked_rem(round).unwrap_or(0);
        t < self.on || t >= round
    }
}

/// Whether a moment is in the time from `previous` to `now`.
pub fn passed(moment: u32, previous: i32, now: i32) -> bool {
    moment >= previous as u32 && moment < now as u32
}

/// `CalcDistanceTo`: how far `from` is from the nearest shape of a zone, and how large that one is.
/// `None` if there is none.
pub fn nearest_shape(from: Vec3, xform: &Matrix, radius: f32, shapes: &[ZoneShape]) -> Option<(f32, f32)> {
    if let [_] = shapes {
        return Some((from.distance_to(xform.c), radius));
    }
    let mut nearest = (f32::MAX, None);
    for shape in shapes.iter().filter_map(|s| s.get()) {
        let at = match shape {
            Zone::Sphere(s) => s.p,
            Zone::Box(b) => b.place.c,
        };
        let distance = from.distance_to(xform.transform_tiny(at));
        if distance < nearest.0 {
            nearest = (distance, Some(shape));
        }
    }
    let radius = match nearest.1? {
        Zone::Sphere(s) => s.r,
        Zone::Box(b) => max(max(b.place.i.magnitude(), b.place.j.magnitude()), b.place.k.magnitude()),
    };
    Some((nearest.0, radius))
}

/// How strong a zone is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Strength {
    /// `m_fMaxPower`, or `m_fSecondaryHitPower`
    pub max: f32,
    /// How fast it gets weaker towards the edge.
    pub attenuation: f32,
    /// `m_fEffectiveRadius`: which part of the radius it reaches.
    pub reach: f32,
}

impl Strength {
    /// `RelativePower`: 1 in the center, 0 outside.
    pub fn relative(&self, distance: f32, shape_radius: f32) -> f32 {
        let radius = shape_radius * self.reach;
        let power = if radius < distance { 0.0 } else { 1.0 - self.attenuation * (distance / radius) * (distance / radius) };
        if power < 0.0 {
            0.0
        } else {
            power
        }
    }

    /// `Power`
    pub fn power(&self, distance: f32, shape_radius: f32) -> f32 {
        self.max * self.relative(distance, shape_radius)
    }
}

/// `CAmebaZone::distance_to_center`: only the x axis counts, twice. As in C++; z was meant.
pub fn distance_by_x(from: Vec3, to: Vec3) -> f32 {
    ((to.x - from.x) * (to.x - from.x) + (to.x - from.x) * (to.x - from.x)).sqrt()
}

/// `CMosquitoBald`: from the edge of an object
pub fn distance_of_edge(from: Vec3, radius: f32, to: Vec3) -> f32 {
    let distance = from.distance_to(to) - radius;
    if distance > 0.0 {
        distance
    } else {
        0.0
    }
}

/// `CRadioactiveZone::Affect`: ten small hits a second, however often this is called. `done`: up to when the object has had its hits.
/// Returns how many it gets now, and how strong each is.
pub fn radiation(power: f32, now: f32, done: &mut f32) -> (u32, f32) {
    const STEP: f32 = 0.1;
    if *done + STEP > now {
        return (0, 0.0);
    }
    *done = clamp(*done, now - STEP * 3.0, now);
    if power < EPS {
        *done = now;
        return (0, 0.0);
    }
    let mut hits = 0;
    while *done + STEP < now {
        let next = *done + STEP;
        if next == *done {
            break; // after 24 days the C++ hung here
        }
        *done = next;
        hits += 1;
    }
    (hits, power * STEP)
}

/// `CBaseGraviZone::Affect`: what an object is drawn by, or thrown
#[derive(Clone, Copy, Debug)]
pub struct Grip {
    /// From the object to the center
    pub dir: Vec3,
    /// What the pull or the throw goes by
    pub distance: f32,
    pub throws: bool,
}

impl Grip {
    /// `throw_radius`: the part of the zone in which it throws, once it `is_time`. `is_local`: this computer moves the object.
    pub fn new(object: Vec3, center: Vec3, radius: f32, throw_radius: f32, is_local: bool, is_time: bool) -> Grip {
        let way = center.sub(object);
        let distance = way.magnitude();
        let dir = if !is_zero(distance, EPS_S) { way.mul(1.0 / distance) } else { Vec3::new(0.0, 1.0, 0.0) };
        if distance / radius > throw_radius && is_local {
            Grip { dir, distance, throws: false }
        } else {
            Grip { dir, distance: if is_time { distance } else { throw_radius * radius }, throws: is_time }
        }
    }
}

/// `AffectPullAlife`: the speed that somebody alive gets. `strength` is relative.
pub fn pull_alive(strength: f32, impulse: f32, dir: Vec3) -> Vec3 {
    let r = strength;
    dir.mul(impulse * r * r * r * r * r)
}

/// The wind of a blowout, for a player nearby: when it starts, is strongest and ends
#[derive(Clone, Copy, Debug, Default)]
pub struct Wind {
    pub start: u32,
    pub peak: u32,
    pub end: u32,
    pub max: f32,
}

impl Wind {
    /// `WIND_RADIUS`
    pub fn is_far(distance: f32, radius: f32) -> bool {
        distance > 4.0 * radius
    }

    /// `UpdateWind`: how strong it is. `before`: the wind before the blowout. None: it is over.
    pub fn strength(&self, time: u32, before: f32) -> Option<f32> {
        if self.end < time {
            return None;
        }
        let (part, whole) = if self.peak > time {
            (self.peak - time, self.peak.wrapping_sub(self.start))
        } else {
            (time - self.peak, self.end.wrapping_sub(self.peak))
        };
        Some(clamp(self.max + (before - self.max) * part as f32 / whole as f32, 0.0, 1.0))
    }
}

/// `UpdateBlowoutLight`: how bright the flash of a blowout still is. `length` is in seconds. None: it is over.
pub fn flash(now: u32, end: f32, length: f32) -> Option<f32> {
    let now = now as f32;
    if end <= now || end.is_nan() {
        return None;
    }
    let left = clamp(end - now, 0.0, length * 1000.0);
    Some(crt::powf(left / (length * 1000.0) + EPS_L, 0.15))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_goes_through_its_states() {
        assert_eq!(State::Awaking.next(true), State::Blowout);
        assert_eq!(State::Blowout.next(false), State::Accumulate);
        assert_eq!(State::Accumulate.next(true), State::Blowout);
        assert_eq!(State::Accumulate.next(false), State::Idle);
    }

    #[test]
    fn a_moment_passes_once() {
        assert!(passed(0, 0, 10) && !passed(10, 0, 10) && passed(10, 10, 21));
        assert!(!passed(0, 0, 0));
    }

    #[test]
    fn power_falls_off_to_the_edge() {
        let s = Strength { max: 2.0, attenuation: 1.0, reach: 0.5 };
        assert_eq!([0.0, 2.5, 5.0, 6.0].map(|d| s.power(d, 10.0)), [2.0, 1.5, 0.0, 0.0]);
    }

    #[test]
    fn radiation_does_not_hang_after_weeks() {
        assert!(radiation(1.0, 8_000_000.0, &mut 7_999_990.0).0 <= 1);
    }

    #[test]
    fn time_without_radiation_is_not_made_up_for() {
        let mut done = 1.0;
        assert_eq!(radiation(0.0, 2.0, &mut done).0, 0);
        assert_eq!((done, radiation(1.0, 2.05, &mut done).0), (2.0, 0));
        assert_eq!(radiation(1.0, 2.25, &mut done).0, 2);
    }

    #[test]
    fn nothing_divides_by_no_time() {
        assert!(Timetable { on: 1, off: u32::MAX, ..Default::default() }.is_on(5));
    }
}
