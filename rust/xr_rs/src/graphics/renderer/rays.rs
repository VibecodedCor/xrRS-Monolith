//! Shadows of the sun, light of the sky and mirrors by [`rays`](crate::graphics::rays), in the pictures of the game: what they are asked for
//! and where the answer goes. All of it only if the player wants it, and off for good, with a line in the log, if the graphics card
//! can't do it.
//!
//! The light of the sky takes the place of what the level has for it (`hemi`, in the picture with the normals), as all shaders use
//! that. The shadow goes where Screen Space Shaders look for their small shadows; without those, what the sun has lit is multiplied
//! with it. What mirrors show takes the place of what Screen Space Shaders find on the screen, before they blur it; without those it goes
//! over the picture. Shaders of mods write normals and `hemi` in ways of their own, so the shaders here ask theirs.

use super::pass::{self, To};
use super::{card, is, lights, maps, numbers, options, parts, target, target_host, weather, Ask, Mine};
use crate::file_system::game;
use crate::graphics::draw_list::VisualPtr;
use crate::graphics::engine::engine;
use crate::graphics::lamp::level::xr_rs_sun;
use crate::graphics::level_load;
use crate::graphics::lighting;
use crate::graphics::model_part::{Part, ONE_BONE};
use crate::graphics::painter::ShaderRef;
use crate::graphics::passes::canvas::{corners, Corner, Step, Target, NO_STEP, WHITE};
use crate::graphics::rays::card::{Rays, TONES};
use crate::graphics::rays::level::{columns, read, Looks};
use crate::graphics::rays::pictures::{small, Small};
use crate::graphics::rays::shapes::{Bone, Level, Mesh, Moving, View};
use crate::graphics::scene::Scene;
use crate::graphics::settings::*;
use crate::graphics::target::{self as targets, Wish};
use crate::graphics::values::{fog_now, moved};
use crate::math::{Matrix, Vec2, Vec3, Vec4, EPS_S};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

/// `D3DFMT_A16B16G16R16F`, `D3DFMT_G16R16F`
const FOUR_HALVES: u32 = 113;
const TWO_HALVES: u32 = 112;
/// Of pictures that rays look at, in each direction
const PICTURE: u32 = 128;
/// A picture from so far away has nothing in common with the last one.
const JUMP: f32 = 20.0;
/// Where the depth of hands ends, `Range::Near`
const HANDS_END: f32 = 0.02;
/// How bright a picture of the sky is, about
const SKY: f32 = 0.4;
/// After so many pictures the log says what one takes.
const TELL: u32 = 600;

