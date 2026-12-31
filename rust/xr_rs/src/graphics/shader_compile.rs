//! From the text of a shader to its machine code: what the text is compiled with for the settings of now, where the
//! result is kept on disk, whether the one there still is good, and otherwise compiling it.
//!
//! X-Ray had this in `CRender::shader_compile` (`r4.cpp`).
//!
//! The name of the file in the cache says which settings it was compiled with, a character or more for each. It must
//! stay as it was, or everybody's shaders would be compiled again.

use super::engine::{engine, Job};
use super::options::Options;
use super::settings::{self, flags};
use super::shader_code::{xr_rs_code_create, ALL_SHADERS, FOLDER};
use crate::crc::checksum;
use crate::file_system::game::{self, GameFile};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::slice;
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

/// `HRESULT`
type Answer = i32;
const FAIL: Answer = 0x8000_4005_u32 as i32; // E_FAIL
/// `D3D_FEATURE_LEVEL_11_0` and `_11_1`
const LEVELS_11: [u32; 2] = [0xB000, 0xB100];

/// `D3D10_SHADER_PACK_MATRIX_ROW_MAJOR`
const ROWS_FIRST: u32 = 8;

/// What the code of all shaders depends on. Switches are 0 or 1 unless it says otherwise.
struct Settings {
    shadow_map: u32,
    filter_fp16: u32,
    blend_fp16: u32,
    hw_shadow_map: u32,
    hw_shadow_map_pcf: u32,
    fetch4: u32,
    jitter: u32,
    branching: u32,
    vertex_textures: u32,
    translucent_shadows: u32,
    motion_blur: u32,
    sun_filter: u32,
    static_sun: u32,
    skin_color: u32,
    ssao_blur: u32,
    ssao_hdao: u32,
    ssao_hbao: u32,
    ssao_half_data: u32,
    hbao_vectorized: u32,
    msaa: u32,
    /// How many bones a vertex has at most, less than 0: none move
    skinning: i32,
    /// Without it the next seven do not count
    advanced: u32,
    soft_water: u32,
    soft_particles: u32,
    dof: u32,
    sun_shafts_mode: u32,
    sun_shafts: u32,
    ssao: u32,
    sun_quality: u32,
    steep_parallax: u32,
    reflections: u32,
    smaa: u32,
    /// Who made the graphics card
    vendor: u32,
    sm_4_1: u32,
    feature_level: u32,
    minmax_shadow_map: u32,
    rain: f32,
    grass: f32,
    ssr: i32,
    water: [f32; 2],
    il: i32,
    ao: i32,
    pom_refine: i32,
    terrain_pom_refine: i32,
    /// Of the sun and of lamps
    sss: [f32; 2],
    msaa_samples: u32,
    msaa_opt: u32,
    msaa_alpha_test: u32,
    shader_bus: i32,
}

