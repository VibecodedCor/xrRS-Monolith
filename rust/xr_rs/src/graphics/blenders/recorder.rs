//! Puts the passes of a shader together: which shaders, settings, pictures and samplers each has. A shader has six ways to
//! draw, "elements", with up to two passes each. Ported from `CBlender_Compile` and `CResourceManager::_cpp_Create` and
//! `_lua_Create`.
//!
//! Materials, effects, the passes of mods and `.s` scripts all tell the same [`Recorder`]. The engine makes the objects.

use super::bus::Pass as BusPass;
use super::effects::{self, Effect};
use super::materials::Material;
use super::*;
use crate::graphics::resources::without_extension;
use crate::graphics::states::{set as set_state, Setting};
use crate::graphics::values::Setup;
use std::ffi::c_void;
use std::ptr::null;

/// `XrRsRecorderHost`: what the engine does. `to` is its own part of the work.
#[repr(C)]
pub struct Host {
    pub(in crate::graphics) to: *mut c_void,
    /// Forgets which constants the last pass had
    pub(in crate::graphics) begin: unsafe extern "C-unwind" fn(to: *mut c_void),
    /// Makes a shader and adds its constants to those of the pass. `kind`: the letter of what it is compiled for
    pub(in crate::graphics) shader: unsafe extern "C-unwind" fn(to: *mut c_void, kind: u32, name: *const c_char),
    /// What to compile the next shaders with, see `shader_make::OPTIONS`. 0 forgets all.
    pub(in crate::graphics) compile_with: unsafe extern "C-unwind" fn(to: *mut c_void, options: u32),
    /// What the shaders of the pass have under this name, or 0
    pub(in crate::graphics) find: unsafe extern "C-unwind" fn(to: *mut c_void, name: *const c_char, found: *mut Found) -> u32,
    /// Lets the numbers for fog in a box come from its simulation
    pub(in crate::graphics) fog: unsafe extern "C-unwind" fn(to: *mut c_void),
    /// Makes the pass and adds it to the element
    pub(in crate::graphics) finish: unsafe extern "C-unwind" fn(to: *mut c_void, done: &Done),
    /// Makes the element with this number out of its passes
    pub(in crate::graphics) element: unsafe extern "C-unwind" fn(to: *mut c_void, number: u32, element: &Element),
    /// The first element is water
    pub(in crate::graphics) water: unsafe extern "C-unwind" fn(to: *mut c_void),
    /// The detail picture that belongs to a picture, or 0
    pub(in crate::graphics) detail: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char, detail: *mut Detail) -> u32,
    /// What that is for: 1 colors, 2 bumps, or both
    pub(in crate::graphics) usage: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char) -> u32,
    pub(in crate::graphics) steep: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char) -> u32,
    /// The picture of the bumps of a picture, or null
    pub(in crate::graphics) bump: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char) -> *const c_char,
    /// The bumps of a detail picture, or null
    pub(in crate::graphics) detail_bump: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char) -> *const c_char,
    /// Whether the game has this picture as a file
    pub(in crate::graphics) has_file: unsafe extern "C-unwind" fn(to: *mut c_void, picture: *const c_char) -> u32,
    /// Whether the script of this shader has this function
    pub(in crate::graphics) has_script: unsafe extern "C-unwind" fn(to: *mut c_void, script: *const c_char, function: *const c_char) -> u32,
    /// Lets it tell the recorder. `pictures`: the first two and the detail picture
    pub(in crate::graphics) script: unsafe extern "C-unwind" fn(to: *mut c_void, script: *const c_char, function: *const c_char, recorder: *mut c_void, pictures: &[*const c_char; 3]),
    /// Something that cannot be. Does not come back.
    pub(in crate::graphics) fatal: unsafe extern "C-unwind" fn(what: *const c_char),
    /// The pictures that the level or the model gives. A null has no name.
    pub(in crate::graphics) pictures: *const *const c_char,
    pub(in crate::graphics) picture_count: u32,
    /// Of `options`, but for those that depend on the pictures
    pub(in crate::graphics) options: u32,
}
/// `XrRsFound`: a constant, picture or sampler of the shaders
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Found {
    /// `RC_`
    pub(in crate::graphics) kind: u32,
    pub(in crate::graphics) place: u32,
    /// As the shader says it
    pub(in crate::graphics) dimension: u32,
    pub(in crate::graphics) returns: u32,
    pub(in crate::graphics) components: u32,
}
/// `XrRsDetail`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Detail {
    pub(in crate::graphics) picture: *const c_char,
    /// How often it repeats
    pub(in crate::graphics) scale: *const Setup,
}
/// `XrRsPlace`: a picture in its place
#[repr(C)]
pub struct Place {
    pub(in crate::graphics) place: u32,
    pub(in crate::graphics) picture: *const c_char,
}
/// `XrRsPassDone`
#[repr(C)]
pub struct Done {
    settings: *const Setting,
    pictures: *const Place,
    setting_count: u32,
    picture_count: u32,
    pub(in crate::graphics) scale: *const Setup,
}
impl Done {
    pub(in crate::graphics) fn settings(&self) -> &[Setting] {
        // SAFETY: the recorder made this, and so for the pictures.
        unsafe { std::slice::from_raw_parts(self.settings, self.setting_count as usize) }
    }
    pub(in crate::graphics) fn pictures(&self) -> &[Place] {
        // SAFETY: as above. A list of Rust has a place even if it is empty.
        unsafe { std::slice::from_raw_parts(self.pictures, self.picture_count as usize) }
    }
}
const _: () = assert!(size_of::<Host>() == 160 && size_of::<Done>() == 32 && size_of::<Found>() == 20 && size_of::<Element>() == 36);