/// What the thread that reads the level gives
type Read = Option<(Level, Vec<Option<Small>>)>;
struct Reading {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Read>>,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Our pictures: normals and distances, what else is where `hemi` is, and the answer
struct Pictures {
    all: [*mut targets::Target; 3],
    size: [u32; 2],
}
const NAMES: [(&CStr, u32); 3] = [(c"$user$rays_surface", FOUR_HALVES), (c"$user$rays_kept", TWO_HALVES), (c"$user$rays_light", FOUR_HALVES)];
impl Pictures {
    unsafe fn new(size: [u32; 2]) -> Self {
        let host = target_host();
        let all = NAMES.map(|(name, format)| targets::make(&host, name, &Wish { size, format, samples: 1, unordered: false, mips: false }));
        Self { all, size }
    }
    unsafe fn is(&self, which: usize) -> &targets::Target {
        &*self.all[which]
    }
}
impl Drop for Pictures {
    fn drop(&mut self) {
        // SAFETY: each is ours, and nothing is drawn now.
        unsafe {
            let host = target_host();
            self.all.iter().for_each(|&t| targets::drop_one(&host, t));
        }
    }
}

fn are_there(files: &[&str]) -> bool {
    files.iter().all(|name| game::files().exists(Some(c"$game_shaders$"), format!("r3\\{name}").as_bytes()))
}
struct Shaders {
    prepare: ShaderRef,
    /// Over that, where hands are
    hands: ShaderRef,
    sky: ShaderRef,
    /// Into the picture of small shadows, and into the light
    shadow: ShaderRef,
    shadow_on_light: ShaderRef,
}
impl Shaders {
    fn new() -> Option<Self> {
        // The engine would draw with its stub in place of what is missing: the mod with these files may be switched off.
        const FILES: [&str; 9] =
            ["rays_prepare.s", "rays_prepare.ps", "rays_hands.s", "rays_hands.ps", "rays_sky.s", "rays_sky.ps", "rays_shadow.s", "rays_shadow.ps", "rays_shadow_light.s"];
        if !are_there(&FILES) {
            return None;
        }
        let make = |name| ShaderRef::make_with(name, None);
        Some(Self { prepare: make(c"rays_prepare")?, hands: make(c"rays_hands")?, sky: make(c"rays_sky")?, shadow: make(c"rays_shadow")?, shadow_on_light: make(c"rays_shadow_light")? })
    }
}

/// For mirrors: what is on the screen and how much of a mirror it is, what is seen in them, and what the screen shows for some light
const MIRRORS: [(&CStr, u32); 3] = [(c"$user$rays_scene", FOUR_HALVES), (c"$user$rays_seen", FOUR_HALVES), (c"$user$rays_tones", FOUR_HALVES)];
struct Mirrors {
    kind: Kind,
    pictures: Pictures,
    scene: ShaderRef,
    tones: ShaderRef,
    seen: ShaderRef,
}
impl Mirrors {
    /// `kind`: whose pictures it reads and writes
    unsafe fn new(size: [u32; 2], kind: Kind) -> Option<Self> {
        let (scene, seen, files): (_, _, [&str; 6]) = match kind {
            Kind::Sss24 => (c"rays_scene_sss", c"rays_seen_sss", ["rays_scene_sss.s", "rays_scene_sss.ps", "rays_seen_sss.s", "rays_seen_sss.ps", "rays_tones.s", "rays_tones.ps"]),
            Kind::Sss23 => (c"rays_scene_sss23", c"rays_seen_sss", ["rays_scene_sss23.s", "rays_scene_sss23.ps", "rays_seen_sss.s", "rays_seen_sss.ps", "rays_tones.s", "rays_tones.ps"]),
            Kind::All => (c"rays_scene_all", c"rays_seen", ["rays_scene_all.s", "rays_scene_all.ps", "rays_seen.s", "rays_seen.ps", "rays_tones.s", "rays_tones.ps"]),
            Kind::Alone => (c"rays_scene", c"rays_seen", ["rays_scene.s", "rays_scene.ps", "rays_seen.s", "rays_seen.ps", "rays_tones.s", "rays_tones.ps"]),
        };
        if !are_there(&files) {
            return None;
        }
        let host = target_host();
        let make = |(name, format), size| targets::make(&host, name, &Wish { size, format, samples: 1, unordered: false, mips: false });
        let [a, b, c] = MIRRORS;
        let pictures = Pictures { all: [make(a, size), make(b, size), make(c, [TONES, 1])], size };
        let shader = |name| ShaderRef::make_with(name, None);
        Some(Self { kind, pictures, scene: shader(scene)?, tones: shader(c"rays_tones")?, seen: shader(seen)? })
    }
}
/// Screen Space Shaders, or none
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sss24,
    Sss23,
    Alone,
    /// To look at what rays find: all is a mirror.
    All,
}

/// Goes with the targets
#[derive(Default)]
pub(super) struct Own {
    // In this order they are dropped.
    reading: Option<Reading>,
    rays: Option<Rays>,
    shaders: Option<Shaders>,
    pictures: Option<Pictures>,
    mirrors: Option<Mirrors>,
    /// By where the part is
    meshes: HashMap<usize, (Weak<Part>, Arc<Mesh>)>,
    /// The level could not be read.
    no_level: bool,
    eye: Vec3,
    drawn: u32,
    /// The picture of small shadows has some of ours.
    in_small_shadows: bool,
}