impl Settings {
    #[rustfmt::skip]
    fn now(o: &Options, [vendor, feature_level]: [u32; 2], skinning: i32, shader_bus: i32) -> Self {
        let drawing = settings::ps_r2_ls_flags.get();
        let anomaly = settings::ps_r2_anomaly_flags.get();
        let flag = |flags: u32, flag: u32| (flags & flag != 0) as u32;
        let [water_ssr, water_parallax, _] = settings::ps_ssfx_water_quality.get();
        let [sun_sss, lamp_sss, ..] = settings::ps_ssfx_sss_quality.get();
        Settings {
            shadow_map: o.smapsize,
            // Every card with Direct3D 11 can do these.
            filter_fp16: 1, blend_fp16: 1, hw_shadow_map: 1, hw_shadow_map_pcf: 1, branching: 1, vertex_textures: 1,
            fetch4: 0,
            sun_filter: 0,
            jitter: o.sjitter.into(),
            translucent_shadows: o.translucent_shadows.into(),
            motion_blur: flag(anomaly, flags::R2_AN_FLAG_MBLUR),
            static_sun: o.sunstatic.into(),
            skin_color: o.forceskinw.into(),
            ssao_blur: o.ssao_blur_on.into(),
            ssao_hdao: o.ssao_hdao.into(),
            ssao_hbao: o.ssao_hbao.into(),
            ssao_half_data: o.ssao_half_data.into(),
            hbao_vectorized: o.hbao_vectorized.into(),
            msaa: o.dx10_msaa.into(),
            skinning,
            advanced: o.advancedpp.into(),
            soft_water: flag(drawing, flags::R2FLAG_SOFT_WATER),
            soft_particles: flag(drawing, flags::R2FLAG_SOFT_PARTICLES),
            dof: flag(drawing, flags::R2FLAG_DOF),
            sun_shafts_mode: settings::ps_sunshafts_mode.get(),
            sun_shafts: settings::ps_r_sun_shafts.get(),
            ssao: settings::ps_r_ssao.get(),
            sun_quality: settings::ps_r_sun_quality.get(),
            steep_parallax: flag(drawing, flags::R2FLAG_STEEP_PARALLAX),
            reflections: flag(anomaly, flags::R2_AN_FLAG_WATER_REFLECTIONS),
            smaa: settings::ps_smaa_quality.get(),
            vendor,
            sm_4_1: o.dx10_sm4_1.into(),
            feature_level,
            minmax_shadow_map: o.dx10_minmax_sm,
            rain: settings::ps_ssfx_rain_1.get()[3],
            grass: settings::ps_ssfx_grass_interactive.get()[1],
            ssr: settings::ps_ssfx_ssr_quality.get(),
            water: [water_ssr, water_parallax],
            il: settings::ps_ssfx_il_quality.get(),
            ao: settings::ps_ssfx_ao_quality.get(),
            pom_refine: settings::ps_ssfx_pom_refine.get(),
            terrain_pom_refine: settings::ps_ssfx_terrain_pom_refine.get(),
            sss: [sun_sss, lamp_sss],
            msaa_samples: o.dx10_msaa_samples,
            msaa_opt: o.dx10_msaa_opt.into(),
            msaa_alpha_test: o.dx10_msaa_alphatest,
            shader_bus,
        }
    }
}

/// `D3D_SHADER_MACRO`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Macro {
    name: *const c_char,
    value: *const c_char,
}

impl Macro {
    /// Defined as 1
    pub(super) fn one(name: &'static CStr) -> Self {
        Macro { name: name.as_ptr(), value: c"1".as_ptr() }
    }
}

/// What a text is compiled with
#[derive(Default)]
struct Plan {
    /// The name of the file in the cache
    key: Vec<u8>,
    defines: Vec<(&'static CStr, CString)>,
}

impl Plan {
    fn define(&mut self, name: &'static CStr, value: impl ToString) {
        // A number has no zero in it
        self.defines.push((name, CString::new(value.to_string()).unwrap_or_default()));
    }
    fn digit(&mut self, v: u32) {
        self.key.push(b'0'.wrapping_add(v as u8));
    }
    /// Defined as 1 or not at all
    fn switch(&mut self, name: &'static CStr, on: u32) {
        if on != 0 {
            self.define(name, 1);
        }
        self.digit(on);
    }
    /// Defined as what it is unless that is 0. Only its last character would be right in the key if it were above 9.
    fn level(&mut self, name: &'static CStr, is_used: bool, v: u32) {
        if is_used {
            self.define(name, v as i32);
        }
        self.digit(if is_used { v } else { 0 });
    }
    fn number(&mut self, name: &'static CStr, v: i32) {
        self.define(name, v);
        self.key.extend_from_slice(v.to_string().as_bytes());
    }
    /// Number from settings that are fractions. Not defined below or at 0.
    fn quality(&mut self, name: &'static CStr, v: f32) {
        if v > 0.0 {
            self.number(name, byte(v));
        } else {
            self.digit(0);
        }
    }

