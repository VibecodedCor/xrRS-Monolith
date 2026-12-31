//! Lamps: whether they are seen, their shadow maps, and their light. Ported from `lights_render.cpp`, `light_vis.cpp` and parts of
//! `light.cpp` and `r4_rendertarget_phase_smap_S.cpp`.
//!
//! The shadow maps of lamps share one square picture. As many as fit are drawn into it, then these lamps light the scene, and the
//! picture is used again for the next ones.

use super::beside::Beside;
use super::shared_map::{pack, wanted_size};
use super::{Host, LightKept, Painter, Scope, SHARED_MAP};
use crate::frame_numbers::FrameNumbers;
use crate::frustum::{Frustum, Visible};
use crate::graphics::backend::Renderer;
use crate::graphics::hom;
use crate::graphics::lamp::{self, Lamp};
use crate::graphics::light::{Bounce, Light};
use crate::graphics::lighting::{self, Kind, Mirror};
use crate::graphics::passes::canvas::{self, Stencil};
use crate::graphics::scene::draw::{HAS_SEEN_THROUGH, HAS_SOLID};
use crate::graphics::scene::for_lamps::{self, Look};
use crate::graphics::scene::Scene;
use crate::graphics::sector;
use crate::graphics::settings::{ps_r2_ls_flags, ps_r2_shadow_lod_min, ps_r2_shadow_omnipart_vischeck, ps_ssfx_volumetric};
use crate::graphics::settings::flags::R2FLAG_R1LIGHTS;
use crate::math::scalar::{deg2rad, max, similar};
use crate::math::{crt, Vec3, EPS};
use core::cell::UnsafeCell;

/// `XrRsFrameLamps`: the camera and the settings
#[repr(C)]
pub struct Lamps<'a> {
    pub(in crate::graphics) view: &'a Frustum,
    pub(in crate::graphics) camera: Vec3,
    pub(in crate::graphics) camera_direction: Vec3,
    /// In degrees, and from top to bottom
    pub(in crate::graphics) fov: f32,
    pub(in crate::graphics) aspect: f32,
    pub(in crate::graphics) near: f32,
    /// Lamps without and with shadows count as seen, without a question to the graphics card.
    pub(in crate::graphics) unasked: [u32; 2],
    /// Of shadow maps: `r2_ls_squality`
    pub(in crate::graphics) quality: f32,
    /// Lamps have beams, which are seen; as a whole, and in a picture so many times smaller
    pub(in crate::graphics) beams: u32,
    pub(in crate::graphics) beams_seen: u32,
    pub(in crate::graphics) whole_beams: u32,
    pub(in crate::graphics) beams_smaller: u32,
    /// There is grass that throws shadows; in so many maps of the sun, and in those of lamps up to that distance
    pub(in crate::graphics) grass: u32,
    pub(in crate::graphics) grass_maps: f32,
    pub(in crate::graphics) grass_reach: f32,
    /// Walls give light back, but not less than this.
    pub(in crate::graphics) mirrors: u32,
    pub(in crate::graphics) mirrors_least: f32,
    /// Where the fog hides everything
    pub(in crate::graphics) fog: f32,
    /// `-noshadows`
    pub(in crate::graphics) no_shadows: u32,
}
const _: () = assert!(size_of::<Lamps>() == 104);

/// `light_Package`: the lamps of a picture
struct Lists {
    shadowed: Vec<*mut Lamp>,
    /// Those without shadows, which light to all sides or with a cone
    round: Vec<*mut Lamp>,
    cones: Vec<*mut Lamp>,
}
impl Lists {
    const NONE: Lists = Lists { shadowed: Vec::new(), round: Vec::new(), cones: Vec::new() };
    fn clear(&mut self) {
        for list in [&mut self.shadowed, &mut self.round, &mut self.cones] {
            list.clear();
        }
    }
}
/// First those that are known to be seen, then those that wait for the graphics card and were not seen before
struct Main(UnsafeCell<[Lists; 2]>);
// SAFETY: only for the thread that draws
unsafe impl Sync for Main {}
static FOUND: Main = Main(UnsafeCell::new([Lists::NONE; 2]));

