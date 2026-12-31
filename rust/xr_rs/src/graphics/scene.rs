//! What one picture shows, or the map of one light: which parts of the level and which things can be seen, and the lists
//! they are drawn from. Was the class `CDSGraphManager` in `r__dsgraph_build.cpp`, `r__dsgraph_manager.cpp` and
//! `r__dsgraph_render.cpp`; C++ only sees the first members of [`Scene`]. How the lists are drawn is in [`draw`].
//!
//! The level can be looked through by another thread while this one collects the things: [`LevelPart`] and [`ThingPart`] are
//! apart for that. The game is called for each thing and adds what it shows with [`Scene::add`], so nothing here holds
//! a reference to a part of the scene while the game runs.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub mod draw;
pub(in crate::graphics) mod for_lamps;
pub(in crate::graphics) mod shares;
pub mod stats;

use self::stats::{count, count_most, Count};
use super::bus_mask::{area, Target};
use super::engine::engine;
use super::renderer;
use super::skeleton::body::xr_rs_bones_calculate;
use super::choice::{List, Wanted};
use super::draw_list::{looks_smaller, sort_items, walk, View, VisualPtr};
use super::drawing::Item;
use super::hom::Hom;
use super::level_lists::{Level, LevelLists, QUEUES};
use super::model::{kind, Visual, NO_SHADOW};
use super::moving_lists::{parts, From, MovingLists, MovingView, To};
use super::lamp::{self, Lamp};
use super::sector::{Rooms, NONE};
use super::seen::{is_far_away, Views, Walk};
use super::settings::*;
use super::thing_lists::{LevelFrame, Thing, ThingFrame};
use crate::engine_settings::psDeviceFlags;
use crate::frame_numbers::FrameNumbers;
use crate::frustum::Frustum;
use crate::math::{Matrix, Sphere, Vec3, Vec4, EPS_L};
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use draw::Drawer;

/// `rsDrawStatic`, `rsDrawDynamic`, `rsDrawPortals`
const DRAW_LEVEL: u32 = 1 << 9;
const DRAW_THINGS: u32 = 1 << 10;
const DRAW_PORTALS: u32 = 1 << 22;
/// `RFLAG_HOM_DYNAMIC`
const HIDE_THINGS: u32 = 1 << 1;
/// `STYPE_*`
const RENDERABLE: u32 = 1 << 0;
const RENDERABLE_SHADOW: u32 = 1 << 9;
const PARTICLE: u32 = 1 << 10;
/// `ShaderBus::hud_mask_bits`
const HUD_BITS: u32 = 0x3FF;
/// Where the level is
static WORLD: Matrix = Matrix::IDENTITY;
/// So many hidden things get into the mask of mods, the nearest.
const HIDDEN_MOST: usize = 16;

/// Whether it is an effect or many of them
unsafe fn is_particle(visual: VisualPtr) -> bool {
    matches!((*visual).kind, kind::EFFECT | kind::EFFECTS)
}

/// `ISpatial::SpatialData`: something that is somewhere in the level
#[repr(C)]
struct Spatial {
    kind: u32,
    sphere: Sphere,
    _node: [f32; 7],
    _place: *const c_void,
    sector: *const u8,
    _space: *const c_void,
}
/// `ISpatial` itself
type SpatialPtr = *mut u8;

/// What the renderer has set
#[derive(Clone, Copy)]
pub(super) struct Now {
    /// `PHASE_NORMAL`, not the map of a light
    pub(super) normal: bool,
    /// `ssfx_water` or `ssfx_ice`, and `ssfx_core`
    pub(super) water_list: bool,
    pub(super) sss_24: bool,
    /// `far_plane` of the weather, below 0 without one
    pub(super) far_plane: f32,
}
/// `XrRsHolder`: something with a tag that is seen through walls
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Holder {
    pub(crate) object: *mut c_void,
    pub(crate) spatial: SpatialPtr,
    pub(crate) visual: VisualPtr,
    pub(crate) place: *const Matrix,
    pub(crate) tag: u32,
}
/// `XrRsSceneFinder`: what C++ does while things are looked for
#[repr(C)]
pub struct Finder {
    /// Where `ISpatial::spatial` and `CSector::number` are, in bytes
    pub(crate) spatial_at: u32,
    pub(crate) sector_number_at: u32,
    /// `Device`, from `vCameraPosition` on, and `Device.dwFrame`, `dwWidth` and `dwHeight`
    pub(crate) numbers: *const FrameNumbers,
    pub(crate) frame: *const u32,
    pub(crate) width: *const u32,
    pub(crate) height: *const u32,
    /// `ShaderBus::layer_root`
    pub(crate) layer_root: unsafe extern "C-unwind" fn(object: *mut c_void) -> bool,
    /// Things in view. They stay until the scene asks again.
    pub(crate) spatials: unsafe extern "C-unwind" fn(*mut Scene, kinds: u32, view: &Frustum, count: &mut u32) -> *const SpatialPtr,
    pub(crate) update_sector: unsafe extern "C-unwind" fn(SpatialPtr),
    /// Whether it, or something it holds, has a tag on the layer
    pub(crate) on_layer: unsafe extern "C-unwind" fn(SpatialPtr, layer: u32) -> bool,
    /// It is drawn however far away it is.
    pub(crate) always: unsafe extern "C-unwind" fn(SpatialPtr) -> bool,
    /// Brings the light on two of the things up to date.
    pub(crate) track: unsafe extern "C-unwind" fn(*const SpatialPtr, count: u32),
    /// Has a thing add what it shows. False: there is nothing to show.
    pub(crate) show: unsafe extern "C-unwind" fn(*mut Scene, SpatialPtr, ignore: *mut c_void, live: u32) -> bool,
    pub(crate) holders: unsafe extern "C-unwind" fn(bits: u32, count: &mut u32) -> *const Holder,
    /// `CObject::MakeMeCrow`
    pub(crate) crow: unsafe extern "C-unwind" fn(object: *mut c_void),
}
const _: () = assert!(size_of::<Spatial>() == 72 && size_of::<Holder>() == 40 && size_of::<Finder>() == 112);

