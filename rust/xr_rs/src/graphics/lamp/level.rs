//! The lamps of a level and the sun, was `CLight_DB`.

use super::*;
use crate::core_code::stream::Reader;
use crate::file_system::game;
use crate::graphics::light::LevelLight;

/// `XrRsSun`: the sun as the picture has it, `sun_adapted`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sun {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    alpha: f32,
}
const _: () = assert!(size_of::<Sun>() == 40);
impl Sun {
    pub(crate) fn color(&self) -> crate::math::Color {
        crate::math::Color::new(self.color.x, self.color.y, self.color.z, self.alpha)
    }
}

struct Level {
    lamps: Vec<Handle>,
    /// Only where there is a level
    sun: Option<Sun>,
}
struct Main(core::cell::UnsafeCell<Level>);
// SAFETY: written by the thread that draws, as in C++. Others only read the sun, whose place does not change.
unsafe impl Sync for Main {}
static LEVEL: Main = Main(core::cell::UnsafeCell::new(Level { lamps: Vec::new(), sun: None }));

/// The chunk of `build.lights` with the light of the sky
const SKY: u32 = 1;

unsafe fn make(from: &LevelLight, sky: bool) -> Handle {
    let l = (host().make)();
    (*l).fixed = true;
    (*l).light.kind = from.kind;
    // The light of the sky is never drawn.
    (*l).shadow = true;
    if !sky {
        Lamp::give_shadow(l, true);
    }
    Lamp::move_to(l, from.position, EPS);
    Lamp::turn(l, from.direction, from.right, EPS);
    Lamp::reach(l, from.range);
    ((*l).color, (*l).alpha) = (from.color, from.alpha);
    Lamp::activate(l, true);
    if sky {
        ((*l).attenuation, (*l).falloff) = (from.attenuation, from.falloff);
        Lamp::is_of_sky(l);
    }
    (*l).owner
}

/// The chunk `fsL_LIGHT_DYNAMIC` of the level. False if it has no sun.
///
/// # Safety
/// The chunk has `length` bytes. `host` is what `xr_rs_lamp_new` gets.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamps_load(host: &'static Host, chunk: *const u8, length: u32) -> bool {
    HOST.store((host as *const Host).cast_mut(), Ordering::Relaxed);
    let level = LEVEL.0.get();
    (*level).sun = None;
    let chunk = if length == 0 { &[] } else { core::slice::from_raw_parts(chunk, length as usize) };
    for from in LevelLight::all(chunk, false) {
        if from.kind == Kind::Direct {
            // Where it stands and its color come with each picture.
            (*level).sun = Some(Sun { position: Vec3::new(0.0, -1000.0, 0.0), direction: from.direction.normalize(), color: Vec3::splat(1.0), alpha: 1.0 });
        } else {
            let lamp = make(&from, false);
            (*level).lamps.push(lamp);
        }
    }
    let files = game::files();
    let file = files.exists(Some(c"$level$"), b"build.lights").then(|| files.open(&files.path_in(c"$level$", b"build.lights"))).flatten();
    if let Some(file) = file {
        let chunk = Reader::new(&file).and_then(|mut file| file.open_chunk(SKY)).ok().flatten();
        for from in chunk.iter().flat_map(|chunk| LevelLight::all(chunk.data(), true)).filter(|from| from.kind == Kind::Point) {
            let lamp = make(&from, true);
            (*level).lamps.push(lamp);
        }
    }
    (*level).sun.is_some()
}
/// # Safety
/// Nobody uses the lamps of the level any more.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_lamps_unload() {
    let level = LEVEL.0.get();
    for lamp in core::mem::take(&mut (*level).lamps) {
        (host().free)(lamp);
    }
    (*level).sun = None;
}

/// `CLight_DB::Update`: where the sun of the weather is, seen from the camera. `fixed`: its shadows are those of the level, so it stands
/// higher.
///
/// # Safety
/// The thread that draws calls it.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_sun_update(direction: &Vec3, color: &Vec3, fixed: bool) {
    let Some(sun) = &mut (*LEVEL.0.get()).sun else { return };
    let at = light::sun(*direction, (*host().numbers).position);
    let mut stand = |position: Vec3, direction: Vec3| {
        sun.direction = direction.normalize();
        if !sun.position.similar(position, EPS) {
            sun.position = position;
        }
    };
    stand(at.steep_position, at.steep_dir);
    if !fixed {
        stand(at.position, at.dir);
    }
    let [r, g, b] = ps_r2_sun_lumscale_color.get();
    let scale = ps_r2_sun_lumscale.get();
    sun.color = Vec3::new(color.x * scale * r, color.y * scale * g, color.z * scale * b);
    sun.alpha = 1.0;
}
/// Where the sun shines to, zero without one
pub fn sun_direction() -> Vec3 {
    // SAFETY: as below
    unsafe { (*LEVEL.0.get()).sun.as_ref().map_or(Vec3::ZERO, |sun| sun.direction) }
}
/// Null without a level
#[no_mangle]
pub extern "C" fn xr_rs_sun() -> *const Sun {
    // SAFETY: it stays where it is, and what is read may be of the picture before, as in C++.
    unsafe { (*LEVEL.0.get()).sun.as_ref().map_or(core::ptr::null(), |sun| sun) }
}