/// What rays do in this picture
#[derive(Clone, Copy, Default, PartialEq)]
struct Now {
    done: bool,
    /// Rays were there, so mirrors can be asked for.
    traced: bool,
    sun: bool,
    /// The light of the sun has still to be multiplied with the shadow.
    after: bool,
}
static NOW: Mine<Now> = Mine::new(Now { done: false, traced: false, sun: false, after: false });
static OWN: Mine<Option<Box<Own>>> = Mine::new(None);
unsafe fn own() -> *mut Own {
    &raw mut **(*OWN.at()).get_or_insert_default()
}

/// The targets go, and with them everything here
pub(super) unsafe fn end() {
    *OWN.at() = None;
}
/// The level goes
pub(super) unsafe fn level_goes() {
    let Some(own) = (*OWN.at()).as_deref_mut() else { return };
    own.reading = None;
    own.no_level = false;
    own.meshes.clear();
    if let Some(rays) = &mut own.rays {
        if let Err(why) = rays.forget_level() {
            give_up(&why);
        }
    }
}
/// A new picture begins
pub(super) unsafe fn begin() {
    *NOW.at() = Now::default();
}
/// The shadows of the sun are found by rays in this picture.
pub(super) unsafe fn has_sun() -> bool {
    (*NOW.at()).sun
}

fn wants_sun() -> bool {
    ps_r_rt_shadows.get() != 0
}
fn wants_sky() -> bool {
    ps_r_rt_ambient.get() != 0
}
fn wants_mirrors() -> bool {
    ps_r_rt_reflections.get() != 0
}
unsafe fn give_up(why: &str) {
    engine().say(format!("! Ray tracing is off: {why}"));
    ps_r_rt_shadows.set(0);
    ps_r_rt_ambient.set(0);
    ps_r_rt_reflections.set(0);
    // Not `None`: this may be called by something that has a part of it.
    (*NOW.at()).sun = false;
    (*NOW.at()).traced = false;
}

/// Before the light of a picture. `sun`: it shines.
pub(super) unsafe fn light(sun: bool) {
    let now = &mut *NOW.at();
    if core::mem::replace(&mut now.done, true) || is(Ask::Second) {
        return;
    }
    if !(wants_sun() || wants_sky() || wants_mirrors()) || options().dx10_msaa {
        // Nothing of it stays, neither pictures nor the level.
        if (*OWN.at()).is_some() {
            clean_small_shadows(&mut *own());
            end();
        }
        return;
    }
    let own = &mut *own();
    let sun = sun && wants_sun();
    match draw(own, sun) {
        Ok(true) => {
            (*NOW.at()).traced = true;
            (*NOW.at()).sun = sun;
            (*NOW.at()).after = sun && !into_small_shadows(own);
        }
        Ok(false) => clean_small_shadows(own),
        Err(why) => {
            give_up(&why);
            clean_small_shadows(own);
        }
    }
}
/// After the light of the sun, which is still alone
pub(super) unsafe fn after_sun() {
    if !core::mem::take(&mut (*NOW.at()).after) {
        return;
    }
    let own = &*own();
    let (Some(shaders), Some(light)) = (&own.shaders, target(Target::Accumulator)) else { return };
    over(&shaders.shadow_on_light, [Some(light), None]);
}