    #[rustfmt::skip]
    fn new(s: &Settings) -> Self {
        let mut p = Self::default();
        let size = format!("{:04}", s.shadow_map);
        p.key.extend_from_slice(&size.as_bytes()[..4]); // of a larger one too
        p.define(c"SMAP_size", size);
        p.switch(c"FP16_FILTER", s.filter_fp16);
        p.switch(c"FP16_BLEND", s.blend_fp16);
        p.switch(c"USE_HWSMAP", s.hw_shadow_map);
        p.switch(c"USE_HWSMAP_PCF", s.hw_shadow_map_pcf);
        p.switch(c"USE_FETCH4", s.fetch4);
        p.switch(c"USE_SJITTER", s.jitter);
        p.switch(c"USE_BRANCHING", s.branching);
        p.switch(c"USE_VTF", s.vertex_textures);
        p.switch(c"USE_TSHADOWS", s.translucent_shadows);
        p.switch(c"USE_MBLUR", s.motion_blur);
        p.switch(c"USE_SUNFILTER", s.sun_filter);
        p.switch(c"USE_R2_STATIC_SUN", s.static_sun);
        p.define(c"USE_DX11", 1);
        p.switch(c"SKIN_COLOR", s.skin_color);
        p.switch(c"USE_SSAO_BLUR", s.ssao_blur);
        if s.ssao_hdao != 0 {
            p.define(c"HDAO", 1);
            p.key.extend_from_slice(b"100");
        } else {
            p.digit(0);
            p.digit(s.ssao_hbao);
            p.digit(s.ssao_half_data);
            if s.ssao_hbao != 0 {
                p.define(c"SSAO_OPT_DATA", if s.ssao_half_data != 0 { 2 } else { 1 });
                if s.hbao_vectorized != 0 {
                    p.define(c"VECTORIZED_CODE", 1);
                }
                p.define(c"USE_HBAO", 1);
            }
        }
        if s.msaa != 0 {
            p.define(c"ISAMPLE", 0);
        }
        p.digit(0);

        p.switch(c"SKIN_NONE", (s.skinning < 0) as u32);
        for (bones, name) in [c"SKIN_0", c"SKIN_1", c"SKIN_2", c"SKIN_3", c"SKIN_4"].into_iter().enumerate() {
            p.switch(name, (s.skinning == bones as i32) as u32);
        }
        let advanced = |on: u32| (s.advanced != 0 && on != 0) as u32;
        p.switch(c"USE_SOFT_WATER", advanced(s.soft_water));
        p.switch(c"USE_SOFT_PARTICLES", advanced(s.soft_particles));
        p.switch(c"USE_DOF", advanced(s.dof));
        p.level(c"SUN_SHAFTS_QUALITY", advanced(s.sun_shafts_mode) != 0, s.sun_shafts);
        p.level(c"SSAO_QUALITY", advanced(s.ssao) != 0, s.ssao);
        p.level(c"SUN_QUALITY", advanced(s.sun_quality) != 0, s.sun_quality);
        p.switch(c"ALLOW_STEEPPARALLAX", advanced(s.steep_parallax));
        p.switch(c"USE_REFLECTIONS", s.reflections);
        p.level(c"SMAA_QUALITY", s.smaa != 0, s.smaa);
        match s.vendor { // not in the key
            0x1002 => p.define(c"INT_RENDER_AMD", 1),
            0x10DE => p.define(c"INT_RENDER_NVIDIA", 1),
            _ => {}
        }
        p.switch(c"SM_4_1", s.sm_4_1);
        p.switch(c"SM_5", (s.feature_level >= LEVELS_11[0]) as u32);
        p.switch(c"USE_MINMAX_SM", (s.minmax_shadow_map != 0) as u32);
        p.quality(c"SSFX_RAIN_QUALITY", s.rain);
        p.quality(c"SSFX_INT_GRASS", s.grass);
        p.number(c"SSFX_SSR_QUALITY", s.ssr.clamp(0, 5));
        p.number(c"SSFX_WATER_QUALITY", byte(between(s.water[0], 4.0)));
        p.number(c"SSFX_WATER_PARALLAX", byte(between(s.water[1], 3.0)));
        p.number(c"SSFX_IL_QUALITY", s.il.clamp(0, 64));
        p.number(c"SSFX_AO_QUALITY", s.ao.clamp(2, 8));
        p.number(c"SSFX_POM_REFINE", s.pom_refine.clamp(0, 1));
        p.number(c"SSFX_TERRA_POM_REFINE", s.terrain_pom_refine.clamp(0, 1));
        p.number(c"SSFX_SSS_DIR_QUALITY", (s.sss[0] as i32).clamp(1, 24));
        p.number(c"SSFX_SSS_OMNI_QUALITY", (s.sss[1] as i32).clamp(1, 12));
        p.switch(c"SSFX_MODEXE", 1);
        if s.msaa != 0 {
            p.switch(c"USE_MSAA", 1);
            p.define(c"MSAA_SAMPLES", (b'0' + s.msaa_samples as u8) as char);
            p.digit(s.msaa_samples);
            p.switch(c"MSAA_OPTIMIZATION", s.msaa_opt);
            p.switch(c"MSAA_ALPHATEST_DX10_0_ATOC", (s.msaa_alpha_test == 1) as u32);
            p.switch(c"MSAA_ALPHATEST_DX10_1_ATOC", (s.msaa_alpha_test == 3) as u32);
            p.switch(c"MSAA_ALPHATEST_DX10_1", (s.msaa_alpha_test == 2) as u32);
        } else {
            p.key.extend_from_slice(b"000000");
        }
        p.number(c"SHADER_BUS", s.shader_bus);
        p
    }