/// The lamps of this picture with shadows that are known to be seen, the camera, and the number of the picture
pub(in crate::graphics) unsafe fn with_shadows(work: impl FnOnce(&[*mut Lamp], &FrameNumbers, u32)) {
    let host = lamp::host();
    work(&(&*FOUND.0.get())[0].shadowed, &*host.numbers, *host.frame);
}

/// `XrRsLampCounts`: for the developer's numbers on the screen
#[repr(C)]
#[derive(Default)]
pub struct Counts {
    pub(in crate::graphics) drawn: u32,
    pub(in crate::graphics) shadowed: u32,
    pub(in crate::graphics) shadowed_seen: u32,
    pub(in crate::graphics) shadowed_drawn: u32,
    pub(in crate::graphics) shadowed_unseen: u32,
    pub(in crate::graphics) shadowed_most: u32,
    pub(in crate::graphics) shadowed_seen_most: u32,
    pub(in crate::graphics) round: u32,
    pub(in crate::graphics) cones: u32,
    pub(in crate::graphics) round_drawn: u32,
    pub(in crate::graphics) cones_drawn: u32,
}

// ---- Which lamps there are -------------------------------------------------------------------------

/// `CLight_DB::add_light` for all that the scene shows. They stay in the lists until they are drawn.
pub(super) unsafe fn find(host: &Host, p: &Painter, set: &Lamps, scene: *mut Scene) {
    let lists = FOUND.0.get();
    (*lists).iter_mut().for_each(Lists::clear);
    let fixed_too = ps_r2_ls_flags.get() & R2FLAG_R1LIGHTS != 0;
    for_lamps::find_lights(scene, |l| {
        if !(Lamp::fade_for(l, set.camera) > ps_r2_shadow_lod_min.get() && Lamp::is_in_rooms_of(l, scene)) {
            return;
        }
        let lamp = &mut *l;
        if core::mem::replace(&mut lamp.listed, p.now.frame) == p.now.frame {
            return;
        }
        if set.no_shadows != 0 {
            lamp.shadow = false;
        }
        // Those of the level are in its light maps already, but can be wanted anyway. None is seen behind the fog.
        if lamp.fixed && !fixed_too || set.camera.distance_to_sqr(lamp.bounds.p) > set.fog * set.fog {
            return;
        }
        list(host, p, set, l, &mut *lists);
    });
}

/// `export_`: where it is and whether it is seen, and into the lists. One that shines everywhere with shadows is not in one itself, but
/// its six sides are.
unsafe fn list(host: &Host, p: &Painter, set: &Lamps, l: *mut Lamp, lists: &mut [Lists; 2]) {
    let frame = p.now.frame;
    (*l).put(frame);
    let mut add = |l: *mut Lamp| {
        let seen = &(*l).seen;
        let lists = &mut lists[usize::from(seen.pending && !seen.visible)];
        let list = if (*l).shadow {
            &mut lists.shadowed
        } else if (*l).light.kind == Kind::Point {
            &mut lists.round
        } else {
            &mut lists.cones
        };
        list.push(l);
    };
    match ((*l).light.kind, (*l).shadow) {
        (Kind::Point, true) => {
            Lamp::need_sides(l);
            ask_for(host, p, set, l);
            for number in 0..6 {
                let side = (&(*l).sides)[number];
                Lamp::follow(side, l, number as i32, frame);
                if ps_r2_shadow_omnipart_vischeck.get() != 0 {
                    ask_for(host, p, set, side);
                } else {
                    (*side).found_like(&*l);
                }
                add(side);
            }
        }
        (Kind::Point | Kind::Spot, shadow) => {
            if shadow {
                (*l).beam_strength = ps_ssfx_volumetric.get()[1];
            }
            ask_for(host, p, set, l);
            add(l);
        }
        _ => (),
    }
}
/// `vis_prepare`
unsafe fn ask_for(host: &Host, p: &Painter, set: &Lamps, l: *mut Lamp) {
    Lamp::renew_walls(l);
    ask(host, p, set, &mut *l);
}

// ---- Whether a lamp is seen ------------------------------------------------------------------------

/// How many pictures a lamp that was near, or just seen, is left alone: at least the first, less than the second
const SOON: [i32; 2] = [1, 3];
const LATER: [i32; 2] = [10, 20];
/// With no more pixels than these a lamp is not seen.
const FEW_PIXELS: u64 = 4;