/// When all but water and glass is drawn, and a copy of it made: puts what mirrors show over what the shader of Screen Space
/// Shaders has found, which stays where rays have found nothing, or without those over the picture. False: it did not
pub(super) unsafe fn mirrors() -> bool {
    if !(*NOW.at()).traced || !wants_mirrors() {
        return false;
    }
    match draw_mirrors(&mut *own()) {
        Ok(done) => done,
        Err(why) => {
            give_up(&why);
            false
        }
    }
}
unsafe fn draw_mirrors(own: &mut Own) -> Result<bool, String> {
    let (Some(rays), Some(first)) = (&mut own.rays, &own.pictures) else { return Ok(false) };
    let sss = &options().ssfx;
    let kind = if !sss.ssr && ps_r_rt_reflections.get() == 2 { Kind::All } else if !sss.ssr { Kind::Alone } else if sss.is_24 { Kind::Sss24 } else { Kind::Sss23 };
    if own.mirrors.as_ref().is_none_or(|m| m.pictures.size != first.size || m.kind != kind) {
        own.mirrors = None;
        own.mirrors = Some(Mirrors::new(first.size, kind).ok_or("its shader files (gamedata\\shaders\\r3\\rays_scene*, rays_seen*, rays_tones*) are missing")?);
    }
    let Some(mirrors) = &own.mirrors else { return Ok(false) };
    if mirrors.pictures.all.iter().any(|&t| (*t).is.colours.is_null()) {
        return Err("there is no memory for its pictures".into());
    }
    let to = target(if sss.ssr { Target::Sss } else { Target::Generic0 }).ok_or("no picture for mirrors")?;
    let [scene, seen, tones] = rays.mirrors()?;
    let is = |i| mirrors.pictures.is(i);
    over(&mirrors.scene, [Some(is(0)), None]);
    over(&mirrors.tones, [Some(is(2)), None]);
    let orders = card().orders();
    orders.copy(scene, is(0).is.surface);
    orders.copy(tones, is(2).is.surface);
    if !rays.draw_mirrors()? {
        return Ok(false);
    }
    orders.copy(is(1).is.surface, seen);
    let smaller = if sss.ssr { ps_ssfx_ssr.get()[0].clamp(1.0, 2.0) } else { 1.0 };
    draw_over(&mirrors.seen, [Some(to), None], null_mut(), smaller);
    Ok(true)
}

/// Screen Space Shaders multiply the sun with this one
unsafe fn small_shadows<'a>() -> Option<&'a targets::Target> {
    target(Target::SssShadows).filter(|t| options().ssfx.sss && !t.is.colours.is_null())
}
/// It is not written in each picture.
fn draws_small_shadows() -> bool {
    ps_ssfx_sss_quality.get()[2] > 0.0
}
unsafe fn into_small_shadows(own: &mut Own) -> bool {
    let (Some(shaders), Some(to)) = (&own.shaders, small_shadows()) else { return false };
    if !draws_small_shadows() {
        card().orders().clear_colours(to.is.colours, [1.0; 4]);
    }
    over(&shaders.shadow, [Some(to), None]);
    own.in_small_shadows = true;
    true
}
unsafe fn clean_small_shadows(own: &mut Own) {
    if core::mem::take(&mut own.in_small_shadows) && !draws_small_shadows() {
        if let Some(to) = small_shadows() {
            card().orders().clear_colours(to.is.colours, [1.0; 4]);
        }
    }
}

/// All of the targets with this shader
unsafe fn over(shader: &ShaderRef, to: [Option<&targets::Target>; 2]) {
    draw_over(shader, to, null_mut(), 1.0);
}
/// What of the target has the depth of hands
unsafe fn over_near(shader: &ShaderRef, to: &targets::Target) {
    draw_over(shader, [Some(to), None], pass::host(&mut To::default()).shown_depth, 1.0);
}
/// With a depth to compare with, at the end of the part that hands have of it. `smaller`: only a part, at the top left
unsafe fn draw_over(shader: &ShaderRef, to: [Option<&targets::Target>; 2], depth: *mut c_void, smaller: f32) {
    let size = to[0].map_or([1; 2], |t| t.size);
    for t in to.into_iter().flatten() {
        card().unbind(t.texture.cast());
    }
    let [first, second] = to.map(|t| t.map_or(null_mut(), |t| t.is.colours));
    let Some(element) = shader.address().as_ref().map(|s| s.element(0)) else { return };
    let [w, h] = (*parts().screen).map(|n| n as f32);
    let vertices = corners(|x, y| Corner { p: Vec4::new(x * w, y * h, EPS_S, 1.0), color: WHITE, uv: Vec2::new(x, y) });
    let mut to = To::default();
    let host = pass::host(&mut to);
    let step = Step {
        targets: [first, second, null_mut(), null_mut()],
        element,
        vertices: (&raw const vertices).cast(),
        set_targets: 1,
        set_fourth: 1,
        set_depth: 1,
        plain: 1,
        depth,
        ..NO_STEP
    };
    (host.step)(host.to, &step);
    if depth.is_null() {
        host.card.part([0.0, 0.0, size[0] as f32 / smaller, size[1] as f32 / smaller]);
    } else {
        host.card.depths(size, HANDS_END, HANDS_END);
    }
    (host.draw)(host.to, 0);
}

