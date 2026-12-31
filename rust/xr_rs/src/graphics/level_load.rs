//! Loading what is drawn of a level, and unloading it again: which part comes when, the shaders of the file `level`, the geometry of
//! `level.geom` and `level.geomx`, and where there are volumes of fog. The geometry has nothing to do with the rest and is read by
//! threads of its own meanwhile. Models find what they are made of here, by its number; they are in `model/load.rs`.
//!
//! X-Ray had this in `r4_loader.cpp` of its renderer. Its side is `src/Layers/xrRenderPC_R4/xr_rs_drawn_level.h`.

use super::engine::engine;
use super::level_geometry::Geometry;
use super::hom::xr_rs_hom_unload_level;
use super::lamp::level::xr_rs_lamps_unload;
use super::sector::xr_rs_rooms_unload;
use super::renderer;
use super::library::{xr_rs_shaders_dump, xr_rs_shaders_unpin, xr_rs_textures_drop_necessary};
use super::model::load::{load_level, unload_level};
use super::model_pool::xr_rs_pool_clear;
use super::settings::{self, flags};
use super::shaders::Shader;
use super::shared::Held;
use super::texture_upkeep::xr_rs_textures_of_level;
use crate::core_code::stream::{Error, Reader};
use crate::file_system::game;
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Chunks of the file `level`, `fsL_`
const SHADERS: u32 = 2;
const VISUALS: u32 = 3;
/// `level.fog_vol`
const FOG_VERSION: u16 = 3;
/// `Fmatrix`
const MATRIX: u32 = 64;

/// `XrRsDrawnLevelStep`: what C++ does, as its objects are there
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Step {
    /// The loading screen is there from here to `End`, and goes on with each `Title`.
    Begin,
    Title,
    End,
    Rooms,
    Occluders,
    Lights,
}

/// `XrRsDrawnLevelHost`
#[repr(C)]
pub struct Host {
    pub(crate) step: unsafe extern "C-unwind" fn(what: Step),
    /// Makes a volume of fog and puts it into the room it is in. `place` and each of `obstacles` are an `Fmatrix`.
    /// Null in the game: Rust does it.
    pub(crate) fog: Option<unsafe extern "C-unwind" fn(profile: *const c_char, place: *const u8, obstacles: *const u8, count: u32)>,
    /// `xr_rs_shader_get`
    pub(crate) shader: unsafe extern "C-unwind" fn(name: *const c_char, textures: *const c_char) -> *mut Shader,
}

/// What is loaded
struct Level {
    /// The second one has positions only.
    geometry: [Option<Box<Geometry>>; 2],
    /// The first one of a level is none.
    shaders: Vec<Held<Shader>>,
}
// SAFETY: a shader is made and freed by the thread that loads, and only read meanwhile.
unsafe impl Send for Level {}
unsafe impl Sync for Level {}

static LEVEL: RwLock<Level> = RwLock::new(Level { geometry: [None, None], shaders: Vec::new() });
/// Never while C++ is called: it asks for what is there.
fn level() -> RwLockReadGuard<'static, Level> {
    LEVEL.read().unwrap_or_else(PoisonError::into_inner)
}
fn change() -> RwLockWriteGuard<'static, Level> {
    LEVEL.write().unwrap_or_else(PoisonError::into_inner)
}


/// The names of a shader and of its textures for each number. An empty text is none.
fn shader_names(level: &mut Reader) -> Result<Option<Vec<Option<[CString; 2]>>>, Error> {
    let Some(chunk) = level.open_chunk(SHADERS)? else { return Ok(None) };
    let mut from = chunk.reader();
    let text = |t: &[u8]| CString::new(t).unwrap_or_default();
    let mut all = Vec::new();
    for _ in 0..from.r_u32()? {
        let both = from.r_string_z()?;
        // Without a "/" the C++ crashed.
        let split = both.iter().position(|&c| c == b'/').unwrap_or(both.len());
        all.push((!both.is_empty()).then(|| [text(&both[..split]), text(both.get(split + 1..).unwrap_or_default())]));
    }
    Ok(Some(all))
}

