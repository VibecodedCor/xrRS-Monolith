//! Sectors and portals: the rooms of a level with the openings between them, and which room a point is in.
//! Also which one the camera is in and which one is outdoors. Looking through the openings is in [`super::seen`].
//!
//! The rooms of the game are [`game`]. C++ holds pointers to its sectors (`IRender_Sector`), of which it only sees the number.
//! [`super::level_load`] hands over the level.

use crate::cdb::{self, Hit, LevelModel, OPT_FULL_TEST, OPT_ONLYNEAREST};
use crate::collector::Collector;
use crate::core_code::stream::Reader;
use crate::frustum::Frustum;
use crate::math::{Box3, Plane, Vec3, EPS, EPS_S};
use core::ffi::{c_char, c_void, CStr};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;

/// `fsP_Portals` and `fsP_Root`: the chunks of a sector in the level file.
const CHUNK_PORTALS: u32 = 1;
const CHUNK_ROOT: u32 = 2;
/// `b_portal`: two sectors, room for six corners, and how many there are.
const PORTAL_BYTES: usize = 80;
const MAX_CORNERS: usize = 6;

/// No sector, as a number.
pub const NONE: u32 = u32::MAX;

/// `CPortal`: an opening.
pub(super) struct Portal {
    corners: [Vec3; MAX_CORNERS],
    count: usize,
    /// The sectors on both sides, or [`NONE`].
    front: u32,
    back: u32,
    pub plane: Plane,
    /// A ball around it.
    pub center: Vec3,
    pub radius: f32,
}

impl Portal {
    pub fn corners(&self) -> &[Vec3] {
        &self.corners[..self.count]
    }
    /// `getSector`: the one on the other side of `from`.
    pub fn other(&self, from: u32) -> u32 {
        if from == self.front {
            self.back
        } else {
            self.front
        }
    }
    /// `getSectorFacing`: the one that `v` is in, as far as the portal can tell.
    fn facing(&self, v: Vec3) -> u32 {
        if self.plane.classify(v) > 0.0 {
            self.front
        } else {
            self.back
        }
    }
    /// `getSectorBack`: the one that `v` looks into.
    pub fn behind(&self, v: Vec3) -> u32 {
        if self.plane.classify(v) > 0.0 {
            self.back
        } else {
            self.front
        }
    }
}

/// One entry in a sector's list of portals.
#[derive(Clone, Copy)]
pub(super) struct Door {
    pub portal: u32,
    /// The first entry of this sector for the same portal: a level can have one twice.
    pub first: u32,
}

/// `CSector`. Things in the level point to the one they are in.
#[repr(C)]
pub struct Sector {
    /// `IRender_Sector::number`, all that C++ sees
    number: u32,
    /// Its part of [`Rooms::doors`].
    doors: core::ops::Range<usize>,
    root: Root,
}

impl Sector {
    pub(super) fn number(&self) -> u32 {
        self.number
    }
}

/// The geometry of a sector
#[derive(Clone, Copy)]
pub(super) struct Root {
    /// `dxRender_Visual*`
    pub visual: *const c_void,
    bounds: Box3,
}

/// `XrRsRoomsHost`: what the game lends
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    /// The geometry with this number in the level, and its bounds. Null if there is none.
    pub(crate) geometry: unsafe extern "C-unwind" fn(number: u32, bounds: &mut Box3) -> *const c_void,
    /// The level for rays, with its tree, or null
    pub(crate) level: unsafe extern "C-unwind" fn() -> *const LevelModel,
    /// `Device.vCameraPosition`
    pub(crate) camera: *const Vec3,
    /// The camera has come into this sector.
    pub(crate) entered: unsafe extern "C-unwind" fn(sector: u32),
}

/// Where the camera is
struct Camera {
    /// `pLastSector`, or [`NONE`]
    sector: AtomicU32,
    /// `vLastCameraPos`: where it was when that was looked up
    at: Mutex<Option<Vec3>>,
}

/// The rooms of a level. Nothing but the camera changes once it is loaded.
pub struct Rooms {
    pub(super) portals: Vec<Portal>,
    pub(super) doors: Vec<Door>,
    sectors: Vec<Sector>,
    /// `rmPortals`: every portal as triangles, for rays. `dummy` is the number of the portal.
    model: Option<LevelModel>,
    /// `pOutdoorSector`: the largest, or [`NONE`].
    outdoor: u32,
    camera: Camera,
}