/// False: not yet
unsafe fn draw(own: &mut Own, sun: bool) -> Result<bool, String> {
    if own.rays.is_none() {
        let screen = &*card().screen();
        let rays = Rays::new(screen.adapter().0, screen.device.0, screen.context.0)?;
        engine().say("* Ray tracing: Direct3D 12 works beside Direct3D 11");
        own.rays = Some(rays);
    }
    let Some(rays) = &mut own.rays else { return Ok(false) };
    if !wants_mirrors() {
        rays.forget_mirrors()?;
        own.mirrors = None;
    }
    if !rays.has_level() && !level(&mut own.reading, &mut own.no_level, rays)? {
        return Ok(false);
    }
    let position = target(Target::Position).ok_or("no picture with normals")?;
    if own.pictures.as_ref().is_none_or(|p| p.size != position.size) {
        own.pictures = None;
        own.pictures = Some(Pictures::new(position.size));
    }
    if own.shaders.is_none() {
        own.shaders = Some(Shaders::new().ok_or("its shader files (gamedata\\shaders\\r3\\rays_*) are missing")?);
    }
    let (Some(pictures), Some(shaders)) = (&own.pictures, &own.shaders) else { return Ok(false) };
    if pictures.all.iter().any(|&t| (*t).is.colours.is_null()) {
        return Err("there is no memory for its pictures".into());
    }

    let (moving, bones) = things(&mut own.meshes, sun);
    let view = view(sun);
    let eye = (*numbers()).position;
    if own.eye.distance_to(eye) > JUMP {
        rays.start_anew();
    }
    own.eye = eye;

    let [surface, light] = rays.pictures(position.size)?;
    over(&shaders.prepare, [Some(pictures.is(0)), Some(pictures.is(1))]);
    over_near(&shaders.hands, pictures.is(0));
    let orders = card().orders();
    orders.copy(surface, pictures.is(0).is.surface);
    if !rays.draw(&view, &moving, &bones)? {
        return Ok(false);
    }
    orders.copy(pictures.is(2).is.surface, light);
    if view.want_sky {
        over(&shaders.sky, [Some(position), None]);
    }
    own.drawn += 1;
    if own.drawn == TELL {
        let t = rays.times();
        let [w, h] = position.size;
        engine().say(format!("* Ray tracing: {w} x {h}, {} moving parts; shapes {:.2} ms, rays {:.2} ms, noise {:.2} ms, reflections {:.2} ms", moving.len(), t.build, t.trace, t.clean, t.mirrors));
    }
    Ok(true)
}