/// `CDSGraphManager`. The game sets the first members with the functions of `IDSGraphManager`.
#[repr(C)]
pub struct Scene {
    /// Whose parts are added now, or null
    pub(crate) object: *mut c_void,
    pub(crate) is_icon: bool,
    /// Its place is only there while it is added.
    pub(crate) keep_place: bool,
    /// Its own field of view, or 0
    pub(crate) fov: f32,
    /// By `fl_*`
    pub(crate) mask: [bool; 8],
    pub(crate) tag: u32,
    /// Which openings are looked through, `VQ_*`
    pub(crate) options: u32,
    /// `STYPE_*` of the things
    pub(crate) kinds: u32,
    /// The things with tags are drawn into a mask after the scene.
    pub(crate) mask_on: bool,
    /// What is added goes into the mask alone.
    pub(crate) mask_only: bool,
    /// The level was looked through by another thread.
    pub(crate) found_beside: bool,
    /// Whatever the phase of the renderer is now
    pub(crate) for_shadow_map: bool,
    pub(crate) own: *mut Own,
}
const _: () = assert!(size_of::<Scene>() == 48);
impl Scene {
    pub(crate) fn add_for_nobody(&mut self) {
        (self.object, self.tag, self.keep_place) = (null_mut(), 0, false);
    }
    /// `set_HUD`, `set_CamAttached`: what is added from now on hangs on the camera of the player, who is `whom`, or no longer.
    pub(crate) unsafe fn hang_on_camera(s: *mut Scene, whom: Option<*mut c_void>) {
        ((*s).mask[HANDS], (*s).mask[CAMERA], (*s).tag) = (whom.is_some(), whom.is_some(), 0);
        if let Some(whom) = whom {
            xr_rs_scene_object(s, whom, 0, false);
            (*s).tag = OF_CAMERA;
        }
    }
    /// `set_HUD`
    pub(crate) fn set_of_hands(&mut self, on: bool) {
        (self.mask[HANDS], self.tag) = (on, 0);
    }
    /// `set_CamAttached`
    pub(crate) fn set_on_camera(&mut self, on: bool) {
        self.mask[ON_CAMERA] = on;
    }
    /// `get_HUD`
    pub(crate) fn is_of_hands(&self) -> bool {
        self.mask[HANDS]
    }
}
/// `ShaderBus::hud_cam`
const OF_CAMERA: u32 = 0x100;
const HANDS: usize = 6;
const ON_CAMERA: usize = 7;

/// `renderable_Render`: what this is made of goes into the graph.
///
/// # Safety
/// Both are there.
pub(crate) unsafe fn draws_object(thing: crate::object::Object, scene: *mut Scene) {
    thing.is_told(crate::whole::Deed::of(crate::whole::What::Drawn, 0, scene));
}
/// `set_Object`: whatever goes into the graph from now on belongs to this one.
///
/// # Safety
/// Both are there.
pub(crate) unsafe fn draws_as(scene: *mut Scene, who: crate::object::Object) {
    let mask = (&raw const (*who.form()).bus_mask).read_unaligned();
    xr_rs_scene_object(scene, crate::attached::host::drawn_object(who).cast(), mask, false);
}
const NORMAL: usize = 3;
const SHADOW_MAP: usize = 4;
const INVISIBLE: usize = 5;
const CAMERA: usize = 7;