/// `RC_dx10texture`, `RC_sampler`, `RC_dx11UAV`
pub(super) const PICTURE: u32 = 100;
pub(super) const SAMPLER: u32 = 99;
pub(super) const WRITTEN: u32 = 101;

pub struct Recorder<'a> {
    host: &'a Host,
    options: u32,
    /// Which sample of a pixel, or -1 for all. The shaders for one sample have other names.
    sample: i32,
    detail: Detail,
    // What the pass has so far. A pass with a compute shader keeps what the one before had.
    settings: Vec<Setting>,
    pictures: Vec<(u32, CString)>,
    // The element
    number: u32,
    passes: u32,
    /// Of a script: it has begun one, which is not finished
    begun: bool,
    pub(super) element: Element,
}
impl<'a> Recorder<'a> {
    // SAFETY for all below: the functions are those of the engine, and all texts end with a zero.

    pub(super) fn number(&self) -> u32 {
        self.number
    }
    pub(super) fn has(&self, option: u32) -> bool {
        self.options & option != 0
    }
    pub(super) fn msaa(&self) -> bool {
        self.sample >= 0
    }
    /// The shader for all samples of a pixel, or that for one of them
    pub(super) fn either(&self, all: &'a CStr, one: &'a CStr) -> &'a CStr {
        if self.msaa() {
            one
        } else {
            all
        }
    }
    /// A picture of the level or the model, if it gives that many
    pub(super) fn given(&self, number: u32) -> Option<&'a CStr> {
        if number >= self.host.picture_count {
            return None;
        }
        // SAFETY: the engine gives as many names as it says. They stay while the shader is made.
        unsafe { text(*self.host.pictures.add(number as usize)) }
    }
    pub(super) fn detail(&self) -> Option<&'a CStr> {
        unsafe { text(self.detail.picture) }
    }
    /// The picture of the bumps of a picture. It stays until the next call.
    pub(super) fn bump(&mut self, picture: &CStr) -> Option<&'a CStr> {
        unsafe { text((self.host.bump)(self.host.to, picture.as_ptr())) }
    }
    pub(super) fn detail_bump(&mut self, picture: &CStr) -> Option<&'a CStr> {
        unsafe { text((self.host.detail_bump)(self.host.to, picture.as_ptr())) }
    }
    pub(super) fn has_file(&self, picture: &CStr) -> bool {
        unsafe { (self.host.has_file)(self.host.to, picture.as_ptr()) != 0 }
    }
    pub(super) fn find(&self, name: &CStr) -> Option<Found> {
        let mut found = Found::default();
        (unsafe { (self.host.find)(self.host.to, name.as_ptr(), &mut found) } != 0).then_some(found)
    }
    fn fatal(&self, what: String) {
        let what = CString::new(what).unwrap_or_default();
        unsafe { (self.host.fatal)(what.as_ptr()) }
    }

    pub(super) fn pass(&mut self, p: Pass) {
        self.settings.clear();
        self.pictures.clear();
        self.depth(p.test, p.write);
        self.mix(p.blend);
        self.holes(p.holes);
        self.states(&[(state::LIGHTING, 0), (state::FOG, p.fog.into())]);

        let Stages { vertex, geometry, pixel, triangles } = p.stages;
        const NO: &CStr = c"null";
        let (hull, domain, options) = triangles.unwrap_or((NO, NO, 0));
        let host = self.host;
        unsafe {
            (host.begin)(host.to);
            if triangles.is_some() {
                (host.compile_with)(host.to, options);
            }
            for (kind, name) in [(b'p', pixel), (b'v', vertex), (b'g', geometry.unwrap_or(NO)), (b'h', hull), (b'd', domain), (b'c', NO)] {
                (host.shader)(host.to, kind.into(), name.as_ptr());
            }
            if triangles.is_some() {
                (host.compile_with)(host.to, 0);
            }
        }
        if pixel.to_bytes().eq_ignore_ascii_case(b"null") {
            // The old pipeline is off. Direct3D 11 has none, but passes with and without this are two.
            self.set(Setting::new(1, 0, 1, 1));
            self.set(Setting::new(1, 0, 4, 1));
        }
    }
    /// Keeps the settings and pictures of the pass before
    pub(super) fn compute(&mut self, shader: &CStr) {
        unsafe {
            (self.host.begin)(self.host.to);
            (self.host.shader)(self.host.to, b'c'.into(), shader.as_ptr());
        }
    }
    /// The name in the shader, the picture. Nothing if the shader has no such name
    pub(super) fn texture(&mut self, name: &CStr, picture: &CStr) {
        let Some(found) = self.find(name) else { return };
        if found.kind != PICTURE {
            return self.fatal(format!("'{}' of a shader is not a picture", name.to_string_lossy()));
        }
        let picture = CString::new(without_extension(picture.to_bytes())).unwrap_or_default();
        self.pictures.push((found.place, picture));
    }
    /// With the filter that belongs to its name. Its place, if the shader has it.
    pub(super) fn sampler(&mut self, name: &CStr) -> Option<u32> {
        use sampling::*;
        let Found { kind, place, .. } = self.find(name)?;
        if kind != SAMPLER {
            self.fatal(format!("'{}' of a shader is not a sampler", name.to_string_lossy()));
            return None;
        }
        // Beyond the edges, and the filters: when it is seen smaller, between, larger
        let (edges, filters) = match name.to_bytes() {
            b"smp_nofilter" => (CLAMP, Some([POINT, NONE, POINT])),
            b"smp_rtlinear" | b"smp_material" | b"smp_smap" => (CLAMP, Some([LINEAR, NONE, LINEAR])),
            b"smp_linear" | b"smp_linear2" => (WRAP, Some([LINEAR; 3])),
            b"smp_base" => (WRAP, None),
            b"smp_jitter" => (WRAP, Some([POINT, NONE, POINT])),
            b"smp_point" => (WRAP, Some([POINT; 3])),
            _ => return Some(place),
        };
        self.address(place, edges);
        match filters {
            None => self.sampling(place, ANISOTROPIC, 1),
            Some([far, level, near]) => {
                for (what, filter) in [(FAR, far), (LEVEL, level), (NEAR, near)] {
                    self.sampling(place, what, filter);
                }
            }
        }
        match name.to_bytes() {
            b"smp_material" => self.sampling(place, ADDRESS[2], WRAP),
            b"smp_smap" => {
                self.sampling(place, COMPARING, 1);
                self.sampling(place, COMPARE, compare::UP_TO);
            }
            _ => {}
        }
        Some(place)
    }
    fn set(&mut self, setting: Setting) {
        set_state(&mut self.settings, setting);
    }
    pub(super) fn state(&mut self, what: u32, value: u32) {
        self.set(Setting::new(0, what, value, 0));
    }
    pub(super) fn sampling(&mut self, place: u32, what: u32, value: u32) {
        self.set(Setting::new(2, place, what, value));
    }
    /// Only the first pass of an element writes depth.
    fn depth(&mut self, test: bool, write: bool) {
        let compare = if test { compare::UP_TO } else { compare::ALWAYS };
        self.states(&[(state::DEPTH, compare), (state::DEPTH_WRITE, (write && self.passes == 0).into())]);
    }
    fn mix(&mut self, factors: Option<(u32, u32)>) {
        const ALL_NEW: (u32, u32) = (blend::ONE, blend::ZERO);
        let factors = factors.filter(|&f| f != ALL_NEW);
        let (from, to) = factors.unwrap_or(ALL_NEW);
        self.states(&[(state::MIX, factors.is_some().into()), (state::FROM, from), (state::TO, to), (state::FROM_ALPHA, from), (state::TO_ALPHA, to)]);
    }
    fn holes(&mut self, alpha: Option<u32>) {
        self.state(state::HOLES, alpha.is_some().into());
        if let Some(alpha) = alpha {
            self.state(state::ALPHA, alpha.min(255));
        }
    }
    /// The numbers for fog in a box come from its simulation.
    pub(super) fn fog_constants(&mut self) {
        unsafe { (self.host.fog)(self.host.to) }
    }
    pub(super) fn end(&mut self) {
        self.passes += 1;
        let pictures: Vec<Place> = self.pictures.iter().map(|(place, picture)| Place { place: *place, picture: picture.as_ptr() }).collect();
        let done = Done {
            settings: self.settings.as_ptr(),
            pictures: pictures.as_ptr(),
            setting_count: self.settings.len() as u32,
            picture_count: pictures.len() as u32,
            scale: self.detail.scale,
        };
        unsafe { (self.host.finish)(self.host.to, &done) }
    }
    pub(super) fn textures(&mut self, all: &[Picture]) {
        for &(name, picture) in all {
            self.texture(name, picture);
        }
    }
    /// One of the level or the model
    pub(super) fn texture_given(&mut self, name: &CStr, number: u32) {
        if let Some(picture) = self.given(number) {
            self.texture(name, picture);
        }
    }
    pub(super) fn samplers(&mut self, all: &[&CStr]) {
        for name in all {
            self.sampler(name);
        }
    }
    pub(super) fn states(&mut self, all: &[(u32, u32)]) {
        for &(what, value) in all {
            self.state(what, value);
        }
    }
    /// What is beyond the edges of the picture, `D3DTADDRESS_`
    pub(super) fn address(&mut self, place: u32, address: u32) {
        for side in sampling::ADDRESS {
            self.sampling(place, side, address);
        }
    }
    /// Depth is compared the other way round, and not written.
    pub(super) fn behind(&mut self) {
        self.states(&[(state::DEPTH, compare::GREATER), (state::DEPTH_WRITE, 0)]);
    }
    pub(super) fn cull(&mut self, side: u32) {
        self.state(state::CULL, side);
    }
    pub(super) fn colors(&mut self, which: u32) {
        for target in state::COLORS {
            self.state(target, which);
        }
    }
    /// `r_Stencil`: how, bits to read, bits to write, and what happens if this fails, all is well, or depth fails
    pub(super) fn stencil(&mut self, compare: u32, read: u32, write: u32, [fail, pass, depth_fail]: [u32; 3]) {
        self.states(&[
            (state::STENCIL, 1),
            (state::STENCIL_COMPARE, compare),
            (state::STENCIL_READ, read),
            (state::STENCIL_WRITE, write),
            (state::STENCIL_FAIL, fail),
            (state::STENCIL_PASS, pass),
            (state::STENCIL_DEPTH_FAIL, depth_fail),
            (state::BACK_COMPARE, compare),
            (state::BACK_FAIL, fail),
            (state::BACK_PASS, pass),
            (state::BACK_DEPTH_FAIL, depth_fail),
        ]);
    }
    /// Only where the stencil has a mark up to or at `reference`
    pub(super) fn marked(&mut self, compare: u32, read: u32, reference: u32) {
        self.stencil(compare, read, 0, [mark::KEEP; 3]);
        self.state(state::STENCIL_REFERENCE, reference);
    }
}

