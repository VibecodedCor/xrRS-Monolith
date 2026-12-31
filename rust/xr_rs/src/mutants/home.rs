//! The home of a mutant, and where in it the mutant goes: `CMonsterHome` in
//! `src/xrGame/ai/monsters/monster_home.cpp`, bit for bit.
//!
//! A home is a node of the level, or the points of a patrol path, and three distances around them. The path
//! is copied when the home is set, so nothing is asked to know whether a place is at home.

use super::fight::{middle_radius, place_aside, ring};
use crate::math::{Vec3, PI};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;

/// No node, and no path
const NOTHING: u32 = u32::MAX;

/// `SHomePoint`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub(super) node: u32,
    /// If it is not, `node_place` is not set.
    pub(super) is_valid: u32,
    pub(super) node_place: Vec3,
    /// Where the path has it
    pub(super) place: Vec3,
}

/// `SHomeSettings`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub(super) least: f32,
    pub(super) middle: f32,
    pub(super) most: f32,
    pub(super) has_middle: u32,
    pub(super) least_move: u32,
    pub(super) most_move: u32,
    pub(super) is_aggressive: u32,
}

/// `SHome`: what C++ reads
#[repr(C)]
struct Shown {
    least: Cell<f32>,
    middle: Cell<f32>,
    most: Cell<f32>,
    is_aggressive: Cell<u32>,
    /// Both a path and a node
    has_home: Cell<u32>,
}

#[repr(C)]
pub struct Home {
    shown: Shown,
    path: RefCell<Option<Vec<Point>>>,
    node: Cell<Point>,
    /// How far it goes at a time
    moves: Cell<(u32, u32)>,
}

const NO_POINT: Point = Point { node: NOTHING, is_valid: 0, node_place: Vec3::ZERO, place: Vec3::ZERO };

/// `EHomeAsk`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Ask {
    /// A number below that
    Roll,
    /// Floats
    RollBetween,
    /// Node
    IsValid,
    /// Node
    IsAccessible,
}

/// `SHomeHost`: the level, and the mutant
#[repr(C)]
pub struct Host {
    pub(super) ctx: *mut c_void,
    pub(super) ask: unsafe extern "C-unwind" fn(ctx: *mut c_void, what: Ask, a: u32, b: u32) -> u32,
    /// A node that is so far from this one, or [`NOTHING`]
    pub(super) node_around: unsafe extern "C-unwind" fn(ctx: *mut c_void, node: u32, from: f32, to: f32, tries: u32) -> u32,
    /// The node of a cover that is so far from this place, or [`NOTHING`]
    pub(super) cover_around: unsafe extern "C-unwind" fn(ctx: *mut c_void, place: &Vec3, from: f32, to: f32) -> u32,
    /// Whether there is a node, and which
    pub(super) node_at: unsafe extern "C-unwind" fn(ctx: *mut c_void, place: &Vec3, node: &mut u32) -> u32,
    pub(super) place_of: unsafe extern "C-unwind" fn(ctx: *mut c_void, node: u32, place: &mut Vec3),
    /// Where the mutant is, and where it looks
    pub(super) place: Vec3,
    pub(super) dir: Vec3,
    pub(super) node: u32,
}

// SAFETY of all of these: C++ promises it, see `xr_rs_mutant_home_choose`.
impl Host {
    fn roll(&self, count: u32) -> u32 {
        unsafe { (self.ask)(self.ctx, Ask::Roll, count, 0) }
    }

    fn roll_between(&self, (from, to): (f32, f32)) -> f32 {
        f32::from_bits(unsafe { (self.ask)(self.ctx, Ask::RollBetween, from.to_bits(), to.to_bits()) })
    }

    fn is_valid(&self, node: u32) -> bool {
        unsafe { (self.ask)(self.ctx, Ask::IsValid, node, 0) != 0 }
    }

    fn is_accessible(&self, node: u32) -> bool {
        unsafe { (self.ask)(self.ctx, Ask::IsAccessible, node, 0) != 0 }
    }

    fn node_around(&self, node: u32, (from, to): (f32, f32), tries: u32) -> Option<u32> {
        some(unsafe { (self.node_around)(self.ctx, node, from, to, tries) })
    }

    fn cover_around(&self, place: Vec3, (from, to): (f32, f32)) -> u32 {
        unsafe { (self.cover_around)(self.ctx, &place, from, to) }
    }

    fn node_at(&self, place: Vec3) -> Option<u32> {
        let mut node = NOTHING;
        (unsafe { (self.node_at)(self.ctx, &place, &mut node) } != 0).then_some(node)
    }

    fn place_of(&self, node: u32) -> Vec3 {
        let mut place = Vec3::ZERO;
        unsafe { (self.place_of)(self.ctx, node, &mut place) };
        place
    }

