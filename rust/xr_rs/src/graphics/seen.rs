//! What can be seen from a place: which rooms through which openings, whether something in them shows, whether it is too far
//! away, and the dark portals of far rooms. What `CSector::traverse` and `CDSGraphManager` in `src/Layers/xrRender`
//! had for it.

use super::hom::Hom;
use super::sector::{Portal, Rooms, NONE};
use crate::frustum::{Frustum, Poly};
use crate::math::scalar::i_floor;
use crate::math::{Matrix, Sphere, Vec3};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// `CDSGraphManager::VQ_*`
const USE_OCCLUSION: u32 = 1 << 0;
const USE_SIZE: u32 = 1 << 1;
const USE_FADE: u32 = 1 << 2;

/// `R4FullDetailRejectSpatial`: with this option things beyond a part of the view are not drawn.
pub(super) fn is_far_away(camera: Vec3, s: &Sphere, far_plane: f32, scale: f32) -> bool {
    let full_detail = far_plane * scale;
    // `std::max(100.f, x)`
    let full_detail = if 100.0 < full_detail { full_detail } else { 100.0 };
    let reach = full_detail + s.r;
    // The other way round for what is not a number
    !matches!(camera.distance_to_sqr(s.p).partial_cmp(&(reach * reach)), Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal))
}

/// `FVF::L`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Corner {
    p: Vec3,
    color: u32,
}

/// The darker the smaller: `ambient` in all but the alpha.
fn fade_color(ssa: f32, lod_a: f32, lod_b: f32, ambient: u32) -> u32 {
    let left = (ssa - lod_b) / (lod_a - lod_b);
    let alpha = i_floor((1.0 - left) * 255.5).clamp(0, 255) as u32;
    ambient & 0x00FF_FFFF | alpha << 24
}

/// `XrRsWalk`: where from and how.
#[repr(C)]
pub struct Walk {
    pub(super) hom: *const Hom<'static>,
    /// The sector it starts in.
    pub(super) start: u32,
    pub(super) options: u32,
    /// The point looked from. For shadow maps not the camera.
    pub(super) eye: Vec3,
    /// `Device.vCameraPosition_saved` and `Device.vCameraPosition`
    pub(super) camera: Vec3,
    pub(super) camera_now: Vec3,
    pub(super) xform: Matrix,
    /// Portals this close to the camera lead to both of their sides.
    pub(super) touching: f32,
    /// `r_ssaDISCARD`, `r_ssaLOD_A`, `r_ssaLOD_B`: sizes on screen.
    pub(super) size_discard: f32,
    pub(super) size_fade: f32,
    pub(super) size_closed: f32,
    /// `rsDrawPortals`: draw every portal, whatever its size.
    pub(super) draw_all: i32,
}

/// `XrRsWalkStats`: what `r__portal_traverse_stats` shows.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WalkStats {
    pub(super) sectors: u32,
    pub(super) checked: u32,
    pub(super) visited: u32,
    pub(super) outside: u32,
    pub(super) no_sector: u32,
    pub(super) small: u32,
    pub(super) clipped: u32,
    pub(super) hidden: u32,
    pub(super) passed: u32,
    /// The most views into one sector.
    pub(super) most: u32,
}