    /// For the compiler: `more` first, and an empty one at the end
    fn macros(&self, more: &[Macro]) -> Vec<Macro> {
        let own = self.defines.iter().map(|(name, value)| Macro { name: name.as_ptr(), value: value.as_ptr() });
        more.iter().copied().chain(own).chain([Macro { name: null(), value: null() }]).collect()
    }
}

/// `u8(v)`
fn byte(v: f32) -> i32 {
    v as i32 as u8 as i32
}
/// `min(max(v, 0), most)`
fn between(v: f32, most: f32) -> f32 {
    let v = if v < 0.0 { 0.0 } else { v };
    if most < v { most } else { v }
}

/// Whether a file that came with the game fits: `_` in its name fits any setting. None if it is no name of this
/// version of the game.
fn fits(key: &[u8], name: &[u8]) -> Option<bool> {
    (key.len() == name.len()).then(|| key.iter().zip(name).all(|(k, n)| k == n || *n == b'_'))
}

/// `XrRsShaderHost`: what the engine does
#[repr(C)]
pub struct Host {
    /// Writes a file of two parts
    pub(crate) write: unsafe extern "C-unwind" fn(name: *const c_char, head: *const u32, heads: u32, code: *const u8, size: u32),
    /// Of the text with all it includes
    pub(crate) source_checksum: unsafe extern "C-unwind" fn(text: *const u8, size: u32) -> u32,
    /// `D3DCompile`. Gives what it made and what it has to say, both `ID3DBlob` or null.
    pub(crate) compile: unsafe extern "C-unwind" fn(job: &Job, flags: u32, defines: *const Macro, include: *const Includer, target: *const c_char, code: *mut Blob, errors: *mut Blob) -> Answer,
    /// Of the shader bus
    pub(crate) bus_version: unsafe extern "C" fn() -> i32,
}

/// `ID3DBlob`
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Blob(*mut *const BlobFunctions);
#[repr(C)]
struct BlobFunctions {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(Blob) -> u32,
    pointer: unsafe extern "system" fn(Blob) -> *const u8,
    size: unsafe extern "system" fn(Blob) -> usize,
}
/// Lets go of it at the end
pub(super) struct Owned(pub(super) Blob);
impl Owned {
    pub(super) const NONE: Self = Self(Blob(null_mut()));
    pub(super) fn is_some(&self) -> bool {
        !self.0.0.is_null()
    }
    unsafe fn pointer(&self) -> *const u8 {
        ((**self.0.0).pointer)(self.0)
    }
    pub(super) unsafe fn bytes(&self) -> &[u8] {
        let size = ((**self.0.0).size)(self.0);
        if size == 0 { &[] } else { slice::from_raw_parts(self.pointer(), size) }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        if self.is_some() {
            // SAFETY: the compiler made it, and nobody else has it
            unsafe { ((**self.0.0).release)(self.0) };
        }
    }
}

/// `ID3DInclude`: opens the files that a text includes, for the compiler
#[repr(C)]
pub struct Includer {
    functions: *const IncludeFunctions,
}
#[repr(C)]
struct IncludeFunctions {
    open: unsafe extern "system" fn(*const Includer, u32, *const c_char, *const c_void, *mut *const c_void, *mut u32) -> Answer,
    close: unsafe extern "system" fn(*const Includer, *const c_void) -> Answer,
}
static INCLUDE: IncludeFunctions = IncludeFunctions { open: open_include, close: close_include };

/// Before the text that the compiler gets: how many bytes there are, for giving them back
const HEAD: usize = 16;

unsafe extern "system" fn open_include(_this: *const Includer, _kind: u32, name: *const c_char, _parent: *const c_void, data: *mut *const c_void, size: *mut u32) -> Answer {
    let name = CStr::from_ptr(name).to_bytes();
    // In the folder of this renderer, or in that for all
    let Some(file) = shader_file(&[FOLDER, name].concat()).or_else(|| shader_file(name)) else { return FAIL };
    let mut text = Vec::with_capacity(HEAD + file.len() + 1);
    text.resize(HEAD, 0);
    text.extend_from_slice(&file);
    text.push(0);
    let len = text.len();
    text[..8].copy_from_slice(&len.to_le_bytes());
    *size = file.len() as u32;
    *data = Box::into_raw(text.into_boxed_slice()).cast::<u8>().add(HEAD).cast();
    0
}
unsafe extern "system" fn close_include(_this: *const Includer, data: *const c_void) -> Answer {
    if !data.is_null() {
        let start = data.cast::<u8>().sub(HEAD).cast_mut();
        let len = start.cast::<usize>().read_unaligned();
        drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(start, len)));
    }
    0
}