    /// If it can go there
    fn itself_or_own(&self, node: u32) -> u32 {
        if self.is_accessible(node) {
            node
        } else {
            self.node
        }
    }

    /// Tries places aside of the direction: up to `aside` at first, then in `farther`. Returns the node of
    /// the place, if there is one.
    fn look_aside(&self, from: Vec3, dir: Vec3, distance: f32, aside: f32, farther: (f32, f32)) -> Option<u32> {
        (1..=11).find_map(|i| {
            let angles = if i <= 5 {
                (-aside, aside)
            } else if self.roll(2) == 1 {
                (-farther.1, -farther.0)
            } else {
                farther
            };
            self.node_at(place_aside(from, dir, self.roll_between(angles), distance))
        })
    }
}

fn some(node: u32) -> Option<u32> {
    (node != NOTHING).then_some(node)
}

/// What scripts are told: whether it is aggressive there, and how far it goes
impl Home {
    pub(crate) fn told(&self, own: Vec3) -> (Vec3, [f32; 3], bool, bool, bool) {
        let has = self.is_there();
        let radii = [self.least(), self.middle(), self.shown.most.get()];
        (self.place(own), radii, self.is_aggressive(), has, has && self.is_home(own, radii[2]))
    }
}

impl Home {
    pub(super) fn new() -> Self {
        let shown = Shown {
            least: Cell::new(0.0),
            middle: Cell::new(0.0),
            most: Cell::new(0.0),
            is_aggressive: Cell::new(0),
            has_home: Cell::new(0),
        };
        Self { shown, path: RefCell::new(None), node: Cell::new(NO_POINT), moves: Cell::new((7, 10)) }
    }

    pub(super) fn is_there(&self) -> bool {
        self.shown.has_home.get() != 0
    }

    pub(super) fn is_aggressive(&self) -> bool {
        self.shown.is_aggressive.get() != 0
    }

    pub(super) fn least(&self) -> f32 {
        self.shown.least.get()
    }

    pub(super) fn middle(&self) -> f32 {
        self.shown.middle.get()
    }

    pub(super) fn most(&self) -> f32 {
        self.shown.most.get()
    }

    fn set_radii(&self, new: &Settings) {
        self.shown.least.set(new.least);
        self.shown.most.set(new.most);
        self.shown.middle.set(middle_radius(new.least, new.most, new.middle, new.has_middle != 0));
        self.shown.is_aggressive.set(new.is_aggressive);
    }

    fn set_place(&self, path: Option<Vec<Point>>, node: Point) {
        self.shown.has_home.set((path.is_some() && node.node != NOTHING).into());
        *self.path.borrow_mut() = path;
        self.node.set(node);
    }

    /// `set_move_dists`
    pub(super) fn set_moves(&self, least: u32, most: u32) {
        if most > least {
            self.moves.set((least, most));
        }
    }

    fn some_point(&self, host: &Host) -> Option<Point> {
        let count = self.path.borrow().as_ref()?.len();
        let i = host.roll(count as u32);
        self.path.borrow().as_ref()?.get(i as usize).copied()
    }

    /// A point of the path, or the node that was given, or where the mutant is
    fn centre(&self, host: &Host) -> u32 {
        if let Some(point) = self.some_point(host) {
            return point.node;
        }
        let home = self.node.get();
        if home.is_valid != 0 {
            home.node
        } else {
            host.node
        }
    }

    /// From the smallest radius to the middle between that and the largest
    fn inner_ring(&self) -> (f32, f32) {
        let least = self.shown.least.get();
        (least, least + (self.shown.most.get() - least) / 2.0)
    }

    /// `get_place_in_min_home`
    fn near_middle(&self, host: &Host) -> u32 {
        self.in_ring((1.0, self.shown.least.get()), host)
    }

    /// `get_place_in_max_home`
    fn far_out(&self, host: &Host) -> u32 {
        self.in_ring((self.shown.least.get(), self.shown.most.get()), host)
    }

    fn in_ring(&self, ring: (f32, f32), host: &Host) -> u32 {
        let around = self.centre(host);
        host.node_around(around, ring, 5).unwrap_or_else(|| host.itself_or_own(around))
    }