/// A sector that can be seen.
#[derive(Default)]
pub(super) struct Room {
    pub(super) sector: u32,
    /// Through these, and which planes each of them has.
    pub(super) views: Vec<Frustum>,
    pub(super) masks: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Seen {
    start: Option<u32>,
    /// In the order they were found. Those from `count` on are kept for their memory.
    rooms: Vec<Room>,
    count: usize,
    /// For each sector its place in `rooms`, plus one.
    places: Vec<u32>,
    /// The doors gone through on this walk, and `walk` for all of them.
    passed: Vec<u32>,
    walk: u32,
    /// `f_portals`: portals too small to look through, and their size on the screen.
    faded: Vec<(u32, f32)>,
}

/// What one `CDSGraphManager` sees. Other threads ask while a picture is made.
#[derive(Default)]
pub struct Views(RwLock<Seen>);

impl Views {
    /// Through which view into the sector the sphere shows: the first of them, or an error with how many there are. None: the sector is not
    /// seen.
    #[inline]
    pub(super) fn first(&self, sector: u32, s: &Sphere) -> Option<Result<u32, u32>> {
        let seen = self.read();
        let room = seen.room(sector)?;
        Some(room.views.iter().position(|v| v.test_sphere_dirty(s.p, s.r)).map(|i| i as u32).ok_or(room.views.len() as u32))
    }
    /// The one it starts in always is.
    pub(super) fn sees(&self, sector: u32) -> bool {
        let seen = self.read();
        seen.start == Some(sector) || seen.room(sector).is_some()
    }
    /// Forgets everything, also the level.
    pub(super) fn clear(&self) {
        let mut seen = self.write();
        seen.clear();
        seen.faded.clear();
    }
    /// How many corners the dark portals have.
    pub(super) fn fade_corners(&self, rooms: &Rooms) -> u32 {
        self.read().faded.iter().map(|&(n, _)| 3 * (rooms.portals[n as usize].corners().len() as u32 - 2)).sum()
    }
    /// Triangles that cover the dark portals, from near to far. Forgets them.
    ///
    /// # Safety
    /// `out` has room for the corners.
    pub(super) unsafe fn fade(&self, rooms: &Rooms, how: &Fade, out: *mut Corner) {
        let mut seen = self.write();
        if how.all == 0 {
            let away = |n: u32| how.eye.distance_to_sqr(rooms.portals[n as usize].center);
            seen.faded.sort_by(|a, b| away(a.0).total_cmp(&away(b.0)));
        }
        let mut written = 0;
        for (number, size) in seen.faded.drain(..) {
            let color = if how.all != 0 { 0xFF00_FF64 } else { fade_color(size, how.lod_a, how.lod_b, how.ambient) };
            let points = rooms.portals[number as usize].corners();
            for next in points.windows(2).skip(1) {
                // Memory of the graphics card: written once, in order, never read.
                out.add(written).cast::<[Corner; 3]>().write([points[0], next[0], next[1]].map(|p| Corner { p, color }));
                written += 3;
            }
        }
    }
    pub(super) fn read(&self) -> RwLockReadGuard<'_, Seen> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }
    pub(super) fn write(&self) -> RwLockWriteGuard<'_, Seen> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Seen {
    /// The sectors that can be seen
    pub(super) fn rooms(&self) -> impl Iterator<Item = &Room> {
        self.rooms[..self.count].iter()
    }
    fn clear(&mut self) {
        for room in &mut self.rooms[..self.count] {
            self.places[room.sector as usize] = 0;
            room.views.clear();
            room.masks.clear();
        }
        self.count = 0;
    }

    fn room(&self, sector: u32) -> Option<&Room> {
        match self.places.get(sector as usize) {
            None | Some(0) => None,
            Some(&place) => Some(&self.rooms[place as usize - 1]),
        }
    }

    fn enter(&mut self, sector: u32, view: &Frustum) -> u32 {
        let place = &mut self.places[sector as usize];
        if *place == 0 {
            if self.count == self.rooms.len() {
                self.rooms.push(Room::default());
            }
            self.rooms[self.count].sector = sector;
            self.count += 1;
            *place = self.count as u32;
        }
        let room = &mut self.rooms[*place as usize - 1];
        room.views.push(*view);
        room.masks.push(view.mask());
        room.views.len() as u32
    }

    /// `CDSGraphManager::fade_portal`
    fn fade(&mut self, number: u32, portal: &Portal, size: f32, w: &Walk) {
        // SAFETY: whoever made the `Walk` promised that it is there.
        if !unsafe { &*w.hom }.sphere_visible(&Sphere { p: portal.center, r: portal.radius }, w.camera_now) {
            return;
        }
        match self.faded.iter_mut().find(|(n, _)| *n == number) {
            Some((_, known)) => *known = size,
            None => self.faded.push((number, size)),
        }
    }

    /// `CDSGraphManager::traverse`
    pub(super) fn look(&mut self, rooms: &Rooms, w: &Walk, view: &Frustum) -> WalkStats {
        if w.options & USE_FADE != 0 {
            self.faded.clear();
        }
        self.clear();
        self.start = Some(w.start);
        self.places.resize(rooms.sector_count(), 0);
        self.passed.resize(rooms.doors.len(), 0);
        self.walk = self.walk.wrapping_add(1);
        if self.walk == 0 {
            self.passed.fill(0);
            self.walk = 1;
        }
        let mut walker = Walker { rooms, w, seen: self, stats: WalkStats::default(), polys: Default::default() };
        walker.sector(w.start, view);
        walker.stats
    }
}

struct Walker<'a> {
    rooms: &'a Rooms,
    w: &'a Walk,
    seen: &'a mut Seen,
    stats: WalkStats,
    /// Two buffers for cutting polygons.
    polys: (Poly, Poly),
}

