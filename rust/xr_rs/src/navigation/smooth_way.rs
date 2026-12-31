//! `CDetailPathManager`: the way that somebody walks, point by point, and what it was to look like. [`super::detail_path`] builds it.
//!
//! Another thread may build the way while the game looks at it, as it always could. So nothing here is borrowed for longer than
//! one look, and nothing panics.

use super::detail_path::{Builder, Point, Request, Velocity, Way};
use super::ffi::list;
use super::following::{length_from, point_after};
use super::level_graph::LevelGraph;
use crate::math::scalar::similar;
use crate::math::{Vec3, EPS, EPS_L, EPS_S};
use core::cell::{Cell, UnsafeCell};
use core::ptr::null;

/// `SSmoothWay`: C++ reads the public part of it
#[repr(C)]
pub struct SmoothWay {
    points: Cell<*const Point>,
    velocities: Cell<*const Velocity>,
    count: Cell<u32>,
    velocity_count: Cell<u32>,
    /// The point that was passed last. C++ sets it too.
    at: Cell<u32>,
    /// Where a patrol goes on
    last_patrol_point: Cell<u32>,
    built_at: Cell<u32>,
    /// The cell where it ends
    dest_cell: Cell<u32>,
    /// `EDetailPathType`
    kind: Cell<u32>,
    velocity_mask: Cell<u32>,
    desirable_mask: Cell<u32>,
    extrapolate_length: Cell<f32>,
    /// C++ sets where it starts.
    start: Cell<Vec3>,
    start_direction: Cell<Vec3>,
    dest: Cell<Vec3>,
    dest_direction: Cell<Vec3>,
    /// Is it still what is wanted?
    is_actual: Cell<bool>,
    has_failed: Cell<bool>,
    in_least_time: Cell<bool>,
    minds_dest_direction: Cell<bool>,
    is_patrol: Cell<bool>,

    /// The end that was found for it
    corrected_dest: Cell<Vec3>,
    /// How long the rest is, once somebody has asked
    rest: Cell<Option<f32>>,
    way: UnsafeCell<Vec<Point>>,
    /// By their ids
    known: UnsafeCell<Vec<Velocity>>,
    aside: UnsafeCell<Vec<Point>>,
    aside_at: Cell<u32>,
    aside_last_patrol_point: Cell<u32>,
}

/// `ESmoothWish`: what C++ wants to be different
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    /// `EDetailPathType`
    Kind,
    Velocities,
    DesirableVelocities,
    /// Whether
    LeastTime,
    /// Whether
    DestDirection,
    /// Whether
    Patrol,
    /// Float
    ExtrapolateLength,
}

const NOWHERE: u32 = u32::MAX;

impl SmoothWay {
    pub fn new() -> SmoothWay {
        SmoothWay {
            points: null::<Point>().into(),
            velocities: null::<Velocity>().into(),
            count: 0.into(),
            velocity_count: 0.into(),
            at: NOWHERE.into(),
            last_patrol_point: 0.into(),
            built_at: 0.into(),
            dest_cell: NOWHERE.into(),
            kind: 0.into(),
            velocity_mask: 0.into(),
            desirable_mask: NOWHERE.into(),
            extrapolate_length: 8.0.into(),
            start: Vec3::ZERO.into(),
            start_direction: Vec3::ZERO.into(),
            dest: Vec3::ZERO.into(),
            dest_direction: Vec3::ZERO.into(),
            is_actual: false.into(),
            has_failed: false.into(),
            in_least_time: false.into(),
            minds_dest_direction: false.into(),
            is_patrol: false.into(),
            corrected_dest: Vec3::ZERO.into(),
            rest: None.into(),
            way: Vec::new().into(),
            known: Vec::new().into(),
            aside: Vec::new().into(),
            aside_at: NOWHERE.into(),
            aside_last_patrol_point: NOWHERE.into(),
        }
    }

    /// `make_inactual`
    pub fn outdate(&self) {
        self.is_actual.set(false);
    }