/// What `CPortal::Setup` works out from the corners.
#[derive(Clone, Copy)]
struct Shape {
    plane: Plane,
    center: Vec3,
    radius: f32,
}

/// `None` if all corners are on one line.
fn shape_of(v: &[Vec3]) -> Option<Shape> {
    let nothing = Box3::new(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let bounds = v.iter().fold(nothing, |b, &p| b.modify(p));
    let (center, radius) = bounds.sphere();

    let (mut normal, mut count) = (Vec3::default(), 0u32);
    let first = *v.first()?;
    for pair in v[1..].windows(2) {
        let t = Vec3::normal_non_normalized(first, pair[0], pair[1]);
        let m = t.magnitude();
        if m > EPS_S {
            normal = normal.add(t.div(m));
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    // `build(p, n)`: the normal is made a unit vector once more.
    let n = normal.div(count as f32).normalize();
    Some(Shape { plane: Plane::new(n, -n.dot(first)), center, radius })
}

/// The numbers of the portals of a sector and of its geometry. `None` if there is something wrong with its chunks.
fn read_sector(mut fs: Reader, mut portal: impl FnMut(u16)) -> Option<u32> {
    let size = fs.find_chunk(CHUNK_PORTALS).map_or(0, |c| c.size);
    if size & 1 != 0 {
        return None;
    }
    let ids = fs.r(i32::try_from(size).ok()?).ok()?;
    if fs.find_chunk(CHUNK_ROOT)?.size != 4 {
        return None;
    }
    let root = fs.r_u32().ok()?;
    ids.chunks_exact(2).for_each(|id| portal(u16::from_le_bytes([id[0], id[1]])));
    Some(root)
}

/// The nearest triangle in the way. Nothing for a start that is not a place.
fn nearest(model: Option<&LevelModel>, p: Vec3, dir: Vec3, range: f32) -> Option<Hit> {
    let mut found = None;
    if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
        cdb::ray_query(model?.view()?, p, dir, range, OPT_ONLYNEAREST, &mut |hit| found = Some(*hit));
    }
    found
}

/// `TRI::sector`
fn sector_of(dummy: u32) -> u32 {
    dummy >> 16
}

const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);
const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

impl Rooms {
    /// `CRender::LoadSectors`, from the chunks `fsL_PORTALS` and `fsL_SECTORS`. The largest sector is taken to be the one outdoors.
    fn load(portals: &[u8], sectors: &[u8], mut geometry: impl FnMut(u32) -> Option<Root>) -> Result<Rooms, &'static CStr> {
        if portals.len() % PORTAL_BYTES != 0 {
            return Err(c"Invalid size of the portals of the level");
        }
        const BAD_SECTOR: &CStr = c"Invalid sector detected";
        let portal_count = portals.len() / PORTAL_BYTES;
        let camera = Camera { sector: AtomicU32::new(NONE), at: Mutex::new(None) };
        let mut rooms = Rooms { portals: Vec::with_capacity(portal_count), doors: Vec::new(), sectors: Vec::new(), model: None, outdoor: NONE, camera };
        let mut largest = 0.0;
        let mut fs = Reader::new(sectors).map_err(|_| BAD_SECTOR)?;
        while let Some(chunk) = fs.open_chunk(rooms.sectors.len() as u32).map_err(|_| BAD_SECTOR)? {
            let start = rooms.doors.len();
            let doors = &mut rooms.doors;
            let geometry_number = read_sector(chunk.reader(), |portal| {
                let portal = portal as u32;
                let first = doors[start..].iter().position(|d| d.portal == portal).map_or(doors.len(), |i| start + i);
                doors.push(Door { portal, first: first as u32 });
            })
            .ok_or(BAD_SECTOR)?;
            if doors[start..].iter().any(|d| d.portal as usize >= portal_count) {
                return Err(c"A sector has a portal that is not there");
            }
            let root = geometry(geometry_number).ok_or(c"A sector has geometry that is not there")?;
            let number = rooms.sectors.len() as u32;
            let size = root.bounds.max.sub(root.bounds.min);
            let volume = size.x * size.y * size.z;
            if volume > largest {
                (largest, rooms.outdoor) = (volume, number);
            }
            rooms.sectors.push(Sector { number, doors: start..doors.len(), root });
        }

        let mut triangles = Collector::default();
        for (number, data) in portals.chunks_exact(PORTAL_BYTES).enumerate() {
            let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            let count = word(PORTAL_BYTES - 4) as usize;
            let corners = core::array::from_fn(|i| Vec3::from([0, 4, 8].map(|k| f32::from_bits(word(4 + i * 12 + k)))));
            const BAD_PORTAL: &CStr = c"Invalid portal detected";
            let v = corners.get(..count).ok_or(BAD_PORTAL)?;
            let Shape { plane, center, radius } = shape_of(v).ok_or(BAD_PORTAL)?;
            let [front, back] = [word(0) & 0xFFFF, word(0) >> 16].map(|n| if (n as usize) < rooms.sectors.len() { n } else { NONE });
            for next in v[1..].windows(2) {
                triangles.add_face_packed([v[0], next[0], next[1]], number as u32, EPS);
            }
            rooms.portals.push(Portal { corners, count, front, back, plane, center, radius });
        }
        if portal_count != 0 {
            if triangles.faces.len() < 2 {
                // Far away: the tree wants two.
                triangles.add_face_packed([-20000.0, -20001.0, -20002.0].map(Vec3::splat), 0, EPS);
            }
            let model = LevelModel::new(&triangles.verts, &triangles.faces);
            model.build_tree();
            rooms.model = Some(model);
        }
        Ok(rooms)
    }

    pub(super) fn sector_count(&self) -> usize {
        self.sectors.len()
    }
    pub(super) fn doors(&self, sector: u32) -> core::ops::Range<usize> {
        self.sectors[sector as usize].doors.clone()
    }
    pub(super) fn root(&self, sector: u32) -> &Root {
        &self.sectors[sector as usize].root
    }

    /// `CRender::getSector`
    fn sector(&self, number: u32) -> u32 {
        if (number as usize) < self.sectors.len() {
            number
        } else {
            NONE
        }
    }
    /// The portal of a triangle of `model`.
    fn portal_of(&self, hit: &Hit) -> &Portal {
        &self.portals[hit.dummy as usize]
    }

    /// `CRender::detectSector(P, dir)`: the sector of the nearest thing in a direction. If that is a portal, the one
    /// on this side of it.
    fn detect(&self, level: Option<&LevelModel>, p: Vec3, dir: Vec3) -> u32 {
        if self.sectors.len() == 1 {
            return self.outdoor;
        }
        const FAR: f32 = 500.0;
        let door = nearest(self.model.as_ref(), p, dir, FAR);
        let wall = nearest(level, p, dir, door.map_or(FAR, |h| h.range));
        match (door, wall) {
            // It was always like this: a triangle of the level that happens to have the number of the
            // portal's triangle counts as the portal.
            (Some(door), Some(wall)) if door.range <= wall.range + EPS || door.id == wall.id => self.portal_of(&door).facing(p),
            (_, Some(wall)) => self.sector(sector_of(wall.dummy)),
            (Some(door), None) => self.portal_of(&door).facing(p),
            (None, None) => NONE,
        }
    }

    /// `CRender::detectSector`: looks down, then up.
    fn detect_around(&self, level: Option<&LevelModel>, p: Vec3) -> u32 {
        match self.detect(level, p, DOWN) {
            NONE => self.detect(level, p, UP),
            sector => sector,
        }
    }

    /// The same for the camera: believes a portal only if the point is within the sector it leads to.
    fn detect_strictly(&self, level: Option<&LevelModel>, p: Vec3, dir: Vec3) -> u32 {
        const FAR: f32 = 1000.0;
        if let Some(door) = nearest(self.model.as_ref(), p, dir, FAR) {
            let sector = self.portal_of(&door).facing(p);
            if sector != NONE {
                if self.root(sector).bounds.contains(p) {
                    return sector;
                }
            }
        }
        nearest(level, p, dir, FAR).map_or(NONE, |wall| self.sector(sector_of(wall.dummy)))
    }

    /// `CRender::detectLastSector`
    fn detect_camera(&self, level: Option<&LevelModel>, p: Vec3) -> u32 {
        if self.sectors.len() == 1 {
            return self.outdoor;
        }
        match self.detect_strictly(level, p, DOWN) {
            NONE => self.detect_strictly(level, p, UP),
            sector => sector,
        }
    }

    /// Looks up the sector of the camera if it has moved, and gives it if it is another one. Where there is none, the last one counts.
    fn follow_camera(&self, level: impl FnOnce() -> Option<&'static LevelModel>, eye: Vec3) -> Option<u32> {
        let mut at = self.camera.at.lock().unwrap_or_else(|e| e.into_inner());
        if at.is_some_and(|at| at.similar(eye, EPS_S)) {
            return None;
        }
        let sector = self.detect_camera(level(), eye);
        *at = Some(eye);
        let is_new = sector != NONE && sector != self.camera.sector.load(Ordering::Relaxed);
        is_new.then(|| {
            self.camera.sector.store(sector, Ordering::Relaxed);
            sector
        })
    }

    /// What C++ gets of a sector: null for [`NONE`]
    fn pointer(&self, sector: u32) -> *const Sector {
        self.sectors.get(sector as usize).map_or(core::ptr::null(), |s| s)
    }

    /// The sectors at portals that touch a box. One can come more than once.
    pub(super) fn around(&self, center: Vec3, half: Vec3, add: &mut dyn FnMut(u32)) {
        self.beside(|model, emit| cdb::box_query(model, center, half, OPT_FULL_TEST, emit), add);
    }
    /// The same for a frustum
    pub(super) fn within(&self, frustum: &Frustum, add: &mut dyn FnMut(u32)) {
        self.beside(|model, emit| cdb::frustum_query(model, frustum, OPT_FULL_TEST, emit), add);
    }
    /// The sectors on both sides of the portals that `query` finds. One can come more than once.
    fn beside(&self, query: impl FnOnce(cdb::Model, &mut dyn FnMut(&Hit)), add: &mut dyn FnMut(u32)) {
        let Some(model) = self.model.as_ref().and_then(LevelModel::view) else { return };
        query(model, &mut |hit| {
            let portal = self.portal_of(hit);
            [portal.front, portal.back].into_iter().filter(|&s| s != NONE).for_each(&mut *add);
        });
    }
}