    /// `get_place_in_mid_home`: a few steps ahead as long as it is between the inner radii
    fn about(&self, host: &Host) -> u32 {
        let (least, most) = self.moves.get();
        let distance = least.wrapping_add(host.roll(most.wrapping_sub(least))) as i32 as f32;
        let (inner, outer) = (self.shown.least.get(), self.shown.middle.get());

        let around;
        let found;
        if !self.is_home(host.place, outer) || self.is_home(host.place, inner) {
            around = self.centre(host);
            found = host.node_around(around, (inner, outer), 5);
        } else if let Some(ahead) = host.look_aside(host.place, host.dir, distance, PI / 4.0, (PI / 4.0, PI / 3.0)) {
            around = ahead;
            found = some(ahead);
        } else {
            around = host.node;
            found = host.node_around(around, (distance - 1.0, distance), 5);
        }
        let node = match found {
            Some(node) => node,
            None if host.is_valid(around) => host.itself_or_own(around),
            None => host.node,
        };

        if host.is_valid(node) && self.is_home(host.place_of(node), outer) {
            node
        } else {
            self.near_middle(host)
        }
    }

    /// `get_place_in_max_home_to_direction`: where an enemy is, for example
    fn towards(&self, dir: Vec3, host: &Host) -> u32 {
        let (least, middle, most) = (self.shown.least.get(), self.shown.middle.get(), self.shown.most.get());
        let from = self.place(host.place);
        // Near a place aside, or the place itself
        let try_towards = |distance: f32, aside: f32, farther: (f32, f32)| {
            let ahead = host.look_aside(from, dir, distance, aside, farther).and_then(some)?;
            host.node_around(ahead, (1.0, (most - middle) / 2.0), 5)
                .or_else(|| (host.is_valid(ahead) && host.is_accessible(ahead)).then_some(ahead))
        };
        try_towards(ring(middle, most), PI / 5.0, (PI / 5.0, PI / 4.0))
            .or_else(|| try_towards(ring(least, middle), PI / 3.0, (PI / 5.0, PI / 3.0)))
            .or_else(|| some(self.near_middle(host)))
            .unwrap_or_else(|| self.far_out(host))
    }

    /// `get_place`
    fn anywhere(&self, host: &Host) -> u32 {
        if let Some(Point { node, .. }) = self.some_point(host) {
            return host.node_around(node, self.inner_ring(), 5).unwrap_or_else(|| host.itself_or_own(node));
        }
        let home = self.node.get();
        let near_home = if home.is_valid != 0 { host.node_around(home.node, self.inner_ring(), 5) } else { None };
        near_home
            .or_else(|| host.node_around(host.node, (5.0, 15.0), 5))
            .or_else(|| host.node_around(host.node, (2.0, 3.0), 10))
            .unwrap_or(host.node)
    }

    /// `get_place_in_cover`
    fn cover(&self, host: &Host) -> u32 {
        let home = self.node.get();
        let around = match self.some_point(host) {
            Some(point) => point.place,
            None if home.is_valid != 0 => home.node_place,
            None => return NOTHING,
        };
        host.cover_around(around, self.inner_ring())
    }

    /// `at_home`: without a home it is at home everywhere.
    pub(super) fn is_home(&self, place: Vec3, radius: f32) -> bool {
        let is_near = |point: &Point| place.distance_to(point.node_place) < radius;
        match &*self.path.borrow() {
            Some(path) => path.iter().any(|point| point.is_valid != 0 && is_near(point)),
            None => {
                let home = self.node.get();
                home.is_valid == 0 || is_near(&home)
            }
        }
    }

    /// `get_home_point`: the middle, or where the mutant is
    pub(super) fn place(&self, own: Vec3) -> Vec3 {
        let middle = match &*self.path.borrow() {
            Some(path) => path.first().copied().unwrap_or(NO_POINT),
            None => self.node.get(),
        };
        if middle.is_valid != 0 {
            middle.node_place
        } else {
            own
        }
    }
}

// ---- C interface: src/xrGame/ai/monsters/monster_home.cpp --------------------------------

/// `EHomePlace`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Where {
    Min,
    Mid,
    Max,
    /// In a direction
    Towards,
    Any,
    Cover,
}

impl Home {
    pub(super) fn choose(&self, to: Where, dir: Vec3, host: &Host) -> u32 {
        match to {
            Where::Min => self.near_middle(host),
            Where::Mid => self.about(host),
            Where::Max => self.far_out(host),
            Where::Towards => self.towards(dir, host),
            Where::Any => self.anywhere(host),
            Where::Cover => self.cover(host),
        }
    }

    pub(super) fn load(&self, settings: &Settings, path: Option<Vec<Point>>) {
        self.set_place(path, NO_POINT);
        self.set_radii(settings);
        self.set_moves(7, 10);
        self.set_moves(settings.least_move, settings.most_move);
    }

    /// A home from a script: a path or a node. With a path, the node from before stays.
    pub(super) fn settle(&self, settings: &Settings, path: Option<Vec<Point>>, node: Option<Point>) {
        self.set_place(path, node.unwrap_or(self.node.get()));
        self.set_radii(settings);
    }

    pub(super) fn remove(&self) {
        self.set_place(None, NO_POINT);
        self.shown.is_aggressive.set(0);
    }
}
