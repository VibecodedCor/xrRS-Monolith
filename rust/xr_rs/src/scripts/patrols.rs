//! Ways that scripts know by their names (`patrol`): a character is sent along one (`move`), and scripts ask for its points. Before:
//! `patrol_path_params.cpp`.

use super::bind::offer::{known, overload, Choice, New, Text};
use super::bind::whole::Whole;
use super::engine::engine;
use super::errors::Kind;
use super::flags::Flags;
use super::lua::State;
use super::names::Name;
use crate::configs::log;
use crate::math::Vec3;
use crate::navigation::patrol::Npc;
use crate::navigation::{paths, paths_ffi};
use core::ffi::CStr;

/// Null if there is no such way
pub(super) type Way = *const paths::Way;

/// `CPatrolPathParams`
#[repr(C)]
pub struct Patrol {
    pub(super) path: Way,
    pub(super) name: Name,
    /// `EPatrolStartType`
    pub(super) start: i32,
    /// `EPatrolRouteType`
    pub(super) end: i32,
    pub(super) is_random: bool,
    pub(super) previous_point: u32,
}
known!(Patrol = "CPatrolPathParams@");

/// A point of a way
#[derive(Clone, Copy)]
pub(super) struct Point {
    pub(super) place: Vec3,
    flags: u32,
    pub(super) cell: u32,
    pub(super) crossing: u16,
    /// Nothing leads on from here.
    is_last: bool,
    name: Text,
}

/// The way of that name, its points where characters can walk. Null is in the log.
pub(super) unsafe fn find(name: Text) -> Way {
    let name = name.bytes();
    let way = paths_ffi::find_mended(name, false);
    if way.is_null() {
        log(&[b"! m_path is nullptr: [", name, b"]"].concat());
    }
    way
}

/// Without an `index` the first one
pub(super) unsafe fn point_of(way: Way, index: Option<&u32>) -> Option<Point> {
    let way = way.as_ref()?;
    let at = index.map_or(Some(0), |i| way.index(*i))?;
    let (point, more) = (way.points().get(at)?, way.more()[at]);
    Some(Point {
        place: point.position,
        flags: more.flags,
        cell: point.cell,
        crossing: more.crossing,
        is_last: point.link_count == 0,
        name: Text(more.name),
    })
}

unsafe fn named(way: Way, name: Text) -> Option<u32> {
    let way = way.as_ref()?;
    way.points().iter().zip(way.more()).find(|(_, more)| CStr::from_ptr(more.name).to_bytes() == name.bytes()).map(|(point, _)| point.id)
}

/// Goes anywhere
struct Anyone;
impl Npc for Anyone {
    fn may_enter(&mut self, _: &Vec3) -> bool {
        true
    }
    fn draw(&mut self, _: f32) -> f32 {
        0.0
    }
}

impl Patrol {
    unsafe fn new(name: Text, start: Choice, end: Choice, is_random: bool, previous_point: u32) -> Self {
        let path = find(name);
        Self { path, name: Name::of(name), start: start.0, end: end.0, is_random, previous_point }
    }

    unsafe fn point(&self, index: Option<&u32>) -> Option<Point> {
        point_of(self.path, index)
    }

    /// If there is no such point, the first one
    unsafe fn place(&self, index: u32) -> Vec3 {
        let point = self.point(Some(&index)).or_else(|| {
            if self.path.is_null() {
                return None;
            }
            let what = format!("Can't get information about patrol point number {index} in the patrol way ");
            engine().script_log(Kind::Error, &[what.as_bytes(), self.name.text().bytes()].concat());
            self.point(None)
        });
        point.map_or(Vec3::ZERO, |point| point.place)
    }
}

const NEAREST: Choice = Choice(2);
const CONTINUE: Choice = Choice(1);
const NO_POINT: u32 = u32::MAX;

/// # Safety
/// `patrol` is what C++ calls the type.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_patrols(l: *mut State) {
    type P = *const Patrol;
    Whole::<Patrol>::new(c"patrol")
        // `stop` was there twice, and the later one, for the end of the way, is the one that scripts got.
        .constants(&[
            (c"start", 0),
            (c"stop", 1),
            (c"nearest", NEAREST.0),
            (c"custom", 3),
            (c"next", 4),
            (c"dummy", -1),
            (c"stop", 0),
            (c"continue", CONTINUE.0),
        ])
        .made_by(|name: Text| Patrol::new(name, NEAREST, CONTINUE, true, NO_POINT))
        .made_by(|name: Text, start: Choice| Patrol::new(name, start, CONTINUE, true, NO_POINT))
        .made_by(|name: Text, start: Choice, end: Choice| Patrol::new(name, start, end, true, NO_POINT))
        .made_by(|name: Text, start: Choice, end: Choice, is_random: bool| Patrol::new(name, start, end, is_random, NO_POINT))
        .made_by(|name: Text, start: Choice, end: Choice, is_random: bool, previous: u32| Patrol::new(name, start, end, is_random, previous))
        .functions(vec![
            (c"count", vec![overload(|p: P| (*p).path.as_ref().map_or(0.0, |way| way.points().len() as f64))]),
            (c"level_vertex_id", vec![overload(|p: P, i: u32| f64::from((*p).point(Some(&i)).map_or(u32::MAX, |point| point.cell)))]),
            (c"game_vertex_id", vec![overload(|p: P, i: u32| f64::from((*p).point(Some(&i)).map_or(u16::MAX, |point| point.crossing)))]),
            (c"point", vec![overload(|p: P, i: u32| New((*p).place(i)))]),
            (c"name", vec![overload(|p: P, i: u32| (*p).point(Some(&i)).map_or(Text(c"".as_ptr()), |point| point.name))]),
            (
                c"index",
                vec![overload(|p: P, name: Text| f64::from(named((*p).path, name).unwrap_or(NO_POINT)))],
            ),
            (
                c"get_nearest",
                vec![overload(|p: P, to: Vec3| {
                    f64::from((*p).path.as_ref().and_then(|way| way.path().nearest(to, &mut Anyone)).unwrap_or(NO_POINT))
                })],
            ),
            (
                c"flag",
                vec![overload(|p: P, i: u32, flag: u8| (*p).point(Some(&i)).is_some_and(|point| point.flags & 1u32.wrapping_shl(flag.into()) != 0))],
            ),
            (c"flags", vec![overload(|p: P, i: u32| New(Flags::<u32>((*p).point(Some(&i)).map_or(0, |point| point.flags))))]),
            (c"terminal", vec![overload(|p: P, i: u32| (*p).point(Some(&i)).is_some_and(|point| point.is_last))]),
        ])
        .register(l, None);
}