impl Lamp {
    fn found(&mut self, visible: bool) {
        self.seen.visible = visible;
        self.seen.pending = false;
    }
    fn ask_again(&mut self, p: &Painter, [least, end]: [i32; 2]) {
        self.seen.next_test = p.now.frame.wrapping_add((least + p.random(end - least)) as u32);
    }
}

/// Finds out whether a lamp is seen, or asks the graphics card. `hear` gets its answer.
unsafe fn ask(host: &Host, p: &Painter, set: &Lamps, lamp: &mut Lamp) {
    if !lamp.active {
        return lamp.found(false);
    }
    if !lamp.asked || lamp.hud {
        return lamp.found(true);
    }
    if p.now.frame < lamp.seen.next_test {
        return;
    }
    // In the light, or so near that the screen may cut into it?
    let x0 = set.near / crt::cosf(deg2rad(set.fov * set.aspect * 0.5));
    let x1 = set.near / crt::cosf(deg2rad(set.fov * 0.5));
    let safe = max(max(set.near, max(x0, x1)), (x0 * x0 + x1 * x1).sqrt());
    let distance = set.camera.distance_to(lamp.bounds.p);
    let r = lamp.bounds.r;
    lamp.seen.distance = distance;
    if set.unasked[usize::from(lamp.shadow)] != 0 || distance <= r * 1.01 + safe + r * 0.1 {
        lamp.found(true);
        return lamp.ask_again(p, SOON);
    }
    if core::mem::replace(&mut lamp.seen.pending, true) {
        return;
    }
    let card = Renderer::game();
    (host.stand)(&lamp.place);
    card.begin_question(lamp.seen.question);
    // A beam is seen if any of its body is; anything else only on what is in the picture.
    let body = lamp.kind == Kind::Spot && lamp.shadow && lamp.beam;
    p.stencil(if body { Stencil::off() } else { Stencil::only(1, canvas::LESS_EQUAL, 1, 0xFF) });
    p.draw_volume(lamp.kind);
    card.end_question(lamp.seen.question);
}

/// `vis_update`
unsafe fn hear(p: &Painter, lamp: &mut Lamp) {
    if !lamp.seen.pending {
        return;
    }
    match Renderer::game().answer(lamp.seen.question) {
        Ok(Some(pixels)) => {
            let visible = pixels > FEW_PIXELS;
            lamp.found(visible);
            lamp.ask_again(p, if visible { LATER } else { [1, 1] });
        }
        Ok(None) => lamp.ask_again(p, [1, 1]),
        // Better too many lamps than some that come and go.
        Err(_) => {
            lamp.found(true);
            lamp.ask_again(p, SOON);
        }
    }
}

// ---- The light --------------------------------------------------------------------------------------

/// `render_lights`: draws one of the lists, and forgets it.
pub(super) unsafe fn draw(host: &Host, p: &Painter, kept: &mut LightKept, set: &Lamps, waiting: bool, count: &mut Counts) {
    let lists = &mut (&mut *FOUND.0.get())[usize::from(waiting)];
    let Lists { shadowed, round, cones } = &*lists;
    count.shadowed += shadowed.len() as u32;
    count.round += round.len() as u32;
    count.cones += cones.len() as u32;
    count.shadowed_most = count.shadowed_most.max(shadowed.len() as u32);

    let mut frame = Frame { host, p, kept, set, count };
    p.scope(Scope::SHADOWED_LIGHTS, || frame.with_shadows(shadowed));
    p.scope(Scope::UNSHADOWED_LIGHTS, || {
        p.scope(Scope::POINT_LIGHTS_ACCUM_UNSH, || {
            for &l in round {
                frame.count.round_drawn += u32::from(frame.without_shadows(l, lighting::point));
            }
        });
        p.scope(Scope::SPOT_LIGHTS_ACCUM_UNSH, || {
            for &l in cones {
                frame.count.cones_drawn += u32::from(frame.without_shadows(l, lighting::cone));
            }
        });
    });
    lists.clear();
}

