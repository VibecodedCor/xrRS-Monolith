//! `CPatrolPathManager`: at which point of a patrol path an NPC starts, and where it goes from the
//! point it has reached. Ported from `src/xrGame/patrol_path_manager.cpp` and `patrol_path_inline.h`.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::math::Vec3;
use core::cell::Cell;

const NOWHERE: u32 = u32::MAX;

/// A point of the path (`CPatrolPath::CVertex`) with its links, which follow each other in one list
/// for the whole path.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub position: Vec3,
    pub id: u32,
    pub first_link: u32,
    pub link_count: u32,
    /// The cell of the level where it lies
    pub cell: u32,
}

/// `CPatrolPath::CEdge`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub weight: f32,
    pub to: u32,
}

/// A patrol path with its points in the order of their ids.
#[derive(Clone, Copy)]
pub struct Path<'a> {
    pub points: &'a [Point],
    pub links: &'a [Link],
}

/// `EPatrolStartType`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    First,
    Last,
    Nearest,
    /// The one set with `set_start_point`.
    Point(u32),
    /// The one after the last that the NPC was at.
    Next,
}

/// What only the game knows.
pub trait Npc {
    /// May the NPC go there?
    fn may_enter(&mut self, position: &Vec3) -> bool;
    /// `Random.randF(max)`. Only asked if there is a choice.
    fn draw(&mut self, max: f32) -> f32;
}

impl<'a> Path<'a> {
    fn point(&self, id: u32) -> Option<&'a Point> {
        self.points.binary_search_by_key(&id, |p| p.id).ok().map(|i| &self.points[i])
    }
    fn links(&self, point: &Point) -> &'a [Link] {
        let first = point.first_link as usize;
        self.links.get(first..first + point.link_count as usize).unwrap_or(&[])
    }
    /// The cell of a point of this number
    pub(super) fn cell_of(&self, id: u32) -> Option<u32> {
        self.point(id).map(|point| point.cell)
    }
    /// May the NPC follow a link?
    fn is_open(&self, link: &Link, npc: &mut impl Npc) -> bool {
        self.point(link.to).is_none_or(|p| npc.may_enter(&p.position))
    }

    /// `CPatrolPath::point`: the nearest that the NPC may enter.
    pub fn nearest(&self, position: Vec3, npc: &mut impl Npc) -> Option<u32> {
        let mut nearest = None;
        let mut best = f32::MAX;
        for p in self.points {
            if !npc.may_enter(&p.position) {
                continue;
            }
            let distance = p.position.distance_to_sqr(position);
            if distance < best {
                best = distance;
                nearest = Some(p.id);
            }
        }
        nearest
    }

    /// The first half of `select_point`: where an NPC at `position` starts. `None` if there is no
    /// such point or, for `Nearest` and `Next`, it may enter none.
    pub fn start(&self, start: Start, position: Vec3, previous: u32, npc: &mut impl Npc) -> Option<u32> {
        let known = |id: u32| self.point(id).map(|p| p.id);
        match start {
            Start::First => known(0),
            Start::Last => known((self.points.len() as u32).wrapping_sub(1)),
            Start::Nearest => self.nearest(position, npc),
            Start::Point(id) => known(id),
            Start::Next => {
                let next = if previous == u32::MAX {
                    None
                } else if previous + 1 < self.points.len() as u32 {
                    self.point(previous + 1)
                } else {
                    self.after_last(previous, npc).and_then(|id| self.point(id))
                };
                match next {
                    Some(p) if npc.may_enter(&p.position) => Some(p.id),
                    _ => self.nearest(position, npc),
                }
            }
        }
    }

    /// `get_next_point`: any open link from the last point.
    fn after_last(&self, from: u32, npc: &mut impl Npc) -> Option<u32> {
        let links = self.links(self.point(from)?);
        let (_, count, sum) = self.choices(links, None, npc);
        if count == 0 {
            return None;
        }
        self.draw(links, None, count, sum, npc)
    }

    /// The second half of `select_point`: where to go from point `at`. It only goes back to where it
    /// came from if there is nothing else and `go_back` is set. `None`: the path ends here.
    pub fn next(&self, at: u32, previous: u32, go_back: bool, npc: &mut impl Npc) -> Option<u32> {
        let links = self.links(self.point(at)?);
        let (first, count, sum) = self.choices(links, Some(previous), npc);
        if count != 0 {
            return self.draw(links, Some(previous), count, sum, npc).or(first);
        }
        if !go_back {
            return None;
        }
        links.iter().find(|l| self.is_open(l, npc)).map(|l| l.to)
    }

    /// The first open link, their number and the sum of their weights.
    fn choices(&self, links: &[Link], except: Option<u32>, npc: &mut impl Npc) -> (Option<u32>, u32, f32) {
        let (mut first, mut count, mut sum) = (None, 0, 0.0);
        for link in links {
            if except != Some(link.to) && self.is_open(link, npc) {
                first = first.or(Some(link.to));
                sum += link.weight;
                count += 1;
            }
        }
        (first, count, sum)
    }

    /// The link at which the weights reach the number drawn.
    fn draw(&self, links: &[Link], except: Option<u32>, count: u32, sum: f32, npc: &mut impl Npc) -> Option<u32> {
        let chosen = if count > 1 { npc.draw(sum) } else { 0.0 };
        let mut reached = 0.0;
        for link in links {
            if except != Some(link.to) && self.is_open(link, npc) {
                reached += link.weight;
                if reached >= chosen {
                    return Some(link.to);
                }
            }
        }
        None
    }
}