/// The level
#[derive(Default)]
struct LevelPart {
    lists: LevelLists,
    frame: LevelFrame,
    /// Whether a queue is, so far as it is not empty
    sorted: [bool; QUEUES],
    /// What other threads have drawn of the first two queues, for the next time that these are drawn
    drawn: Option<shares::Drawn>,
}
/// Everything else
#[derive(Default)]
struct ThingPart {
    frame: ThingFrame,
    /// What goes into the queues waits there from the first thing to the last, and is sorted then.
    waiting: MovingLists,
    /// While they wait
    view: Option<MovingView>,
    /// A queue with this many packets is sorted.
    sorted: [usize; QUEUES],
    places: Places,
    /// Those of the picture before: what is found after the solid things are drawn, but is one, is drawn with the next picture.
    places_before: Places,
}
/// What the masks of mods keep
#[derive(Default)]
struct MaskPart {
    /// The places of solid things, since the game may move them before the mask is drawn
    solid: Vec<Matrix>,
    /// Things that are not solid, kept until after the picture that they are in, with their places
    forward: Vec<Item>,
    places: Vec<Matrix>,
    /// The places of hidden things, and which parts of the picture they cover
    hidden: Vec<Matrix>,
    areas: Vec<Vec4>,
    told: bool,
}
impl MaskPart {
    /// After it is drawn
    fn clear(&mut self) {
        self.forward.clear();
        self.places.clear();
        self.hidden.clear();
        self.areas.clear();
    }
}
/// Matrices that stay where they are until the next picture
#[derive(Default)]
struct Places {
    blocks: Vec<Vec<Matrix>>,
    used: usize,
}
impl Places {
    const EACH: usize = 64;
    fn add(&mut self, m: Matrix) -> *const Matrix {
        let block = self.used / Self::EACH;
        if block == self.blocks.len() {
            self.blocks.push(Vec::with_capacity(Self::EACH));
        }
        self.used += 1;
        let block = &mut self.blocks[block];
        block.push(m);
        &raw const block[block.len() - 1]
    }
    fn clear(&mut self) {
        self.blocks.iter_mut().for_each(Vec::clear);
        self.used = 0;
    }
}

/// What C++ does not see of a scene
pub struct Own {
    finder: *const Finder,
    drawer: *const Drawer,
    /// Set by [`Scene::look`]
    start: Option<u32>,
    eye: Vec3,
    view: Frustum,
    hom: *const Hom<'static>,
    rooms: *const Rooms,
    views: Views,
    level: LevelPart,
    things: ThingPart,
    mask: MaskPart,
    /// `renderable_ui`
    screens: Vec<*mut c_void>,
    /// What the camera of it sees, for [`Finder::spatials`]
    found: Vec<crate::spatial::Shared>,
    /// Places of what is drawn twice
    twice: Vec<Matrix>,
}

/// The bits of tags that mean something in this picture
struct Bits {
    live: AtomicU32,
    layer: AtomicU32,
    hidden: AtomicU32,
    not_solid: AtomicU32,
}
static BITS: Bits = Bits { live: AtomicU32::new(0), layer: AtomicU32::new(0), hidden: AtomicU32::new(0), not_solid: AtomicU32::new(0) };

/// All of these need a scene of C++ with everything it names. `s` is never a reference, because the game comes back.
impl Scene {
    unsafe fn is(s: *mut Scene, bit: usize) -> bool {
        (&raw const (*s).mask).cast::<bool>().add(bit).read()
    }
    unsafe fn finder<'a>(s: *mut Scene) -> &'a Finder {
        &*(*(*s).own).finder
    }
    unsafe fn camera(s: *mut Scene) -> Vec3 {
        (*Self::finder(s).numbers).position
    }
    /// Without the numbers of the thing. `first`: so many of the bits of the mask are asked.
    unsafe fn wanted(s: *mut Scene, now: &Now, first: usize) -> Wanted {
        let mut options = (0..first).fold(0, |all, i| all | (Self::is(s, i) as u32) << i);
        if now.normal && !(*s).for_shadow_map {
            options |= Wanted::NORMAL_PHASE;
        }
        Wanted { near: r_dtex_range.get(), near_ground: ps_ssfx_terrain_quality.get()[0] * 10.0, options, ..Default::default() }
    }

    /// `traverse`: which sectors are seen from `eye`, through which openings
    pub(super) unsafe fn look(s: *mut Scene, start: u32, hom: *const Hom<'static>, rooms: &Rooms, view: &Frustum, eye: Vec3, xform: &Matrix) {
        let own = (*s).own;
        ((*own).start, (*own).eye, (*own).view, (*own).hom, (*own).rooms) = (Some(start), eye, *view, hom, rooms);
        (*own).level.frame.trees.clear();
        (*own).level.lists.clear();
        stats::frame(*Self::finder(s).frame);
        let numbers = &*Self::finder(s).numbers;
        let walk = Walk {
            hom,
            start,
            options: (*s).options,
            eye,
            camera: numbers.position_saved,
            camera_now: numbers.position,
            xform: *xform,
            touching: numbers.near + EPS_L,
            size_discard: r_ssaDISCARD.get(),
            size_fade: r_ssaLOD_A.get(),
            size_closed: r_ssaLOD_B.get(),
            draw_all: (psDeviceFlags.get() & DRAW_PORTALS) as i32,
        };
        let stats = (*own).views.write().look(rooms, &walk, view);
        if stats::enabled() {
            let how = (*s).options;
            for (what, n) in [
                (Count::Walks, stats.sectors),
                (Count::Views, stats.sectors),
                (Count::Portals, stats.checked),
                (Count::Visited, stats.visited),
                (Count::Outside, stats.outside),
                (Count::NoSector, stats.no_sector),
                (Count::Small, stats.small),
                (Count::Clipped, stats.clipped),
                (Count::Hidden, stats.hidden),
                (Count::Passed, stats.passed),
            ] {
                count(how, what, n);
            }
            count_most(how, stats.most);
        }
    }