    /// `reinit`. It keeps the velocities and the directions.
    pub fn begin_again(&self) {
        self.is_actual.set(false);
        self.has_failed.set(false);
        self.start.set(Vec3::ZERO);
        self.dest.set(Vec3::ZERO);
        self.at.set(NOWHERE);
        self.kind.set(0);
        self.clear();
        self.desirable_mask.set(NOWHERE);
        self.velocity_mask.set(0);
        self.in_least_time.set(false);
        self.minds_dest_direction.set(false);
        self.is_patrol.set(false);
        self.built_at.set(0);
        self.extrapolate_length.set(8.0);
        self.rest.set(None);
    }

    // ---- what it is made of

    pub fn points(&self) -> &[Point] {
        // SAFETY: `change` keeps both up to date, see above.
        unsafe { list(self.points.get(), self.count.get()) }
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Point>)) {
        // SAFETY: nobody on this thread looks at it now.
        let way = unsafe { &mut *self.way.get() };
        f(way);
        self.points.set(way.as_ptr());
        self.count.set(way.len() as u32);
    }

    /// In the order of their ids
    pub fn known(&self) -> &[Velocity] {
        // SAFETY: only `learn` writes to it.
        unsafe { &*self.known.get() }
    }

    /// The point where somebody is on it
    pub fn at(&self) -> u32 {
        self.at.get()
    }
    pub(crate) fn set_at(&self, at: u32) {
        self.at.set(at);
    }
    /// Where it ends, or where its patrol goes on
    pub(super) fn end(&self) -> Option<Vec3> {
        self.points().get(self.last_patrol_point.get() as usize).map(|point| point.position)
    }
    pub fn built_at(&self) -> u32 {
        self.built_at.get()
    }

    pub fn clear(&self) {
        self.change(Vec::clear);
    }

    /// A script wants somebody to go there without a look at the cells between.
    pub fn go_straight(&self, from: Vec3, to: Vec3) {
        self.change(|way| {
            way.resize(2, Point { position: from, vertex_id: 0, velocity: 0 });
            (way[0].position, way[1].position) = (from, to);
        });
        self.at.set(0);
    }

    /// `add_velocity`: a new one for an id takes the place of the old one.
    pub fn learn(&self, velocity: Velocity) {
        // SAFETY: as in `change`.
        let known = unsafe { &mut *self.known.get() };
        match known.binary_search_by_key(&velocity.id, |known| known.id) {
            Ok(place) => known[place] = velocity,
            Err(place) => known.insert(place, velocity),
        }
        self.velocities.set(known.as_ptr());
        self.velocity_count.set(known.len() as u32);
    }

    /// Another way is tried now, and this one kept. What was kept before comes back until it is built.
    pub fn set_aside(&self) {
        self.exchange();
        self.aside_at.set(self.at.get());
        self.aside_last_patrol_point.set(self.last_patrol_point.get());
    }

    pub fn take_back(&self) {
        self.exchange();
        self.at.set(self.aside_at.get());
        self.last_patrol_point.set(self.aside_last_patrol_point.get());
    }

    fn exchange(&self) {
        // SAFETY: as in `change`.
        self.change(|way| core::mem::swap(way, unsafe { &mut *self.aside.get() }));
    }

    // ---- what is wanted

    fn want<T: Copy>(&self, what: &Cell<T>, value: T, is_same: impl FnOnce(T, T) -> bool) {
        self.is_actual.set(self.is_actual.get() && is_same(what.get(), value));
        what.set(value);
    }

    pub fn wish(&self, what: Wish, value: u32) {
        let (number, yes) = (|a, b| a == b, |a, b| a == b);
        match what {
            Wish::Kind => self.want(&self.kind, value, number),
            Wish::Velocities => self.want(&self.velocity_mask, value, number),
            Wish::DesirableVelocities => self.want(&self.desirable_mask, value, number),
            Wish::LeastTime => self.want(&self.in_least_time, value != 0, yes),
            Wish::DestDirection => self.want(&self.minds_dest_direction, value != 0, yes),
            Wish::Patrol => self.want(&self.is_patrol, value != 0, yes),
            Wish::ExtrapolateLength => self.want(&self.extrapolate_length, f32::from_bits(value), |a, b| similar(a, b, EPS)),
        }
    }

    /// Who goes it stands at `place` and looks in `direction`.
    pub fn begin_at(&self, place: Vec3, direction: Vec3, is_patrol: bool) {
        self.want(&self.is_patrol, is_patrol, |a, b| a == b);
        self.start.set(place);
        self.start_direction.set(direction);
    }

    /// `set_dest_position`. A place nearly the same leaves the way as it is.
    pub fn go_to(&self, place: Vec3) {
        if !self.dest.get().similar(place, 0.1) {
            self.corrected_dest.set(place);
        }
        self.want(&self.dest, place, |old, new| old.similar(new, 0.1));
    }

    /// `set_dest_direction`
    pub fn look_there(&self, direction: Vec3) {
        self.want(&self.dest_direction, direction, |old, new| old.similar(new, EPS_L));
    }

    // ---- how it is built

    /// The end that is wanted
    pub fn dest(&self) -> Vec3 {
        self.dest.get()
    }

    /// Does it go on past its last point, as a patrol?
    pub fn is_patrol(&self) -> bool {
        self.is_patrol.get()
    }

    /// The cell where it ends
    pub fn dest_cell(&self) -> u32 {
        self.dest_cell.get()
    }

    pub fn may_build(&self) -> bool {
        self.start.get().is_valid() && self.dest.get().is_valid()
    }

    /// `build_path`, over the cells of `level_way`. Its zones are closed.
    pub fn build(&self, graph: &LevelGraph, level_way: &[u32], now: u32) {
        // Two threads may build ways at the same time.
        thread_local!(static BUILDER: std::cell::RefCell<Builder> = Default::default());
        BUILDER.with_borrow_mut(|builder| self.build_with(builder, graph, level_way, now));
    }

    fn build_with(&self, builder: &mut Builder, graph: &LevelGraph, level_way: &[u32], now: u32) {
        let request = Request {
            level_path: level_way,
            // SAFETY: only `learn` writes to it.
            velocities: unsafe { &*self.known.get() },
            start_position: self.start.get(),
            start_direction: self.start_direction.get(),
            dest_position: self.dest.get(),
            dest_direction: self.dest_direction.get(),
            velocity_mask: self.velocity_mask.get(),
            desirable_mask: self.desirable_mask.get(),
            extrapolate_length: self.extrapolate_length.get(),
            try_min_time: self.in_least_time.get(),
            use_dest_orientation: self.minds_dest_direction.get(),
            state_patrol_path: self.is_patrol.get(),
        };
        let found = builder.build(graph, &request);
        self.has_failed.set(found != Way::Found);
        self.rest.set(None);
        self.at.set(0);
        self.corrected_dest.set(builder.corrected_dest_position);
        self.change(|way| way.clone_from(&builder.points));
        if found != Way::NoVelocity {
            self.dest_cell.set(level_way.last().copied().unwrap_or(NOWHERE));
        }
        if found == Way::Found {
            self.last_patrol_point.set(builder.last_patrol_point);
        }
        if self.reaches_its_end() {
            self.is_actual.set(true);
            self.built_at.set(now);
        }
    }

    /// `valid`
    fn reaches_its_end(&self) -> bool {
        let points = self.points();
        let end = if self.is_patrol.get() { points.get(self.last_patrol_point.get() as usize) } else { points.last() };
        end.is_some_and(|end| end.position.distance_to_xz_sqr(self.corrected_dest.get()).abs() < EPS_S)
    }

    // ---- on the way

    /// `completed`: is this the last point? If `really`, a patrol that goes on is not over at its own end.
    pub fn is_over_at(&self, really: bool, at: u32) -> bool {
        match self.points().len() as u32 {
            0 => true,
            count if really || !self.is_patrol.get() || at >= count => at >= count - 1,
            _ => at >= self.last_patrol_point.get(),
        }
    }

    /// Is it over for who goes it now?
    pub fn is_over(&self) -> bool {
        self.is_over_at(!self.is_patrol.get(), self.at.get())
    }

    pub fn is_actual(&self) -> bool {
        self.is_actual.get()
    }

    pub fn has_failed(&self) -> bool {
        self.has_failed.get()
    }

    /// Is there another point after the last one?
    pub fn is_on_the_way(&self) -> bool {
        self.at.get() < (self.points().len() as u32).saturating_sub(1)
    }

    /// `try_get_direction`: where it goes on from the last point
    pub fn direction(&self) -> Option<Vec3> {
        let at = self.at.get();
        let point = |n: u32| self.points().get(n as usize).map(|point| point.position);
        let direction = point(at.wrapping_add(1))?.sub(point(at)?);
        (!(direction.square_magnitude() < EPS_L)).then(|| direction.normalize())
    }

    fn goes_on(&self) -> bool {
        self.is_actual.get() && self.is_on_the_way()
    }

    /// `on_travel_point_change`
    pub fn passes(&self) {
        self.rest.set(None);
    }

    /// `distance_to_target`
    pub fn rest(&self) -> f32 {
        if let Some(rest) = self.rest.get() {
            return rest;
        }
        let rest = if self.goes_on() { length_from(self.points(), self.at.get()) } else { 0.0 };
        self.rest.set(Some(rest));
        rest
    }

    pub fn extrapolate_length(&self) -> f32 {
        self.extrapolate_length.get()
    }

    /// `location_on_path`
    pub fn place_after(&self, distance: f32) -> Option<Point> {
        if self.goes_on() { point_after(self.points(), self.at.get(), distance).copied() } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32) -> Point {
        Point { position: Vec3::new(x, 0.0, 0.0), vertex_id: x as u32, velocity: 1 }
    }

    #[test]
    fn what_is_wanted_makes_it_old() {
        let way = SmoothWay::new();
        way.is_actual.set(true);
        way.wish(Wish::Velocities, 0);
        way.wish(Wish::ExtrapolateLength, 8.000001f32.to_bits());
        way.go_to(Vec3::new(0.05, 0.0, 0.0));
        assert!(way.is_actual.get() && way.dest.get().x == 0.05 && way.corrected_dest.get().x == 0.0);
        way.go_to(Vec3::new(1.0, 0.0, 0.0));
        assert!(!way.is_actual.get() && way.corrected_dest.get().x == 1.0);
        for (what, value) in [(Wish::Kind, 1), (Wish::Patrol, 1), (Wish::LeastTime, 1), (Wish::DestDirection, 1), (Wish::DesirableVelocities, 1)] {
            way.is_actual.set(true);
            way.wish(what, value);
            assert!(!way.is_actual.get(), "{what:?}");
        }
    }

    #[test]
    fn along_it() {
        let way = SmoothWay::new();
        assert!(way.is_over_at(true, 0) && way.direction().is_none() && way.rest() == 0.0);
        way.change(|points| points.extend([point(0.0), point(1.0), point(3.0), point(6.0)]));
        way.at.set(1);
        way.is_actual.set(true);
        assert_eq!((way.rest(), way.direction()), (0.0, Some(Vec3::new(1.0, 0.0, 0.0))));
        way.passes();
        assert_eq!((way.rest(), way.place_after(2.5)), (5.0, Some(point(6.0))));
        way.wish(Wish::Patrol, 1);
        way.last_patrol_point.set(1);
        assert!(way.is_over_at(false, 1) && !way.is_over_at(true, 1) && way.is_over_at(true, 3));
        assert_eq!(way.place_after(2.5), None);
        way.set_aside();
        way.at.set(0);
        assert_eq!((way.count.get(), way.points().len()), (0, 0));
        way.take_back();
        assert_eq!((way.count.get(), way.at.get()), (4, 1));
    }

    #[test]
    fn the_last_velocity_of_an_id_counts() {
        let way = SmoothWay::new();
        let velocity = |id, linear| Velocity { id, linear, angular: 0.0, real_angular: 0.0 };
        for (id, linear) in [(4, 1.0), (2, 2.0), (4, 3.0)] {
            way.learn(velocity(id, linear));
        }
        let known = unsafe { &*way.known.get() };
        assert_eq!(known.iter().map(|one| (one.id, one.linear)).collect::<Vec<_>>(), [(2, 2.0), (4, 3.0)]);
    }
}