// ---- Whole shaders ---------------------------------------------------------------------------------------------

const NO_DETAIL: Detail = Detail { picture: null(), scale: null() };

impl<'a> Recorder<'a> {
    fn new(host: &'a Host, sample: i32) -> Self {
        Recorder {
            host,
            options: host.options,
            sample,
            detail: NO_DETAIL,
            settings: Vec::new(),
            pictures: Vec::new(),
            number: 0,
            passes: 0,
            begun: false,
            element: Element::default(),
        }
    }
    fn start(&mut self, number: u32) {
        self.settings.clear();
        self.number = number;
        self.passes = 0;
        self.element = Element::default();
    }
    fn finish(&mut self) {
        unsafe { (self.host.element)(self.host.to, self.number, &self.element) }
    }
    /// The detail picture of a picture becomes that of the shader. If it has none nothing changes.
    fn find_detail(&mut self, picture: Option<&CStr>) -> bool {
        let picture = picture.map_or(null(), CStr::as_ptr);
        let mut detail = self.detail;
        let found = unsafe { (self.host.detail)(self.host.to, picture, &mut detail) } != 0;
        if found {
            self.detail = detail;
        }
        found
    }
    /// All six elements
    fn six(&mut self, mut make: impl FnMut(&mut Self)) {
        for number in 0..6 {
            self.start(number);
            make(self);
            self.finish();
        }
    }