    /// `r_dsgraph_capture_static`: what shows of the level. Another thread may add things meanwhile.
    pub(super) unsafe fn find_level(s: *mut Scene) {
        let own = (*s).own;
        if (*own).start.is_none() || psDeviceFlags.get() & DRAW_LEVEL == 0 {
            return;
        }
        let f = Self::finder(s);
        let now = renderer::looks();
        // Only the first bits: the others change with each thing.
        let mut wanted = Self::wanted(s, &now, SHADOW_MAP + 1);
        if now.water_list {
            wanted.options |= Wanted::WATER_LIST;
        }
        let view = View::new(Self::camera(s), *f.frame, Self::is(s, NORMAL), Self::is(s, SHADOW_MAP), now.far_plane);
        let level = &mut (*own).level;
        let seen = (*own).views.read();
        let (rooms, how) = (&*(*own).rooms, (*s).options);
        for room in seen.rooms() {
            let n = room.views.len() as u32;
            for (what, n) in [(Count::Sectors, 1), (Count::Frustums, n), (Count::Roots, 1)] {
                count(how, what, n);
            }
            let sink = Level { hom: &*(*own).hom, frame: *f.frame, wanted, lists: &mut level.lists };
            walk(&view, rooms.root(room.sector).visual.cast(), &room.views, &room.masks, sink);
        }
        let found = level.lists.finish(&mut level.frame, &raw const WORLD, &mut level.sorted);
        for (what, n) in [(Count::Found, found.found), (Count::Again, found.again), (Count::LevelPackets, found.packets)] {
            count(how, what, n);
        }
    }

    /// Whether something is beyond the part of the view that has full detail
    unsafe fn is_beyond(s: *mut Scene, now: &Now, sphere: &Sphere, normal: bool) -> bool {
        let scale = ps_r4_full_detail_distance_scale.get();
        scale < 1.0 && normal && now.far_plane >= 0.0 && is_far_away(Self::camera(s), sphere, now.far_plane, scale)
    }
    unsafe fn shows(s: *mut Scene, sphere: &Sphere) -> bool {
        let hom = (*(*s).own).hom;
        hom.is_null() || (*hom).sphere_visible(sphere, Self::camera(s))
    }
    unsafe fn no_object(s: *mut Scene) {
        ((*s).object, (*s).tag, (*s).keep_place) = (null_mut(), 0, false);
    }

    /// `r_dsgraph_capture_lights`: every lamp in view goes to `each`, which may ask the game.
    pub(super) unsafe fn find_lights(s: *mut Scene, mut each: impl FnMut(*mut Lamp)) {
        let own = (*s).own;
        let now = renderer::looks();
        for lamp in lamp::place::in_view(&(*own).view) {
            let bounds = (*lamp).bounds;
            if !(*lamp).hud && Self::is_beyond(s, &now, &bounds, Self::is(s, NORMAL)) {
                continue;
            }
            if Lamp::room_now(lamp) != NONE && Self::shows(s, &bounds) {
                each(lamp);
            }
        }
    }

    /// `r_dsgraph_capture_dynamic`: what shows of the things, without `ignore`
    pub(super) unsafe fn find_things(s: *mut Scene, ignore: *mut c_void) {
        let (f, own, how) = (Self::finder(s), (*s).own, (*s).options);
        let normal = Self::is(s, NORMAL);
        {
            let things = &mut (*own).things;
            core::mem::swap(&mut things.places, &mut things.places_before);
            things.places.clear();
            if !normal {
                // Not all of these are drawn into the map of a light, and what is in the others would stay forever.
                things.frame.clear();
                things.sorted = Default::default();
            }
        }
        if (*own).start.is_none() || psDeviceFlags.get() & DRAW_THINGS == 0 {
            return;
        }
        let (now, mut many) = (renderer::looks(), 0);
        let all = (f.spatials)(s, (*s).kinds, &(*own).view, &mut many);
        count(how, Count::Things, many);
        Self::no_object(s);
        if normal {
            (f.track)(all, many);
        }
        Self::begin_things(s);
        for i in 0..many as usize {
            let thing = *all.add(i);
            if thing.is_null() {
                continue;
            }
            let at = thing.add(f.spatial_at as usize).cast::<Spatial>();
            if Self::is_beyond(s, &now, &(*at).sphere, normal) && !(f.always)(thing) {
                continue;
            }
            let (kind, sector) = ((*at).kind, (*at).sector);
            if sector.is_null() {
                continue;
            }
            // What has something on the layer of the mask stays, though something hides it.
            let layer = BITS.layer.load(Relaxed);
            if normal && !Self::shows(s, &(*at).sphere) && !(layer != 0 && kind & PARTICLE == 0 && (f.on_layer)(thing, layer)) {
                continue;
            }
            if kind & (RENDERABLE | PARTICLE | RENDERABLE_SHADOW) == 0 {
                continue;
            }
            let sector = sector.add(f.sector_number_at as usize).cast::<u32>().read_unaligned();
            let Some(through) = (*own).views.first(sector, &(*at).sphere) else { continue };
            count(how, Count::Tests, through.map_or_else(|none| none, |first| first + 1));
            if through.is_err() {
                continue;
            }
            count(how, Count::Hits, 1);
            if (f.show)(s, thing, ignore, BITS.live.load(Relaxed)) {
                count(how, Count::Shown, 1);
            }
        }
        Self::end_things(s);
        if normal && BITS.hidden.load(Relaxed) != 0 {
            Self::find_hidden(s, f, &now);
        }
    }