/// The rooms of the level that is loaded
struct Game {
    rooms: Rooms,
    host: Host,
}
impl Game {
    fn level(&self) -> Option<&'static LevelModel> {
        // SAFETY: the level stays as long as its rooms.
        unsafe { (self.host.level)().as_ref() }
    }
}
static GAME: AtomicPtr<Game> = AtomicPtr::new(core::ptr::null_mut());
fn loaded() -> Option<&'static Game> {
    // SAFETY: they stay until C++ unloads them, which it does when nobody asks for anything of the level any more.
    unsafe { GAME.load(Ordering::Acquire).as_ref() }
}

/// The rooms of the level that is loaded
pub fn game() -> Option<&'static Rooms> {
    loaded().map(|game| &game.rooms)
}
/// `CRender::detectSector`: the sector of a place, or [`NONE`]
pub fn at(p: Vec3) -> u32 {
    loaded().map_or(NONE, |game| game.rooms.detect_around(game.level(), p))
}
/// `pLastSector`: the sector that the camera is in, or was in last. [`NONE`] before it was in one.
pub fn of_camera() -> u32 {
    game().map_or(NONE, |rooms| rooms.camera.sector.load(Ordering::Relaxed))
}
/// `pOutdoorSector`, or [`NONE`]
pub fn outdoors() -> u32 {
    game().map_or(NONE, |rooms| rooms.outdoor)
}