    /// The picture that decides about details and steep bumps: `$base0` to `$base7` are those that are given.
    fn base(&self, material: &'a Material) -> Option<&'a CStr> {
        let name = material.base();
        let number = match name.to_bytes() {
            [b'$', b'b', b'a', b's', b'e', n @ b'0'..=b'7'] => u32::from(n - b'0'),
            _ => return Some(name),
        };
        if number >= self.host.picture_count {
            let first = self.given(0).unwrap_or_default().to_string_lossy();
            self.fatal(format!("Not enought textures for shader. Base texture: '{first}'."));
        }
        self.given(number)
    }
    /// What the pictures of an element allow
    fn look_at_pictures(&mut self, material: &'a Material) {
        use options::*;
        let wanted = match self.number {
            0 | 1 => self.find_detail(self.given(0)),
            n => n == 4,
        };
        self.detail = NO_DETAIL;
        self.options = self.host.options;
        let detailed = wanted && material.detailed();
        if !detailed && !material.steep() {
            return;
        }
        let base = self.base(material);
        let picture = base.map_or(null(), CStr::as_ptr);
        if detailed && self.find_detail(base) {
            let usage = unsafe { (self.host.usage)(self.host.to, picture) };
            let (mut colors, mut bumps) = (usage & 1 != 0, usage & 2 != 0);
            if !self.has(DETAIL_BUMPS_ALLOWED) {
                colors |= bumps;
                bumps = false;
            }
            self.options |= if colors { DETAIL } else { 0 } | if bumps { DETAIL_BUMP } else { 0 };
        }
        if material.steep() && unsafe { (self.host.steep)(self.host.to, picture) } != 0 {
            self.options |= STEEP;
        }
    }
}

/// The functions of a script, and which element each is for
const LIGHTS: [(&CStr, u32); 3] = [(c"l_point", 2), (c"l_spot", 3), (c"l_special", 4)];

/// Lets a function of a script tell the recorder. That happens through the pointer, so nothing else may use it meanwhile.
unsafe fn run_script(r: *mut Recorder, script: &CStr, function: &CStr, number: u32) {
    let (host, pictures) = {
        let r = &mut *r;
        if number < 2 {
            r.find_detail(r.given(0));
        }
        r.start(number);
        r.begun = false;
        let or_null = |name: Option<&CStr>| name.unwrap_or(c"null").as_ptr();
        // A second one without a name is none, unlike the first.
        let second = if r.host.picture_count > 1 { r.given(1).map_or(null(), CStr::as_ptr) } else { c"null".as_ptr() };
        (r.host, [or_null(r.given(0)), second, or_null(r.detail())])
    };
    (host.script)(host.to, script.as_ptr(), function.as_ptr(), r.cast(), &pictures);
    let r = &mut *r;
    r.end();
    r.finish();
}
unsafe fn from_script(r: *mut Recorder, script: &CStr) {
    let host = (*r).host;
    let has = |function: &CStr| (host.has_script)(host.to, script.as_ptr(), function.as_ptr()) != 0;
    let normal = has(c"normal");
    if has(c"normal_hq") {
        let detailed = (*r).find_detail((*r).given(0));
        run_script(r, script, if detailed { c"normal_hq" } else { c"normal" }, 0);
    } else if normal {
        run_script(r, script, c"normal", 0);
        if (*r).element.distort != 0 && script.to_bytes().windows(13).any(|w| w == b"effects_water") {
            (host.water)(host.to);
        }
    }
    if normal {
        run_script(r, script, c"normal", 1);
    }
    // Instead of that
    if has(c"normal_lod") {
        run_script(r, script, c"normal_lod", 1);
    }
    for (function, number) in LIGHTS {
        if has(function) {
            run_script(r, script, function, number);
        }
    }
}

// ---- C interface, only for rigs: xr_rs_blenders.h of oracle/common/last_layers.sh ----

/// Makes all elements of a material. Errors of the engine go through.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shader_from_material(host: &Host, material: &Material) {
    Recorder::new(host, -1).six(|r| {
        r.look_at_pictures(material);
        material.make(r);
    });
}
/// The same for one of [`Effect::ALL`]. Returns 0 if there is no such effect.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shader_from_effect(host: &Host, effect: u32, sample: i32) -> u32 {
    let Some(&effect) = Effect::ALL.get(effect as usize) else { return 0 };
    Recorder::new(host, sample).six(|r| effects::make(r, effect));
    1
}
/// The same for a pass that a mod adds
///
/// # Safety
/// All that it points to is valid.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_from_bus(host: &Host, pass: &mut BusPass) {
    Recorder::new(host, -1).six(|r| pass.make(r));
}
/// The same for a `.s` script. Its functions tell the recorder with those below.
///
/// # Safety
/// `script` ends with a zero.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_from_script(host: &Host, script: *const c_char) {
    let mut recorder = Recorder::new(host, -1);
    from_script(&raw mut recorder, CStr::from_ptr(script));
}