struct Frame<'a, 'p> {
    host: &'a Host,
    p: &'a Painter<'p>,
    kept: &'a mut LightKept,
    set: &'a Lamps<'a>,
    count: &'a mut Counts,
}
impl Frame<'_, '_> {
    unsafe fn without_shadows(&mut self, l: *mut Lamp, light: fn(&Painter, &mut LightKept, &Lamp)) -> bool {
        let lamp = &mut *l;
        hear(self.p, lamp);
        if !lamp.seen.visible {
            return false;
        }
        lamp.fade = 1.0;
        light(self.p, self.kept, lamp);
        self.mirrors(lamp);
        self.count.drawn += 1;
        true
    }

    unsafe fn with_shadows(&mut self, all: &[*mut Lamp]) {
        let p = self.p;
        let mut lamps = Vec::new();
        p.scope(Scope::PHASE_VIS_UPDATE, || lamps = self.seen(all));
        let number = lamps.len() as u32;
        self.count.shadowed_seen += number;
        self.count.shadowed_seen_most = self.count.shadowed_seen_most.max(number);
        p.scope(Scope::PHASE_CALC_POOLS, || lamps = pack(core::mem::take(&mut lamps), p.now.map_size));
        if number != 0 {
            (self.host.shadow_phase)();
        }

        let jobs = Beside::jobs(self.host, &lamps);
        let mut beside = Beside::begin(self.host, &jobs);
        // The next ones are at the end.
        while let Some(&last) = lamps.last() {
            let filling = (*last).seen.map;
            let first = lamps.iter().rposition(|&lamp| (*lamp).seen.map != filling).map_or(0, |before| before + 1);
            let mut these = lamps.split_off(first);
            these.reverse();
            p.scope(Scope::GENERATE_SHMAPS, || {
                p.clear_depth_of(SHARED_MAP);
                these.retain(|&lamp| {
                    let mut lights = false;
                    p.scope(Scope::RENDER_SHADOWS, || lights = self.draw_map(lamp, &mut beside));
                    lights
                });
            });
            if !these.is_empty() {
                self.count.shadowed_drawn += these.len() as u32;
                p.scope(Scope::SPOT_LIGHTS_ACCUM_SH, || these.iter().for_each(|&lamp| self.light(lamp)));
            }
        }
    }

    /// Those that are seen, with the size that their shadow maps should have
    unsafe fn seen(&mut self, all: &[*mut Lamp]) -> Vec<*mut Lamp> {
        let mut found = Vec::with_capacity(all.len());
        for &l in all {
            let whole = (*l).whole;
            if whole.is_null() || ps_r2_shadow_omnipart_vischeck.get() != 0 {
                hear(self.p, &mut *l);
            } else if (*whole).sides[0] == l {
                hear(self.p, &mut *whole);
                for side in (*whole).sides {
                    (*side).found_like(&*whole);
                }
            }
            let lamp = &mut *l;
            if !lamp.seen.visible {
                self.count.shadowed_unseen += 1;
                continue;
            }
            if !lamp.hud {
                (lamp.map.x, lamp.map.y, lamp.map.translucent) = (0, 0, false);
                lamp.map.size = wanted_size(lamp, self.set);
            }
            found.push(l);
        }
        found
    }

    /// False if the lamp lights nothing: neither things nor the air
    unsafe fn draw_map(&self, l: *mut Lamp, beside: &mut Beside) -> bool {
        let (host, p, scene) = (self.host, self.p, (*l).scene);
        let decorates = Lamp::find(l, host, beside.take(l));
        let found = for_lamps::has(scene);
        if found & (HAS_SOLID | HAS_SEEN_THROUGH) == 0 {
            return (*l).beam && self.set.beams != 0;
        }
        p.depth_only(SHARED_MAP);
        {
            let map = &(*l).map;
            p.part([map.x, map.y, map.size, map.size].map(|n| n as f32));
            p.stencil(Stencil::off());
            (host.see_from)(&map.view, &map.project);
        }
        (host.draw_scene)(scene, 0);
        if (*l).shadow && !decorates && self.grass_is_seen(&*l) {
            (host.draw_grass_for_lamp)(l);
        }
        (*l).map.translucent = found & HAS_SEEN_THROUGH != 0;
        if (*l).map.translucent {
            lighting::tint(p, &*l);
            (host.draw_scene)(scene, 1);
            (host.draw_scene_sorted)(scene);
        }
        true
    }
    /// `check_grass_shadow`
    fn grass_is_seen(&self, lamp: &Lamp) -> bool {
        let set = self.set;
        // Without grass in the maps of the sun there is none in others either.
        set.grass != 0
            && !(set.grass_maps < 1.0)
            && !(lamp.seen.distance > set.grass_reach)
            && !matches!(set.view.test_sphere(lamp.position, lamp.range * 0.6, &mut 0xFF), Visible::None)
    }