unsafe fn view(sun: bool) -> View {
    let (n, w) = (&*numbers(), weather());
    let (v, p, hands) = (&n.view, &n.project, &n.project_hud);
    let light = xr_rs_sun().as_ref();
    let three = |v: Vec3| [v.x, v.y, v.z];
    let bright = |v: Vec3| 0.2126 * v.x + 0.7152 * v.y + 0.0722 * v.z;
    // Upscalers and smoothing over time move each picture by a part of a pixel. Without this, shadows would shimmer.
    let [aside, above] = moved();
    let full = &n.full;
    View {
        eye: three(n.position),
        right: [v.i.x, v.j.x, v.k.x],
        up: [v.i.y, v.j.y, v.k.y],
        forward: [v.i.z, v.j.z, v.k.z],
        lens: [1.0 / p.i.x, 1.0 / p.j.y, p.k.x + aside, p.k.y + above],
        lens_hands: [1.0 / hands.i.x, 1.0 / hands.j.y, hands.k.x + aside, hands.k.y + above],
        full: {
            let row = |v: Vec3, w: f32| [v.x + aside * w, v.y + above * w, v.z, w];
            let [i, j, k, c] = [row(full.i, full.iw), row(full.j, full.jw), row(full.k, full.kw), row(full.c, full.cw)];
            [i[0], i[1], i[2], i[3], j[0], j[1], j[2], j[3], k[0], k[1], k[2], k[3], c[0], c[1], c[2], c[3]]
        },
        sun: light.map_or([0.0, 1.0, 0.0], |l| three(l.direction.normalize().mul(-1.0))),
        sun_color: light.map_or([0.0; 3], |l| three(l.color)),
        sky_light: bright(w.sky),
        sun_light: light.map_or([0.0; 3], |l| {
            let [color, _] = lighting::sun(&lights::now(), l.color, l.direction);
            [color.x, color.y, color.z]
        }),
        // As `L_ambient` and `env_color`; the picture of the sky, which shaders multiply that with, is not white.
        sky_color: three(w.sky.mul(4.0 * SKY * ps_r2_sun_lumscale_hemi.get()).add(w.ambient.mul(2.0 * (ps_r2_sun_lumscale_amb.get() + w.light_scale)))),
        fog: fog_now(),
        fog_color: three(w.fog),
        alone: !options().ssfx.ssr,
        wet: w.wetness.clamp(0.0, 1.0),
        want_sun: sun,
        want_sky: wants_sky(),
        sky_rays: ps_r_rt_quality.get().clamp(1, 3) as u32 - 1,
        bounce: ps_r_rt_bounce.get(),
    }
}

// ---- the level ----

/// Whether it is on the graphics card now
unsafe fn level(reading: &mut Option<Reading>, no_level: &mut bool, rays: &mut Rays) -> Result<bool, String> {
    if *no_level {
        return Ok(false);
    }
    let Some(now) = reading else {
        *reading = begin_reading()?;
        return Ok(false);
    };
    if !now.thread.as_ref().is_some_and(JoinHandle::is_finished) {
        return Ok(false);
    }
    let found = now.thread.take().and_then(|t| t.join().ok()).flatten();
    *reading = None;
    let Some((level, pictures)) = found else {
        *no_level = true;
        engine().say("! Ray tracing: the level could not be read");
        return Ok(false);
    };
    let bytes = rays.set_level(&level, &pictures)?;
    engine().say(format!(
        "* Ray tracing: level with {} triangles, {} pictures and {} things in {} MB",
        level.indices.len() / 3,
        pictures.iter().flatten().count(),
        level.places.len(),
        bytes >> 20
    ));
    Ok(true)
}
unsafe fn begin_reading() -> Result<Option<Reading>, String> {
    let looks: Vec<Looks> = level_load::shaders_now(|shader| {
        // The element for shadow maps
        let Some(element) = shader.and_then(|s| s.element(2).as_ref()) else { return Looks::Nothing };
        match element.pass(0).as_ref() {
            None => Looks::Nothing,
            Some(pass) if pass.clips() => Looks::Holes,
            Some(_) => Looks::Solid,
        }
    });
    if looks.is_empty() {
        return Ok(None);
    }
    // Now, as they are of another level later
    let paths = [&b"level"[..], b"level.geom"].map(|name| game::files().path_in(c"$level$", name));
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    let thread = std::thread::Builder::new().name("rays: level".into()).spawn(move || read_level(&paths, &looks, &told));
    Ok(Some(Reading { stop, thread: Some(thread.map_err(|e| e.to_string())?) }))
}
/// By a thread of its own
fn read_level([level, geometry]: &[Vec<u8>; 2], looks: &[Looks], stop: &AtomicBool) -> Read {
    let files = game::files();
    let level = files.open(level)?;
    let found = read(&level, &files.open(geometry)?, looks)?;
    if stop.load(Relaxed) {
        return None;
    }
    let names = level_load::pictures_of(&level);
    let mut pictures = Vec::with_capacity(looks.len());
    for (i, look) in looks.iter().enumerate() {
        if stop.load(Relaxed) {
            return None;
        }
        let name = names.get(i).filter(|n| !n.is_empty() && *look != Looks::Nothing);
        pictures.push(name.and_then(|name| {
            let name = [name.as_slice(), b".dds"].concat();
            let path = files.find(&[c"$game_textures$", c"$level$"], &name)?;
            small(&files.open(&path)?, PICTURE)
        }));
    }
    Some((found, pictures))
}