/// `begin`. A null geometry shader is none.
///
/// # Safety
/// For all below: the names end with a zero, and the recorder is the one that the script got.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_recorder_pass(r: &mut Recorder, vertex: *const c_char, geometry: *const c_char, pixel: *const c_char) {
    if std::mem::replace(&mut r.begun, true) {
        r.end();
    }
    let stages = Stages { vertex: text(vertex).unwrap_or(c"null"), geometry: text(geometry), pixel: text(pixel).unwrap_or(c"null"), triangles: None };
    r.pass(Pass { stages, ..Pass::solid(c"", c"").fog() });
}
/// # Safety
/// See [`xr_rs_recorder_pass`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_recorder_texture(r: &mut Recorder, name: *const c_char, picture: *const c_char) {
    if let (Some(name), Some(picture)) = (text(name), text(picture)) {
        r.texture(name, picture);
    }
}
/// Its place, or `MAX` if the shader has none
///
/// # Safety
/// See [`xr_rs_recorder_pass`].
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_recorder_sampler(r: &mut Recorder, name: *const c_char) -> u32 {
    text(name).and_then(|name| r.sampler(name)).unwrap_or(u32::MAX)
}
#[no_mangle]
pub extern "C" fn xr_rs_recorder_clamp(r: &mut Recorder, place: u32) {
    r.address(place, sampling::CLAMP);
}
/// `D3DRS_`
#[no_mangle]
pub extern "C" fn xr_rs_recorder_state(r: &mut Recorder, what: u32, value: u32) {
    r.state(what, value);
}
#[no_mangle]
pub extern "C" fn xr_rs_recorder_depth(r: &mut Recorder, test: bool, write: bool) {
    r.depth(test, write);
}
#[no_mangle]
pub extern "C" fn xr_rs_recorder_blend(r: &mut Recorder, on: bool, from: u32, to: u32) {
    r.mix(on.then_some((from, to)));
}
#[no_mangle]
pub extern "C" fn xr_rs_recorder_holes(r: &mut Recorder, on: bool, alpha: u32) {
    r.holes(on.then_some(alpha));
}
/// Bits: red, green, blue, alpha
#[no_mangle]
pub extern "C" fn xr_rs_recorder_colors(r: &mut Recorder, which: u32) {
    r.colors(which);
}
/// `what`: how it is compared, bits to read, bits to write, and what happens if this fails, all is well, or depth fails
#[no_mangle]
pub extern "C" fn xr_rs_recorder_stencil(r: &mut Recorder, on: bool, what: &[u32; 6]) {
    let &[compare, read, write, fail, pass, depth_fail] = what;
    if on {
        r.stencil(compare, read, write, [fail, pass, depth_fail]);
    } else {
        r.state(state::STENCIL, 0);
    }
}
/// What the lists of a frame ask of it, to read and to change
#[no_mangle]
pub extern "C" fn xr_rs_recorder_element<'a>(r: &'a mut Recorder) -> &'a mut Element {
    &mut r.element
}