fn shader_file(name: &[u8]) -> Option<GameFile> {
    let files = game::files();
    files.open(&files.path_in(ALL_SHADERS, name))
}

/// The function it starts with. Old shaders have one for a version of the language of DirectX 9: the last one here counts.
fn entry(kind: u8, text: &[u8]) -> &'static CStr {
    const OLD: [(u8, &CStr); 7] = [
        (b'v', c"main_vs_1_1"),
        (b'v', c"main_vs_2_0"),
        (b'p', c"main_ps_1_1"),
        (b'p', c"main_ps_1_2"),
        (b'p', c"main_ps_1_3"),
        (b'p', c"main_ps_1_4"),
        (b'p', c"main_ps_2_0"),
    ];
    let text = text.split(|&c| c == 0).next().unwrap_or(text);
    let has = |name: &CStr| text.windows(name.count_bytes()).any(|w| w == name.to_bytes());
    // Most have none, so the text is searched once for what they have in common
    if !text.windows(5).any(|w| w == b"main_") {
        return c"main";
    }
    OLD.iter().rev().find(|(of, name)| *of == kind && has(name)).map_or(c"main", |&(_, name)| name)
}
/// The kind of shader and the version of its language
unsafe fn target(job: &Job, level: u32) -> CString {
    let asked = CStr::from_ptr(job.target);
    let kind = asked.to_bytes().first().copied().unwrap_or(0);
    if CStr::from_ptr(job.entry) == c"main" && matches!(kind, b'v' | b'p' | b'g' | b'c') && LEVELS_11.contains(&level) {
        return CString::new([&[kind], &b"s_5_0"[..]].concat()).unwrap_or_default();
    }
    asked.to_owned()
}

/// Where the machine code is, or is to be: the full name, and whether the game made it itself
unsafe fn place(job: &Job, key: &[u8], target: &CStr) -> (Vec<u8>, bool) {
    let shader = CStr::from_ptr(job.name).to_bytes();
    let kind = &target.to_bytes()[..target.to_bytes().len().min(2)];
    let files = game::files();
    // Unless only the cache that the game makes is wanted
    if settings::psDeviceFlags2.get() & flags::rsPrecompiledShaders == 0 {
        // What came with the game
        let folder = files.path_in(ALL_SHADERS, &[&b"r3\\objects\\r4\\"[..], shader, b".", kind].concat());
        let folder = [&folder, &b"\\"[..]].concat();
        for name in files.list(&folder, b"*") {
            if name.contains(&b'\\') {
                continue; // in a folder below
            }
            match fits(key, &name) {
                Some(true) => return ([folder, name].concat(), false),
                Some(false) => {}
                None => {
                    let [shader, name, key] = [shader, &name, key].map(String::from_utf8_lossy);
                    engine().stop(format!("bad cache for shader {shader}, [{name}], [{key}]"));
                }
            }
        }
    }
    (files.path_in(c"$app_data_root$", &[&b"shaders_cache\\r4\\"[..], shader, b".", kind, b"\\", key].concat()), true)
}