    /// `r_dsgraph_add_bus_hidden`: things with a tag for hidden ones that the picture shows nowhere, for the mask of mods. From far to near.
    unsafe fn find_hidden(s: *mut Scene, f: &Finder, now: &Now) {
        let own = (*s).own;
        let (hidden, layer, frame) = (BITS.hidden.load(Relaxed), BITS.layer.load(Relaxed), *f.frame);
        {
            let mask = &mut (*own).mask;
            mask.areas.clear();
            mask.hidden.clear();
            // They stay where they are.
            mask.hidden.reserve(HIDDEN_MOST);
            (*own).things.frame.list(List::BusHidden).clear();
        }
        let mut count = 0;
        let all = (f.holders)(hidden, &mut count);
        let all = if count == 0 { &[] } else { core::slice::from_raw_parts(all, count as usize) };
        let camera = Self::camera(s);
        let mut found = Vec::new();
        for h in all {
            let at = h.spatial.add(f.spatial_at as usize).cast::<Spatial>();
            if (*h.visual).vis.hom_frame == frame {
                continue;
            }
            if (*at).kind & RENDERABLE == 0 {
                (f.update_sector)(h.spatial);
            }
            if Self::is_beyond(s, now, &(*at).sphere, true) && !(f.always)(h.spatial) || (*at).sector.is_null() {
                continue;
            }
            let sector = (*at).sector.add(f.sector_number_at as usize).cast::<u32>().read_unaligned();
            if !matches!((*own).views.first(sector, &(*at).sphere), Some(Ok(_))) {
                continue;
            }
            if h.tag & hidden & layer == 0 && !Self::shows(s, &(*at).sphere) {
                continue;
            }
            found.push((camera.distance_to_sqr((*at).sphere.p), *h));
        }
        if found.is_empty() {
            return;
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        if found.len() > HIDDEN_MOST {
            if !core::mem::replace(&mut (*own).mask.told, true) {
                engine().say("! [SHADER-BUS] more than 16 hidden tagged objects in view, the farthest draw no mask");
            }
            found.truncate(HIDDEN_MOST);
        }
        for (_, h) in found.iter().rev() {
            ((*s).object, (*s).tag, (*s).keep_place) = (h.object, h.tag & BITS.live.load(Relaxed) & hidden, false);
            let place = {
                let places = &mut (*own).mask.hidden;
                places.push(*h.place);
                &raw const places[places.len() - 1]
            };
            let listed = (*own).things.frame.list(List::BusHidden).len();
            (*s).mask_only = true;
            Self::add(s, h.visual, place);
            (*s).mask_only = false;
            // Where it covers the picture, unless it is made of particles alone
            let added = &(&(*own).things.frame.list(List::BusHidden))[listed..];
            if added.iter().any(|i| !is_particle(i.visual)) {
                // One with bones is as large as those that are not hidden.
                let v = &*h.visual;
                let b = v.bones.as_ref().map_or(v.vis.bounds, |body| body.box_now().unwrap_or(v.vis.bounds));
                let r = area(&b.xform(&*place), &(*f.numbers).full, *f.width as f32, *f.height as f32);
                if r.x < r.z && r.y < r.w {
                    (*own).mask.areas.push(r);
                }
            }
            // The game updates it like something that is seen, however far away it is.
            (*h.visual.cast_mut()).vis.hom_frame = frame;
            (f.crow)(h.object);
        }
        Self::no_object(s);
    }

    /// How parts of things are looked at now
    unsafe fn moving_view(s: *mut Scene) -> MovingView {
        let now = renderer::looks();
        let normal = Self::is(s, NORMAL);
        let mut wanted = Self::wanted(s, &now, (*s).mask.len());
        if !(*s).is_icon {
            if now.sss_24 {
                wanted.options |= Wanted::SSFX_24;
            }
            if (*s).mask_only {
                wanted.options |= Wanted::MASK_ONLY;
            }
        }
        MovingView {
            discard: r_ssaDISCARD.get(),
            normal,
            test_hidden: normal && !(*s).is_icon && ps_r__common_flags.get() & HIDE_THINGS != 0,
            icon: (*s).is_icon,
            wanted,
        }
    }
    unsafe fn begin_things(s: *mut Scene) {
        let view = (!(*s).is_icon).then(|| Self::moving_view(s));
        let things = &mut (*(*s).own).things;
        things.view = view;
        if things.view.is_some() {
            things.waiting.clear();
        }
    }
    unsafe fn end_things(s: *mut Scene) {
        let things = &mut (*(*s).own).things;
        if things.view.take().is_some() {
            let packets = things.waiting.finish(&mut things.frame, &mut things.sorted);
            count((*s).options, Count::ThingPackets, packets);
        }
    }

    /// `add_Dynamic`: a model with all its parts at `place`
    pub(super) unsafe fn add(s: *mut Scene, visual: VisualPtr, place: *const Matrix) {
        if visual.is_null() {
            return;
        }
        let f = Self::finder(s);
        let normal = Self::is(s, NORMAL);
        if !normal && (*visual).flags & NO_SHADOW != 0 {
            return;
        }
        let kind = (*visual).kind;
        if kind == kind::EFFECTS {
            // They stay until this lets go of the lock.
            let group = &*(*visual).particles;
            let _held = group.held();
            for &effect in group.parts() {
                Self::add(s, effect, place);
            }
            return;
        }
        if matches!(kind, kind::MOVING_BONES | kind::BONES) {
            let icon = (*s).is_icon;
            let far = (*visual).far_model;
            // So far away that its picture will do. Things that move never fill their whole sphere.
            if !far.is_null() && !icon && looks_smaller(Self::camera(s), &(*visual).vis.sphere, 0.5, &*place, r_ssaLOD_A.get()) {
                return Self::add(s, far, place);
            }
            // The mask draws the same pose once more.
            let bones = icon || (*s).tag & !HUD_BITS != 0 && (*s).mask_on;
            let marks = !icon && normal && !(*s).mask_only;
            let body = &*(*visual).bones;
            if bones {
                xr_rs_bones_calculate(body, true);
            }
            if marks {
                renderer::see_marks(body);
            }
        } else if kind != kind::GROUP {
            return Self::add_parts(s, f, &[visual.cast_mut()], place);
        }
        Self::add_parts(s, f, (*visual).parts.all(), place)
    }
    unsafe fn add_parts(s: *mut Scene, f: &Finder, all: &[*mut Visual], place: *const Matrix) {
        if all.is_empty() {
            return;
        }
        let own = (*s).own;
        // The same model can be added at several places in one picture.
        let kept = if (*s).is_icon || (*s).keep_place { (*own).things.places.add(*place) } else { place };
        // While things are collected the view was made once, but for what is different for each of them.
        let mut own_view = if (*own).things.view.is_some() { None } else { Some(Self::moving_view(s)) };
        let from = From::new(Self::camera(s), &*kept, (*own).hom);
        let thing = Thing {
            object: if (*s).is_icon { null_mut() } else { (*s).object },
            xform: kept,
            fov: (*s).fov,
            tag: (*s).tag,
        };
        let on_layer = |visual| {
            let layer = BITS.layer.load(Relaxed);
            layer != 0 && ((*s).tag & layer != 0 || (f.layer_root)((*s).object)) && !is_particle(visual)
        };
        let mut rest = all;
        loop {
            let with_parts = {
                let things = &mut (*own).things;
                let (view, waiting) = match (&mut own_view, &mut things.view) {
                    (Some(view), _) => (view, None),
                    (None, Some(view)) => (view, Some(&mut things.waiting)),
                    (None, None) => return,
                };
                if !(*s).is_icon {
                    (view.wanted.fov, view.wanted.tag) = (thing.fov, thing.tag);
                }
                for bit in INVISIBLE..=CAMERA {
                    view.wanted.options = view.wanted.options & !(1 << bit) | (Self::is(s, bit) as u32) << bit;
                }
                let mut to = To { thing, frame: &mut things.frame, waiting, packets: 0, kept: false };
                let found = parts(&mut rest, view, &from, &on_layer, &mut to);
                count((*s).options, Count::ThingPackets, to.packets);
                found
            };
            match with_parts {
                Some(visual) => Self::add(s, visual, place),
                None => return,
            }
        }
    }

    /// The solid things that were found, with their parts and places, for rays. The same one may come more than once.
    pub(super) unsafe fn each_thing(s: *mut Scene, mut each: impl FnMut(*mut c_void, VisualPtr, *const Matrix)) {
        // The first pass of each of the two queues
        let found: Vec<_> = [0, 2].iter().flat_map(|&i| &(*(*s).own).things.frame.queues[i]).map(|p| (p.item.object, p.item.visual, p.item.matrix)).collect();
        for (object, visual, place) in found {
            each(object, visual, place.cast());
        }
    }
    pub(super) unsafe fn sees(s: *mut Scene, sector: u32) -> bool {
        (*(*s).own).views.sees(sector)
    }
    pub(super) unsafe fn clear_level(s: *mut Scene) {
        let level = &mut (*(*s).own).level;
        level.frame.clear();
        level.drawn = None;
    }
    pub(super) unsafe fn clear_things(s: *mut Scene) {
        let things = &mut (*(*s).own).things;
        things.frame.clear();
        things.places.clear();
        things.sorted = Default::default();
    }
    /// What of the level a shadow map shows. Without a sector to start in, the one before counts.
    pub(super) unsafe fn find_level_from(s: *mut Scene, start: u32, hom: *const Hom<'static>, rooms: *const Rooms, view: &Frustum, eye: Vec3, xform: &Matrix) {
        Self::clear_level(s);
        if start != NONE && !rooms.is_null() {
            Self::look(s, start, hom, &*rooms, view, eye, xform);
        }
        Self::find_level(s);
    }
    /// The same on another thread. Nothing else may use this scene until [`Scene::take_beside`].
    pub(super) unsafe fn find_beside(s: *mut Scene, start: u32, hom: *const Hom<'static>, rooms: *const Rooms, view: &Frustum, eye: Vec3, xform: &Matrix) {
        (*s).for_shadow_map = true;
        Self::find_level_from(s, start, hom, rooms, view, eye, xform);
        (*s).for_shadow_map = false;
        (*s).found_beside = true;
    }
    /// Whether that was done
    pub(super) unsafe fn take_beside(s: *mut Scene) -> bool {
        core::mem::take(&mut (*s).found_beside)
    }

    /// Everything, before another level
    unsafe fn clear(s: *mut Scene) {
        let own = &mut *(*s).own;
        own.views.clear();
        (own.level, own.things) = Default::default();
        own.screens.clear();
        own.mask.forward.clear();
        own.start = None;
        (*s).found_beside = false;
    }
}

// ---- C interface, only for rigs: xr_rs_scene.h of oracle/common/last_layers.sh ----
//
// Safety, for all of these: the scene is a living one of C++, and all that it names is that of the game. What takes a
// `Scene` can call the game, which may come back to the same scene. `xr_rs_scene_find_level` is the only one that may run
// beside the others.

/// `finder` can be null in a test that does not need it. Without a `drawer` it is drawn as the renderer does.
#[no_mangle]
pub extern "C" fn xr_rs_scene_new(finder: *const Finder, drawer: *const Drawer) -> *mut Own {
    Box::into_raw(Box::new(Own {
        finder,
        drawer: if drawer.is_null() { &super::renderer::DRAWER } else { drawer },
        start: None,
        eye: Vec3::ZERO,
        view: Frustum::default(),
        hom: null(),
        rooms: null(),
        views: Views::default(),
        level: LevelPart::default(),
        things: ThingPart::default(),
        mask: MaskPart::default(),
        screens: Vec::new(),
        found: Vec::new(),
        twice: Vec::new(),
    }))
}
/// # Safety
/// `own` is from `xr_rs_scene_new`, and not used again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_free(own: *mut Own) {
    drop(Box::from_raw(own));
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_clear(s: *mut Scene) {
    Scene::clear(s);
}
/// A new picture. `ways`: which bits of tags are live, on the layer, for hidden things and for things that are not solid. `second`: it is
/// for a scope, which has no masks.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_begin(s: *mut Scene, ways: &[u32; 4], second: bool) {
    let targets = ((*(*(*s).own).drawer).mask_targets)();
    let has = |target: Target| targets >> target as u32 & 1 != 0;
    let on = ways[0] != 0 && has(Target::Tags) && !second;
    (*s).mask_on = on;
    BITS.live.store(ways[0], Relaxed);
    BITS.layer.store(if on && has(Target::Layer) { ways[1] } else { 0 }, Relaxed);
    BITS.hidden.store(if on && has(Target::Cover) { ways[2] } else { 0 }, Relaxed);
    BITS.not_solid.store(if on && has(Target::Cover) { ways[3] } else { 0 }, Relaxed);
}
/// `set_Object`. `bus_mask`: its tags; `keep_place`: it is not an object of the game, so its place may be gone soon.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_object(s: *mut Scene, object: *mut c_void, bus_mask: u32, keep_place: bool) {
    ((*s).object, (*s).tag, (*s).keep_place) = (object, bus_mask & BITS.live.load(Relaxed), keep_place);
}
/// # Safety
/// See the note above. `place` stays until everything is drawn, but for `keep_place`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_add(s: *mut Scene, visual: VisualPtr, place: *const Matrix) {
    Scene::add(s, visual, place);
}
/// Something with a screen, which is drawn when the picture is
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_add_screen(s: *mut Scene, object: *mut c_void) {
    if Scene::is(s, NORMAL) {
        (*(*s).own).screens.push(object);
    }
}
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_sees(s: *mut Scene, sector: u32) -> bool {
    Scene::sees(s, sector)
}
/// How many corners the dark portals have.
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_fade_corners(s: *mut Scene) -> u32 {
    let own = (*s).own;
    if (*own).rooms.is_null() { 0 } else { (*own).views.fade_corners(&*(*own).rooms) }
}
/// Triangles that cover the dark portals, from near to far, and forgets them.
///
/// # Safety
/// See the note above. `out` has room for the corners.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_fade(s: *mut Scene, ambient: u32, out: *mut super::seen::Corner) {
    let own = (*s).own;
    let how = super::seen::Fade { eye: (*own).eye, lod_a: r_ssaLOD_A.get(), lod_b: r_ssaLOD_B.get(), ambient, all: (psDeviceFlags.get() & DRAW_PORTALS) as i32 };
    (*own).views.fade(&*(*own).rooms, &how, out);
}
/// `CRender::Calculate`: which size in the picture counts as small, for one of so many pixels
#[no_mangle]
pub extern "C" fn xr_rs_scene_sizes(pixels: u32, fov: f32) {
    let sqr = |x: f32| x * x;
    let screen = pixels as f32 * sqr(90.0 / fov) * (crate::math::EPS_S + ps_r__LOD.get());
    r_ssaDISCARD.set(sqr(ps_r__ssaDISCARD.get()) / screen);
    r_ssaLOD_A.set(sqr(ps_r2_ssaLOD_A.get() / 3.0) / screen);
    r_ssaLOD_B.set(sqr(ps_r2_ssaLOD_B.get() / 3.0) / screen);
    r_ssaGLOD_start.set(sqr(ps_r__GLOD_ssa_start.get() / 3.0) / screen);
    r_ssaGLOD_end.set(sqr(ps_r__GLOD_ssa_end.get() / 3.0) / screen);
    r_dtex_range.set(ps_r2_df_parallax_range.get() * screen / (1024.0 * 768.0));
}