// ---- C interface, only for rigs: xr_rs_sector.h of oracle/common/last_layers.sh ----
//
// Safety, for all of these: pointers are to live objects of the C++ type named in the header. Sectors are of the level that is loaded.

unsafe fn slice<'a, T>(p: *const T, count: u32) -> &'a [T] {
    if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(p, count as usize)
    }
}

/// Null, or why the level cannot be used.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rooms_load(host: &Host, portals: *const u8, portals_size: u32, sectors: *const u8, sectors_size: u32) -> *const c_char {
    xr_rs_rooms_unload();
    let geometry = |number| {
        let mut bounds = Box3::new(Vec3::ZERO, Vec3::ZERO);
        let visual = (host.geometry)(number, &mut bounds);
        (!visual.is_null()).then_some(Root { visual, bounds })
    };
    match Rooms::load(slice(portals, portals_size), slice(sectors, sectors_size), geometry) {
        Ok(rooms) => {
            GAME.store(Box::into_raw(Box::new(Game { rooms, host: *host })), Ordering::Release);
            core::ptr::null()
        }
        Err(why) => why.as_ptr(),
    }
}

/// # Safety
/// Nobody uses the rooms or a sector during or after this.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_rooms_unload() {
    let old = GAME.swap(core::ptr::null_mut(), Ordering::AcqRel);
    if !old.is_null() {
        drop(Box::from_raw(old));
    }
}