    unsafe fn light(&mut self, l: *mut Lamp) {
        let p = self.p;
        Lamp::fade_for(l, self.set.camera);
        let lamp = &mut *l;
        lighting::cone(p, self.kept, lamp);
        self.count.drawn += 1;
        self.mirrors(lamp);
        if !lamp.beam || self.set.beams_seen == 0 {
            return;
        }
        p.scope(Scope::ACCUM_VOLUMETRIC, || {
            let [w, h] = p.now.screen.map(|x| x as f32);
            let smaller = p.now.sss_beams != 0;
            if smaller {
                let by = self.set.beams_smaller as f32;
                p.size(w / by, h / by);
            }
            if self.set.whole_beams != 0 {
                lighting::beam(p, self.kept, lamp);
            } else {
                lighting::beam_slices(p, self.kept, lamp);
            }
            if smaller {
                p.size(w, h);
            }
        });
    }

    /// `render_indirect`: walls that the lamp shines on give some of it back, as if there were small lamps.
    fn mirrors(&mut self, lamp: &Lamp) {
        if self.set.mirrors == 0 || lamp.walls.is_empty() {
            return;
        }
        let energy = (lamp.color.x + lamp.color.y + lamp.color.z) / 3.0;
        // One lamp goes from wall to wall. It does not take the trouble for a small step, or for a range that is nearly the same.
        let mut position = Vec3::new(0.0, -1000.0, 0.0);
        let mut range = 8.0;
        for at @ Bounce { .. } in &lamp.walls {
            let energy = energy * at.energy;
            if energy < self.set.mirrors_least {
                continue;
            }
            if !position.similar(at.position, EPS) {
                position = at.position;
            }
            // As far as it can still be told from black
            const LEAST: f32 = 1.0 / 255.0;
            let reach = (energy - LEAST) / LEAST;
            if reach < 0.1 {
                continue;
            }
            if !similar(range, reach, max(range * 0.1, EPS)) {
                range = reach;
            }
            let mut up = Vec3::new(0.0, 1.0, 0.0);
            if up.dot(at.dir).abs() > 0.99 {
                up = Vec3::new(0.0, 0.0, 1.0);
            }
            let direction = at.dir.normalize();
            let place = Light::reflected(position, direction, up.cross(at.dir).normalize().normalize(), range).place();
            lighting::mirror(self.p, self.kept, &Mirror { place, position, direction, color: lamp.color.mul(at.energy), range });
            self.count.drawn += 1;
        }
    }
}

impl Lamp {
    fn found_like(&mut self, whole: &Lamp) {
        self.seen.pending = whole.seen.pending;
        self.seen.visible = whole.seen.visible;
    }

    /// Looks for what of the level its shadow map shows. Only for lamps with a scene that nobody else uses
    pub(super) unsafe fn find_beside(l: *mut Lamp) {
        Self::look(l, true);
    }
    unsafe fn look(l: *mut Lamp, beside: bool) {
        let rooms = sector::game().map_or(core::ptr::null(), |rooms| rooms);
        let start = Self::room(l);
        let map = &(*l).map;
        for_lamps::find_level((*l).scene, beside, &Look { start, hom: hom::game(), rooms, view: &map.frustum, eye: (*l).light.position, xform: &map.combine });
    }
    /// Everything that its shadow map shows. `beside`: [`Lamp::find_beside`] was called for it. True if it only throws the shadows of the
    /// things that it belongs to
    unsafe fn find(l: *mut Lamp, host: &Host, beside: bool) -> bool {
        let scene = (*l).scene;
        let mut decor = Self::decor(l).peekable();
        if decor.peek().is_some() {
            for_lamps::clear_things(scene);
            decor.for_each(|thing| (host.show)(thing, scene));
            return true;
        }
        if beside && for_lamps::take_beside(scene) {
            (*l).count_drawn();
        } else if (*l).is_new() {
            Self::look(l, false);
            (*l).count_drawn();
        }
        for_lamps::find_things(scene, (*l).ignore);
        false
    }
}