unsafe fn create(job: &Job, target: &CStr, code: &[u8], name: &CStr) -> Answer {
    xr_rs_code_create(job.code.cast(), target.as_ptr(), code.as_ptr(), code.len() as u32, name.as_ptr())
}

/// Makes the shader out of the file of machine code, if there is one and it still is good. Its first numbers are the
/// checksum of the text (only in files that the game made) and that of the code.
unsafe fn from_file(job: &Job, name: &CStr, target: &CStr, source: Option<u32>) -> Answer {
    let files = game::files();
    let Some(file) = files.open(name.to_bytes()) else { return FAIL };
    let number = |i: usize| file[i * 4..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b));
    let heads = 1 + source.is_some() as usize;
    if file.len() <= heads * 4 {
        return FAIL;
    }
    if let Some(now) = source.filter(|&now| now != number(0)) {
        engine().say(format!(
            "~Shader cache source CRC mismatch for '{}': cached=0x{:08x} current=0x{now:08x}, recompiling",
            CStr::from_ptr(job.name).to_string_lossy(),
            number(0)
        ));
        return FAIL;
    }
    let code = &file[heads * 4..];
    if checksum(code, 0) != number(heads - 1) {
        return FAIL;
    }
    create(job, target, code, name)
}

unsafe fn compile(host: &Host, job: &Job, plan: &Plan, name: &CStr, target: &CStr, source: Option<u32>) -> Answer {
    let options = if job.option_count == 0 { &[] } else { slice::from_raw_parts(job.options, job.option_count as usize) };
    let includer = Includer { functions: &INCLUDE };
    let (mut code, mut errors) = (Owned::NONE, Owned::NONE);
    let answer = (host.compile)(job, ROWS_FIRST, plan.macros(options).as_ptr(), &includer, target.as_ptr(), &mut code.0, &mut errors.0);
    if answer < 0 {
        engine().say([b"!  ", name.to_bytes()].concat());
        if errors.is_some() {
            engine().say([b"! error:  ", CStr::from_ptr(errors.pointer().cast()).to_bytes()].concat());
            let has = |file: &CStr| shader_file(&[FOLDER, file.to_bytes()].concat()).is_some();
            let reason = missing_part(&String::from_utf8_lossy(errors.bytes()), has);
            if let Some(reason) = &reason {
                engine().say(format!("! {reason}"));
            }
            *REASON.lock().unwrap_or_else(PoisonError::into_inner) = reason.and_then(|reason| CString::new(reason).ok());
        } else {
            engine().say(format!("Can't compile shader hr=0x{answer:08x}"));
        }
        return answer;
    }
    let code = code.bytes();
    let checksum = checksum(code, 0);
    let heads = [source.unwrap_or(checksum), checksum];
    (host.write)(name.as_ptr(), heads.as_ptr(), 1 + source.is_some() as u32, code.as_ptr(), code.len() as u32);
    create(job, target, code, name)
}

/// Why the last shader failed, if there is something to say that helps a player
static REASON: Mutex<Option<CString>> = Mutex::new(None);

/// What is not installed that a shader needs, going by the errors of the compiler. Screen Space Shaders calls functions
/// of `srgb.h`, which another mod brings, and only says so on its page.
fn missing_part(errors: &str, has: impl Fn(&CStr) -> bool) -> Option<String> {
    let file = errors.split_once("failed to open source file: '").and_then(|(_, rest)| rest.split('\'').next());
    if errors.to_ascii_lowercase().contains("srgb") && has(c"screenspace_common.h") && !has(c"srgb.h") {
        return Some("Screen Space Shaders needs srgb.h of the mod Enhanced Shaders, which is not installed.".into());
    }
    file.map(|file| format!("A shader needs the file {file}, which is not installed. It may belong to another mod."))
}
/// For the window with the error: why the last shader failed, or null. Good until the next one fails.
#[no_mangle]
pub extern "C" fn xr_rs_shader_reason() -> *const c_char {
    REASON.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(null(), |reason| reason.as_ptr())
}

/// Whether this is a shader for grass from before instancing: `v_detail` in `common_iostructs.h` was another one for it.
fn grass_from_array(text: &[u8]) -> bool {
    let has = |word: &[u8]| text.windows(word.len()).any(|w| w == word);
    has(b"v_detail") && !has(b"SV_InstanceID")
}