impl Scene {
    /// For who fills it: [`Finder::spatials`]
    pub(super) unsafe fn found<'a>(this: *mut Scene) -> &'a mut Vec<crate::spatial::Shared> {
        &mut (*(*this).own).found
    }
}
impl Own {
    fn list(&mut self, list: List) -> &mut Vec<Item> {
        if list.is_level() { self.level.frame.list(list) } else { self.things.frame.list(list) }
    }
    /// The same, from near to far or as it is drawn
    fn sorted(&mut self, list: List) -> &mut Vec<Item> {
        let all = self.list(list);
        // SAFETY: these are plain bytes with the key first.
        unsafe { sort_items::<48>(all.as_mut_ptr().cast(), all.len(), list.order()) };
        all
    }
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// Forgets the parts of the level.
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_clear_level(s: *mut Scene) {
    Scene::clear_level(s);
}

/// Forgets the things. Without [`xr_rs_scene_find_things`] nothing else does so with all of them.
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_clear_things(s: *mut Scene) {
    Scene::clear_things(s);
}

/// [`Scene::find_beside`]. `start` is [`NONE`] for no sector.
///
/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_find_beside(s: *mut Scene, start: u32, hom: *const Hom<'static>, rooms: *const Rooms, view: &Frustum, eye: &Vec3, xform: &Matrix) {
    Scene::find_beside(s, start, hom, rooms, view, *eye, xform);
}

/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_find_level(s: *mut Scene) {
    Scene::find_level(s);
}

/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scene_find_things(s: *mut Scene, ignore: *mut c_void) {
    Scene::find_things(s, ignore);
}

/// # Safety
/// What is given is there.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scene_look(s: *mut Scene, start: u32, hom: *const Hom<'static>, rooms: &Rooms, view: &Frustum, eye: &Vec3, xform: &Matrix) {
    Scene::look(s, start, hom, rooms, view, *eye, xform);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_stay() {
        let mut places = Places::default();
        for _ in 0..2 {
            let at = |i: usize| Matrix { c: Vec3::splat(i as f32), ..Matrix::IDENTITY };
            let all: Vec<_> = (0..200).map(|i| places.add(at(i))).collect();
            assert!(all.iter().enumerate().all(|(i, &m)| unsafe { *m } == at(i)));
            places.clear();
        }
        assert_eq!(places.blocks.len(), 4);
    }
    #[test]
    fn sizes_of_a_picture() {
        xr_rs_scene_sizes(1920 * 1080, 90.0);
        let screen = 1920.0 * 1080.0 * (crate::math::EPS_S + 0.75);
        assert_eq!((r_ssaDISCARD.get(), r_ssaGLOD_end.get()), (49.0 / screen, (64.0f32 / 3.0) * (64.0 / 3.0) / screen));
    }
}