/// `SPatrol`: how far somebody is on a patrol path. C++ reads it, has the path itself and sets the two points that scripts give.
#[repr(C)]
pub struct Patrol {
    /// `EPatrolStartType`
    start: Cell<u32>,
    /// `EPatrolRouteType`
    route: Cell<u32>,
    at: Cell<u32>,
    previous: Cell<u32>,
    /// For [`Start::Point`]
    start_point: Cell<u32>,
    /// Where it goes
    pub place: Cell<Vec3>,
    pub is_actual: Cell<bool>,
    pub is_completed: Cell<bool>,
    is_random: Cell<bool>,
}

impl Default for Patrol {
    fn default() -> Patrol {
        Patrol {
            start: NOWHERE.into(),
            route: NOWHERE.into(),
            at: NOWHERE.into(),
            previous: NOWHERE.into(),
            start_point: NOWHERE.into(),
            place: Vec3::new(f32::MAX, f32::MAX, f32::MAX).into(),
            is_actual: true.into(),
            is_completed: true.into(),
            is_random: false.into(),
        }
    }
}

/// What [`Patrol::choose`] found. `EPatrolChoice`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// It may enter no point of the path.
    Nowhere,
    /// To the point where it starts
    Goes,
    /// It stands where it starts.
    IsAtStart,
    /// It has reached the point that it went to.
    Arrived,
}

/// Only goes at random if it is to.
struct Chooser<'a, N> {
    npc: &'a mut N,
    is_random: bool,
}

impl<N: Npc> Npc for Chooser<'_, N> {
    fn may_enter(&mut self, position: &Vec3) -> bool {
        self.npc.may_enter(position)
    }
    fn draw(&mut self, max: f32) -> f32 {
        if self.is_random { self.npc.draw(max) } else { 0.0 }
    }
}

impl Patrol {
    /// `reinit`: without any path
    pub fn begin_again(&self) {
        self.is_actual.set(true);
        self.is_completed.set(true);
        self.reset();
    }

    /// Where it starts, or where it was before
    pub(super) fn set_point(&self, point: u32, is_start: bool) {
        if is_start { &self.start_point } else { &self.previous }.set(point);
    }

    /// `set_path`
    pub fn take_other_path(&self) {
        self.outdate();
        self.reset();
    }

    fn reset(&self) {
        for x in [&self.start, &self.route, &self.at, &self.previous, &self.start_point] {
            x.set(NOWHERE);
        }
    }

    /// `make_inactual`
    pub fn outdate(&self) {
        self.is_actual.set(false);
        self.is_completed.set(false);
    }

    pub fn set_start(&self, start: u32) {
        self.want(&self.start, start);
    }
    pub fn set_route(&self, route: u32) {
        self.want(&self.route, route);
    }
    /// Does it choose among several links?
    pub fn set_random(&self, is_random: bool) {
        self.is_random.set(is_random);
    }
    /// The number of the point to which it goes
    pub fn at(&self) -> u32 {
        self.at.get()
    }
    fn want(&self, what: &Cell<u32>, value: u32) {
        if what.replace(value) != value {
            self.outdate();
        } else {
            self.is_completed.set(self.is_completed.get() && self.is_actual.get());
        }
    }

    /// The first half of `select_point`: the point where it starts, or that it is at one.
    pub fn choose(&self, path: &Path, stands: Vec3, npc: &mut impl Npc, cell: &mut u32) -> Choice {
        if self.is_actual.get() && path.point(self.at.get()).is_some() {
            return Choice::Arrived;
        }
        let start = match self.start.get() {
            0 => Start::First,
            1 => Start::Last,
            2 => Start::Nearest,
            3 => Start::Point(self.start_point.get()),
            4 => Start::Next,
            _ => return Choice::Nowhere,
        };
        let mut npc = Chooser { npc, is_random: self.is_random.get() };
        let start = path.start(start, stands, self.previous.get(), &mut npc);
        let Some(point) = start.and_then(|id| path.point(id)) else {
            return Choice::Nowhere;
        };
        if path.point(self.previous.get()).is_none() {
            self.previous.set(point.id);
        }
        self.at.set(point.id);
        if stands.similar(point.position, 0.1) {
            return Choice::IsAtStart;
        }
        self.go_to(point, cell);
        Choice::Goes
    }