impl Walker<'_> {
    /// `CSector::traverse`
    fn sector(&mut self, sector: u32, view: &Frustum) {
        let (rooms, w) = (self.rooms, self.w);
        self.stats.sectors += 1;
        self.stats.most = self.stats.most.max(self.seen.enter(sector, view));
        for door in rooms.doors(sector) {
            let door = rooms.doors[door];
            self.stats.checked += 1;
            // Looked up again each time: the sectors behind the last portal may lead back here.
            if self.seen.passed[door.first as usize] == self.seen.walk {
                self.stats.visited += 1;
                continue;
            }
            let portal = &rooms.portals[door.portal as usize];
            if !view.test_sphere_dirty(portal.center, portal.radius) {
                self.stats.outside += 1;
                continue;
            }

            let inside = portal.center.distance_to(w.camera) < portal.radius && portal.plane.distance(w.camera) <= w.touching;
            let next = if inside { portal.other(sector) } else { portal.behind(w.eye) };
            if next == NONE || next == sector || next == w.start {
                self.stats.no_sector += 1;
                continue;
            }
            if !self.big_enough(door.portal, portal) {
                continue;
            }

            let (s, d) = &mut self.polys;
            s.set(portal.corners());
            let Some(seen) = view.clip_poly(s, d) else {
                self.stats.clipped += 1;
                continue;
            };
            // SAFETY: whoever made the `Walk` promised that it is there.
            if w.options & USE_OCCLUSION != 0 && !unsafe { &*w.hom }.points_visible(seen.points()) {
                self.stats.hidden += 1;
                continue;
            }

            self.seen.passed[door.first as usize] = self.seen.walk;
            self.stats.passed += 1;
            let mut through = Frustum::default();
            through.create_from_portal(seen, w.eye, &w.xform);
            self.sector(next, &through);
        }
    }

    /// Whether the portal is big enough on screen to look through. Has it drawn if it is small.
    fn big_enough(&mut self, number: u32, portal: &Portal) -> bool {
        let w = self.w;
        if w.draw_all != 0 {
            self.seen.fade(number, portal, 1.0, w);
            return true;
        }
        if w.options & USE_SIZE == 0 {
            return true;
        }
        let dir = portal.center.sub(w.eye);
        let dist_sqr = dir.square_magnitude();
        let mut size = portal.radius * portal.radius / dist_sqr;
        size *= portal.plane.n.dot(dir.div(dist_sqr.sqrt())).abs();
        if size < w.size_discard {
            self.stats.small += 1;
            return false;
        }
        if w.options & USE_FADE != 0 {
            if size < w.size_fade {
                self.seen.fade(number, portal, size, w);
            }
            if size < w.size_closed {
                return false;
            }
        }
        true
    }
}

/// `XrRsFade`: how the dark portals are drawn.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fade {
    pub(super) eye: Vec3,
    /// `r_ssaLOD_A`, `r_ssaLOD_B`
    pub(super) lod_a: f32,
    pub(super) lod_b: f32,
    pub(super) ambient: u32,
    /// Every portal, in one color.
    pub(super) all: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_ones_are_dark() {
        assert_eq!(fade_color(2.0, 2.0, 1.0, 0x0012_3456), 0x0012_3456);
        assert_eq!(fade_color(1.0, 2.0, 1.0, 0x0012_3456), 0xFF12_3456);
        assert_eq!(fade_color(0.0, 2.0, 1.0, 0xAA12_3456), 0xFF12_3456);
    }
    #[test]
    fn never_nearer_than_100() {
        let s = Sphere { p: Vec3::new(105.0, 0.0, 0.0), r: 4.0 };
        assert!(is_far_away(Vec3::ZERO, &s, 200.0, 0.1) && !is_far_away(Vec3::ZERO, &s, 1010.0, 0.1));
    }

    #[test]
    fn through_a_door() {
        let rooms = super::super::sector::tests::two_rooms();
        let random = crate::math::random::Shared::new(1);
        let hom = Hom::new(&random);
        let walk = |z: f32| Walk {
            hom: (&raw const hom).cast(),
            start: 0,
            options: USE_OCCLUSION,
            eye: Vec3::new(-3.0, 0.0, z),
            camera: Vec3::new(-3.0, 0.0, z),
            camera_now: Vec3::ZERO,
            xform: Matrix::IDENTITY,
            touching: 0.2,
            size_discard: 0.0,
            size_fade: 0.0,
            size_closed: 0.0,
            draw_all: 0,
        };
        let views = Views(RwLock::default());
        let stats = views.write().look(&rooms, &walk(0.0), &Frustum::default());
        assert_eq!((stats.sectors, stats.passed, stats.most), (2, 1, 1));
        let ball = |z: f32| Sphere { p: Vec3::new(3.0, 0.0, z), r: 0.1 };
        assert_eq!((views.first(1, &ball(0.0)), views.first(1, &ball(5.0))), (Some(Ok(0)), Some(Err(1))));
        views.clear();
        assert!(views.sees(0) && !views.sees(1));
        assert_eq!(views.first(1, &ball(0.0)), None);
    }
}