/// `CRender::shader_compile`
/// # Safety
/// There are `size` bytes at `text`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_shader_entry(kind: u8, text: *const u8, size: u32) -> *const c_char {
    entry(kind, if size == 0 { &[] } else { slice::from_raw_parts(text, size as usize) }).as_ptr()
}
/// # Safety
/// All pointers must be valid, the texts end with a zero.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_compile(host: &Host, job: &Job) -> Answer {
    let engine = engine();
    let settings = Settings::now(engine.options(), engine.card(), engine.bones(), (host.bus_version)());
    let mut plan = Plan::new(&settings);
    if grass_from_array(slice::from_raw_parts(job.text, job.size as usize)) {
        plan.define(c"DETAIL_ARRAY", 1); // only the text decides it, so it need not be in the key
    }
    let target = target(job, settings.feature_level);
    let (name, is_own) = place(job, &plan.key, &target);
    let name = CString::new(name).unwrap_or_default();
    let source = is_own.then(|| (host.source_checksum)(job.text, job.size));
    let answer = from_file(job, &name, &target, source);
    if answer >= 0 { answer } else { compile(host, job, &plan, &name, &target, source) }
}

const _: () = assert!(size_of::<Host>() == 32);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_starts() {
        assert_eq!(entry(b'v', b"void main() {}"), c"main");
        assert_eq!(entry(b'v', b"main_vs_2_0 main_vs_1_1"), c"main_vs_2_0");
        assert_eq!(entry(b'v', b"main_ps_2_0 main_vs_1_1"), c"main_vs_1_1");
        assert_eq!(entry(b'p', b"main_ps_1_4 main_ps_1_2 \0 main_ps_2_0"), c"main_ps_1_4");
        assert_eq!(entry(b'g', b"main_ps_1_4 main_vs_1_1"), c"main");
        assert_eq!(entry(b'p', b""), c"main");
    }

    #[test]
    fn what_is_missing() {
        let with = |files: &'static [&CStr]| move |file: &CStr| files.contains(&file);
        let undeclared = "pbr_brdf.h(40,9-30): error X3004: undeclared identifier 'SRGBToLinear'\n";
        let unopened = "combine_1.ps(5,10-20): error X1507: failed to open source file: 'reflections.h'\n";
        let srgb = "Screen Space Shaders needs srgb.h of the mod Enhanced Shaders, which is not installed.";
        assert_eq!(missing_part(undeclared, with(&[c"screenspace_common.h"])).as_deref(), Some(srgb));
        assert_eq!(missing_part("failed to open source file: 'srgb.h'", with(&[c"screenspace_common.h"])).as_deref(), Some(srgb));
        assert_eq!(missing_part(undeclared, with(&[c"screenspace_common.h", c"srgb.h"])), None);
        assert_eq!(missing_part(undeclared, with(&[])), None);
        assert!(missing_part(unopened, with(&[c"screenspace_common.h"])).unwrap().contains("the file reflections.h,"));
        assert_eq!(missing_part("error X3000: syntax error", with(&[c"screenspace_common.h"])), None);
    }

    #[test]
    fn names_of_files() {
        assert_eq!(fits(b"2048101", b"2048101"), Some(true));
        assert_eq!(fits(b"2048101", b"20481_1"), Some(true));
        assert_eq!(fits(b"2048101", b"2048111"), Some(false));
        assert_eq!(fits(b"2048_01", b"2048101"), Some(false));
        assert_eq!(fits(b"2048101", b"204810"), None);
    }

    #[test]
    fn old_grass() {
        assert!(grass_from_array(b"float4 array[244]; v2p main(v_detail v)"));
        assert!(!grass_from_array(b"v2p main(v_detail v, uint i : SV_InstanceID)"));
        assert!(!grass_from_array(b"v2p main(v_tree v)"));
    }

    #[test]
    fn fractions() {
        assert_eq!((byte(2.9), byte(256.5)), (2, 0));
        assert_eq!((between(-1.0, 4.0), between(9.0, 4.0), between(2.5, 4.0)), (0.0, 4.0, 2.5));
    }
}