/// The start of `CRender::Calculate`: which sector the camera is in now. The game hears of it if it is another one.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_rooms_follow_camera() {
    let Some(game) = loaded() else { return };
    if let Some(sector) = game.rooms.follow_camera(|| game.level(), *game.host.camera) {
        (game.host.entered)(sector);
    }
}

/// [`at`], or null
#[no_mangle]
pub extern "C-unwind" fn xr_rs_sector_at(p: &Vec3) -> *const Sector {
    game().map_or(core::ptr::null(), |rooms| rooms.pointer(at(*p)))
}
/// `CRender::detectLastSector`: the same with the care that is taken for the camera
#[no_mangle]
pub extern "C-unwind" fn xr_rs_sector_at_camera(p: &Vec3) -> *const Sector {
    loaded().map_or(core::ptr::null(), |game| game.rooms.pointer(game.rooms.detect_camera(game.level(), *p)))
}

// For the rigs in `oracle`

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn shape_of_a_door() {
        let v = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)].map(|(x, y)| Vec3::new(x, y, 5.0));
        let s = shape_of(&v).expect("a square");
        assert_eq!((s.plane.n, s.plane.d), (Vec3::new(0.0, 0.0, 1.0), -5.0));
        assert_eq!(s.center, Vec3::new(1.0, 1.0, 5.0));
        assert!(shape_of(&[v[0]; 5]).is_none());
        assert!(shape_of(&v[..2]).is_none());
    }

    fn chunk(id: u32, data: &[u8]) -> Vec<u8> {
        [&id.to_le_bytes(), &(data.len() as u32).to_le_bytes(), data].concat()
    }

    #[test]
    fn sector_file() {
        let data = [chunk(CHUNK_PORTALS, &[7, 0, 9, 0]), chunk(CHUNK_ROOT, &33u32.to_le_bytes())].concat();
        let mut ids = vec![];
        assert_eq!(read_sector(Reader::new(&data).unwrap(), |id| ids.push(id)), Some(33));
        assert_eq!(ids, [7, 9]);
        assert_eq!(read_sector(Reader::new(&data[..data.len() - 1]).unwrap(), |_| panic!()), None);
        assert_eq!(read_sector(Reader::new(&data[12..]).unwrap(), |_| panic!("no portals")), Some(33));
    }

    /// Two rooms, left and right of a door at x = 0 that is 2 wide and high.
    pub fn two_rooms() -> Rooms {
        let corners = [[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0; 3], [0.0; 3]];
        let mut portal: Vec<u8> = [1u16, 0].iter().flat_map(|n| n.to_le_bytes()).collect();
        portal.extend(corners.as_flattened().iter().flat_map(|x: &f32| x.to_le_bytes()));
        portal.extend(4u32.to_le_bytes());
        let sector = |root: u32| [chunk(CHUNK_PORTALS, &[0, 0]), chunk(CHUNK_ROOT, &root.to_le_bytes())].concat();
        let root = |x: f32, size: f32| Some(Root { visual: 8 as *const c_void, bounds: Box3::new(Vec3::new(x, -1.0, -1.0), Vec3::new(x + size, 1.0, 1.0)) });
        let geometry = |number| match number {
            5 => root(-4.0, 4.0),
            6 => root(0.0, 5.0),
            _ => None,
        };
        let sectors = [chunk(0, &sector(5)), chunk(1, &sector(6))].concat();
        assert!(Rooms::load(&portal, &[&sectors[..], &chunk(2, &sector(7))].concat(), geometry).is_err(), "there is no geometry 7");
        Rooms::load(&portal, &sectors, geometry).expect("a good level")
    }

    #[test]
    fn rooms_and_their_sides() {
        let rooms = two_rooms();
        assert_eq!((rooms.outdoor, rooms.sectors[1].number, rooms.doors.len()), (1, 1, 2));
        let to = |x: f32, dir: f32| rooms.detect(None, Vec3::new(x, 0.1, 0.0), Vec3::new(dir, 0.0, 0.0));
        assert_eq!((to(-2.0, 1.0), to(2.0, -1.0), to(2.0, 1.0)), (0, 1, NONE));
        let mut all = vec![];
        rooms.beside(|m, emit| cdb::box_query(m, Vec3::ZERO, Vec3::splat(0.5), OPT_FULL_TEST, emit), &mut |s| all.push(s));
        assert!(all.contains(&0) && all.contains(&1));
        assert!(Rooms::load(&[0; 79], &[], |_| None).is_err() && Rooms::load(&[0; 80], &[], |_| None).is_err());
    }

    #[test]
    fn camera_goes_through_the_door() {
        let rooms = two_rooms();
        let looked = core::cell::Cell::new(0);
        let level = || {
            looked.set(looked.get() + 1);
            None
        };
        let go = |x: f32, y: f32| rooms.follow_camera(level, Vec3::new(x, y, 0.0));
        let last = || rooms.camera.sector.load(Ordering::Relaxed);
        // The portal stands upright: looking down and up finds nothing, so nothing is known yet.
        assert_eq!((go(-2.0, 0.0), last()), (None, NONE));
        // What it was in stays if there is nothing where it is now, and it is told once.
        rooms.camera.sector.store(1, Ordering::Relaxed);
        assert_eq!((go(-3.0, 0.0), go(-3.0, 0.0), last()), (None, None, 1));
        assert_eq!(looked.get(), 2, "it is not looked up again while the camera stands still");
        assert_eq!((rooms.pointer(NONE).is_null(), rooms.pointer(2).is_null()), (true, true));
        // SAFETY: there is a sector 1.
        assert_eq!(unsafe { *rooms.pointer(1).cast::<u32>() }, 1);
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// The sectors at portals that touch a box. One can come more than once.
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_rooms_around(rooms: &Rooms, center: &Vec3, half: &Vec3, add: unsafe extern "C" fn(*mut c_void, u32), ctx: *mut c_void) {
    rooms.around(*center, *half, &mut |s| add(ctx, s));
}

#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_rooms_count(rooms: &Rooms) -> u32 {
    rooms.sectors.len() as u32
}