// ---- what moves ----

/// What has bones and throws a shadow, or without the sun what is seen of it
unsafe fn things(meshes: &mut HashMap<usize, (Weak<Part>, Arc<Mesh>)>, sun: bool) -> (Vec<Moving>, Vec<Bone>) {
    let scene = if sun { maps::things_for_rays() } else { parts().scene };
    let (mut moving, mut bones) = (Vec::new(), Vec::new());
    let mut bodies: HashMap<usize, [u32; 2]> = HashMap::new();
    let mut seen = std::collections::HashSet::new();
    meshes.retain(|_, (part, _)| part.strong_count() > 0);
    Scene::each_thing(scene, |object, visual, place| {
        if !place.is_null() && seen.insert((visual as usize, place as usize)) {
            if let Some(mut one) = thing(meshes, &mut bodies, &mut bones, visual, &*place) {
                one.is_player = !object.is_null() && (parts().number_of)(object) == 1;
                moving.push(one);
            }
        }
    });
    (moving, bones)
}
unsafe fn thing(
    meshes: &mut HashMap<usize, (Weak<Part>, Arc<Mesh>)>,
    bodies: &mut HashMap<usize, [u32; 2]>,
    bones: &mut Vec<Bone>,
    visual: VisualPtr,
    place: &Matrix,
) -> Option<Moving> {
    let v = &*visual;
    let part = v.part()?;
    let body = (*v.whole).bones.as_ref()?;
    let _held = body.hold();
    let (first, count) = (body.instances(), body.count());
    if first.is_null() || count == 0 {
        return None;
    }
    let range = v.finest_of_skin();
    let key = Arc::as_ptr(part) as usize;
    let mesh = match meshes.get(&key).filter(|(of, _)| core::ptr::eq(of.as_ptr(), Arc::as_ptr(part))) {
        Some((_, mesh)) => mesh.clone(),
        None => {
            let mesh = Arc::new(part.for_rays(range));
            meshes.insert(key, (Arc::downgrade(part), mesh.clone()));
            mesh
        }
    };
    if mesh.indices.is_empty() {
        return None;
    }
    if part.way == ONE_BONE {
        let bone = part.way_bones as usize;
        if bone >= count {
            return None;
        }
        return Some(Moving { mesh, transform: columns(&place.mul_43((*first.add(bone)).render())), bones: None, is_player: false });
    }
    let of_body = *bodies.entry((&raw const *body) as usize).or_insert_with(|| {
        let start = bones.len() as u32;
        bones.extend((0..count).map(|i| {
            let m = (*first.add(i)).render();
            [m.i, m.j, m.k, m.c].map(|v| [v.x, v.y, v.z])
        }));
        [start, count as u32]
    });
    if mesh.bones as usize > count {
        return None;
    }
    Some(Moving { mesh, transform: columns(place), bones: Some(of_body), is_player: false })
}