struct Fog<'a> {
    profile: CString,
    place: &'a [u8],
    obstacles: &'a [u8],
}
fn fog_volumes(file: &[u8]) -> Result<Vec<Fog<'_>>, Error> {
    let mut from = Reader::new(file)?;
    if from.r_u16()? != FOG_VERSION {
        return Ok(Vec::new());
    }
    (0..from.r_u32()?)
        .map(|_| {
            let profile = CString::new(from.r_string()?).unwrap_or_default();
            let place = from.r(MATRIX as i32)?;
            let bytes = from.r_u32()?.checked_mul(MATRIX).and_then(|n| i32::try_from(n).ok()).ok_or(Error::OutOfBounds)?;
            Ok(Fog { profile, place, obstacles: from.r(bytes)? })
        })
        .collect()
}

/// Reads one of the two files with geometry.
fn load_geometry(name: &'static CStr) -> Option<Box<Geometry>> {
    let shown = name.to_string_lossy();
    let files = game::files();
    let Some(file) = files.open(&files.path_in(c"$level$", name.to_bytes())) else {
        engine().stop(format!("The level has no {shown}"));
        return None;
    };
    let geometry = Geometry::load(&file, engine().device(), |line| engine().say(line));
    if geometry.is_none() {
        engine().stop(format!("Could not load geometry. File corrupted. ({shown})"));
    }
    geometry
}

/// # Safety
/// The host does what it says, and there is no level.
unsafe fn load(host: &Host, file: &[u8]) -> Result<(), Error> {
    let step = |what| (host.step)(what);
    let options = engine().options();
    let mut file = Reader::new(file)?;

    step(Step::Begin);
    let geometry = std::thread::scope(|scope| -> Result<_, Error> {
        let reading = [c"level.geom", c"level.geomx"].map(|name| scope.spawn(move || load_geometry(name)));
        step(Step::Title);
        {
            let Some(names) = shader_names(&mut file)? else {
                engine().stop("Level doesn't builded correctly.");
                return Ok([None, None]);
            };
            let made = |[name, textures]: &[CString; 2]| Held::over((host.shader)(name.as_ptr(), textures.as_ptr()));
            let shaders = names.iter().map(|names| names.as_ref().map(made).unwrap_or_default()).collect();
            change().shaders = shaders;
        }
        renderer::marks::begin();
        step(Step::Title);
        Ok(reading.map(|r| r.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))))
    })?;
    change().geometry = geometry;

    step(Step::Title);
    {
        if let Some(models) = file.open_chunk(VISUALS)? {
            load_level(models.data());
        }
    }
    step(Step::Title);
    {
        renderer::load_grass();
    }
    if options.has_terrain_shader() {
        renderer::new_ground();
    }
    renderer::ground_shaders();

    step(Step::Title);
    {
        step(Step::Rooms);
        if options.volumetricfog {
            load_fog(host)?;
        }
        step(Step::Occluders);
    }
    {
        step(Step::Lights);
    }
    step(Step::End);
    Ok(())
}
unsafe fn load_fog(host: &Host) -> Result<(), Error> {
    let files = game::files();
    if !files.exists(Some(c"$level$"), b"level.fog_vol") {
        return Ok(());
    }
    let Some(file) = files.open(&files.path_in(c"$level$", b"level.fog_vol")) else { return Ok(()) };
    for fog in fog_volumes(&file)? {
        let (place, obstacles, count) = (fog.place.as_ptr(), fog.obstacles.as_ptr(), fog.obstacles.len() as u32 / MATRIX);
        match host.fog {
            Some(watched) => watched(fog.profile.as_ptr(), place, obstacles, count),
            None => super::fog::game::load(&fog.profile, place.cast(), obstacles.cast(), count),
        }
    }
    Ok(())
}