    /// The second half: from the point where it is to the next one. `false`: the path ends here.
    pub fn go_on(&self, path: &Path, npc: &mut impl Npc, cell: &mut u32) -> bool {
        const CONTINUE: u32 = 1;
        let mut npc = Chooser { npc, is_random: self.is_random.get() };
        let next = path.next(self.at.get(), self.previous.get(), self.route.get() == CONTINUE, &mut npc);
        let Some(point) = next.and_then(|id| path.point(id)) else {
            self.is_completed.set(true);
            return false;
        };
        self.previous.set(self.at.replace(point.id));
        self.go_to(point, cell);
        true
    }

    fn go_to(&self, point: &Point, cell: &mut u32) {
        *cell = point.cell;
        self.place.set(point.position);
        self.is_actual.set(true);
        self.is_completed.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Test {
        closed: Vec<f32>,
        drawn: f32,
        most: f32,
    }
    impl Npc for Test {
        fn may_enter(&mut self, position: &Vec3) -> bool {
            !self.closed.contains(&position.x)
        }
        fn draw(&mut self, max: f32) -> f32 {
            self.most = max;
            self.drawn
        }
    }

    /// Four points in a row, 0 - 1 - 2 - 3, with a link from 1 to 3 as well.
    fn path() -> (Vec<Point>, Vec<Link>) {
        let point = |id: u32, first_link, link_count| Point {
            position: Vec3::new(id as f32, 0.0, 0.0),
            id,
            first_link,
            link_count,
            cell: id * 10,
        };
        let link = |to, weight| Link { weight, to };
        (
            vec![point(0, 0, 1), point(1, 1, 3), point(2, 4, 2), point(3, 6, 1)],
            vec![link(1, 1.0), link(0, 1.0), link(2, 1.0), link(3, 3.0), link(1, 1.0), link(3, 1.0), link(2, 1.0)],
        )
    }

    #[test]
    fn goes_on_and_only_turns_round_at_the_end() {
        let (points, links) = path();
        let path = Path { points: &points, links: &links };
        let mut npc = Test { closed: vec![], drawn: 1.5, most: 0.0 };
        assert_eq!(path.next(1, 0, false, &mut npc), Some(3));
        assert_eq!(npc.most, 4.0);
        npc.drawn = 0.0;
        assert_eq!(path.next(1, 0, false, &mut npc), Some(2));
        assert_eq!(path.next(3, 2, false, &mut npc), None);
        assert_eq!(path.next(3, 2, true, &mut npc), Some(2));
        npc.closed = vec![2.0];
        assert_eq!(path.next(3, 2, true, &mut npc), None);
        assert_eq!(path.next(1, 0, true, &mut npc), Some(3));
    }

    #[test]
    fn starts() {
        let (points, links) = path();
        let path = Path { points: &points, links: &links };
        let mut npc = Test { closed: vec![2.0], drawn: 0.0, most: 0.0 };
        let near2 = Vec3::new(1.9, 5.0, 0.0);
        assert_eq!(path.start(Start::Last, near2, 0, &mut npc), Some(3));
        assert_eq!(path.start(Start::Nearest, near2, 0, &mut npc), Some(1));
        assert_eq!(path.start(Start::Point(2), near2, 0, &mut npc), Some(2));
        assert_eq!(path.start(Start::Next, near2, u32::MAX, &mut npc), Some(1));
        assert_eq!(path.start(Start::Next, near2, 2, &mut npc), Some(3));
        // After the last one a link is taken; here it is closed
        assert_eq!(path.start(Start::Next, near2, 3, &mut npc), Some(1));
        npc.closed.clear();
        assert_eq!(path.start(Start::Next, near2, 3, &mut npc), Some(2));
    }

    #[test]
    fn walks_the_path_to_its_end() {
        let (points, links) = path();
        let path = Path { points: &points, links: &links };
        let mut npc = Test { closed: vec![], drawn: 5.0, most: 0.0 };
        let patrol = Patrol::default();
        patrol.take_other_path();
        patrol.set_start(0);
        patrol.set_route(0);
        let mut cell = 7;
        assert_eq!(patrol.choose(&path, Vec3::new(9.0, 0.0, 0.0), &mut npc, &mut cell), Choice::Goes);
        assert_eq!((cell, patrol.is_actual.get(), patrol.is_completed.get()), (0, true, false));
        assert_eq!(patrol.choose(&path, points[0].position, &mut npc, &mut cell), Choice::Arrived);
        // It does not go at random, so nothing is drawn
        for id in 1..4 {
            assert!(patrol.go_on(&path, &mut npc, &mut cell));
            assert_eq!((cell, patrol.at.get(), patrol.previous.get()), (id * 10, id, id - 1));
        }
        assert_eq!(npc.most, 0.0);
        assert!(!patrol.go_on(&path, &mut npc, &mut cell) && patrol.is_completed.get());
        assert_eq!(cell, 30);
        patrol.set_route(0);
        assert!(patrol.is_completed.get());
        patrol.set_route(1);
        assert!(!patrol.is_completed.get() && !patrol.is_actual.get());
        assert_eq!(patrol.choose(&path, points[0].position, &mut npc, &mut cell), Choice::IsAtStart);
    }
}