/// `CRender::detectSector` with a direction
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_rooms_detect_dir(rooms: &Rooms, level: Option<&LevelModel>, p: &Vec3, dir: &Vec3) -> u32 {
    rooms.detect(level, *p, *dir)
}

/// Null without a level
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_rooms_game() -> *const Rooms {
    game().map_or(core::ptr::null(), |rooms| rooms)
}

/// Null if there is none with this number
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_rooms_sector(rooms: &Rooms, number: u32) -> *const Sector {
    rooms.pointer(number)
}

/// The same for a frustum
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_rooms_within(rooms: &Rooms, frustum: *const Frustum, add: unsafe extern "C" fn(*mut c_void, u32), ctx: *mut c_void) {
    rooms.within(&frustum.read_unaligned(), &mut |s| add(ctx, s));
}

/// [`of_camera`]
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_sector_of_camera() -> *const Sector {
    game().map_or(core::ptr::null(), |rooms| rooms.pointer(of_camera()))
}

/// [`outdoors`]
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_sector_outdoors() -> *const Sector {
    game().map_or(core::ptr::null(), |rooms| rooms.pointer(rooms.outdoor))
}

/// `CSector::root`: its geometry, for the rigs
#[cfg(not(windows))]
#[no_mangle]
pub extern "C" fn xr_rs_sector_root(sector: &Sector) -> *const c_void {
    sector.root.visual
}