/// What `each` says of the shaders of the level, in the order of their numbers
pub(super) unsafe fn shaders_now<T>(each: impl Fn(Option<&Shader>) -> T) -> Vec<T> {
    level().shaders.iter().map(|s| each(s.at().as_ref())).collect()
}
/// The names of the pictures of the same shaders, without an ending. Empty: it has none
pub(super) fn pictures_of(file: &[u8]) -> Vec<Vec<u8>> {
    let names = Reader::new(file).and_then(|mut file| shader_names(&mut file));
    let first = |textures: &CString| textures.as_bytes().split(|&c| c == b',').next().unwrap_or_default().to_vec();
    names.ok().flatten().unwrap_or_default().iter().map(|n| n.as_ref().map_or(Vec::new(), |[_, textures]| first(textures))).collect()
}

// ---- C interface, only for rigs: xr_rs_drawn_level.h of oracle/common/last_layers.sh ----

/// `file`: `level`, which stays open meanwhile
/// # Safety
/// The host does what it says, and there is no level.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_drawn_level_load(host: &Host, file: *const u8, size: u32) {
    if load(host, core::slice::from_raw_parts(file, size as usize)).is_err() {
        engine().stop("Could not load the level. File corrupted.");
    }
}
/// `is_device_ready`: the graphics card stays, so textures can be unloaded one by one.
/// # Safety
/// The host does what it says, and nobody draws.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_drawn_level_unload(is_device_ready: bool) {
    renderer::level_goes();
    xr_rs_hom_unload_level();
    renderer::unload_grass();
    xr_rs_rooms_unload();
    xr_rs_lamps_unload();
    unload_level();
    let geometry = core::mem::take(&mut change().geometry);
    drop(geometry);
    renderer::marks::end();
    let shaders = core::mem::take(&mut change().shaders);
    drop(shaders);
    xr_rs_shaders_unpin();

    let wanted = settings::psDeviceFlags2.get();
    let everything = wanted & flags::rsClearAllResources != 0;
    if everything || wanted & flags::rsClearModels != 0 {
        xr_rs_pool_clear(true);
        if everything {
            if is_device_ready {
                xr_rs_textures_of_level();
            }
            xr_rs_textures_drop_necessary();
        }
        xr_rs_shaders_dump(true);
    }
}

/// Not counted for the caller. Null for the first one
#[no_mangle]
pub extern "C-unwind" fn xr_rs_drawn_level_shader(number: u32) -> *mut Shader {
    let shader = level().shaders.get(number as usize).map(Held::at);
    shader.unwrap_or_else(|| {
        engine().stop(format!("The level is damaged: it has no shader {number}"));
        null_mut()
    })
}
/// The second one has positions only. It stays until the level goes. Null: none is loaded
#[no_mangle]
pub extern "C" fn xr_rs_drawn_level_geometry(only_positions: bool) -> *const Geometry {
    level().geometry[usize::from(only_positions)].as_deref().map_or(null(), |g| g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_file() {
        let mut file = 3u16.to_le_bytes().to_vec();
        file.extend(2u32.to_le_bytes());
        for (name, count) in [("a.ltx\r\n", 2u32), ("b.ltx\r\n", 0)] {
            file.extend(name.as_bytes());
            file.extend([count as u8 + 1; 64]);
            file.extend(count.to_le_bytes());
            file.extend(vec![9; 64 * count as usize]);
        }
        let all = fog_volumes(&file).unwrap();
        assert_eq!(all.iter().map(|f| (f.profile.to_bytes(), f.place[0], f.obstacles.len())).collect::<Vec<_>>(), [(&b"a.ltx"[..], 3, 128), (b"b.ltx", 1, 0)]);
        file[0] = 2;
        assert!(fog_volumes(&file).unwrap().is_empty());
        file[0] = 3;
        file.pop();
        assert!(fog_volumes(&file).is_err());
    }
}
