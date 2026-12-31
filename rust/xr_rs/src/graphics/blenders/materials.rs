//! The materials of the level and of models, from `shaders.xr`. Ported from `blender_deffer_*.cpp`,
//! `Blender_*.cpp`, `r2_blenders.cpp` and `uber_deffer.cpp`.
//!
//! A mod can bring its own `shaders.xr`, made by the old editor: all versions that the editor wrote are read.

use super::names::*;
use super::options::*;
use super::*;
use crate::core_code::stream::{self, Reader};
use crate::graphics::shader_make::{self, Has};
use std::sync::Mutex;

/// `string64`: a name in the file
#[derive(Clone, Copy)]
struct Name([u8; 64]);
impl Name {
    fn new(text: &str) -> Name {
        let mut name = [0; 64];
        name[..text.len()].copy_from_slice(text.as_bytes());
        Name(name)
    }
    fn text(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.0).unwrap_or_default()
    }
}

/// How the new color gets to the old one, in materials for the screen and for particles
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mix {
    Set,
    Blend,
    Add,
    Multiply,
    Multiply2,
    AlphaAdd,
}
impl Mix {
    fn new(number: u32) -> Option<Mix> {
        [Mix::Set, Mix::Blend, Mix::Add, Mix::Multiply, Mix::Multiply2, Mix::AlphaAdd].get(number as usize).copied()
    }
    fn factors(self) -> Option<(u32, u32)> {
        match self {
            Mix::Set => None,
            Mix::Blend => Some((blend::ALPHA, blend::REST)),
            Mix::Add => Some((blend::ONE, blend::ONE)),
            Mix::Multiply => Some((blend::OLD_COLOR, blend::ZERO)),
            Mix::Multiply2 => Some((blend::OLD_COLOR, blend::COLOR)),
            Mix::AlphaAdd => Some((blend::ALPHA, blend::ONE)),
        }
    }
}

enum Kind {
    /// `LM`, `V`: walls, floors and all that is solid. More triangles: a way of `CBlender_Compile`
    Solid { triangles: u32 },
    /// `LM_AREF`, `V_AREF`: with holes, or glass with a light map or without
    Holes { light_map: bool, alpha: u32, glass: bool },
    /// `S_SET`: text, windows and other flat things
    Screen { mix: u32, clamp: bool, alpha: u32, test: bool, write: bool, light: bool, fog: bool },
    /// `E_WIRE`, `E_SEL`
    Wire,
    Selection,
    /// `LmBmmD`, `BmmDold`: the ground, with four pictures for near
    Ground { detail: Name, near: [Name; 4] },
    /// `LmEbB`: glass of the level
    LightMapMirror { sky: Name, blend: bool },
    /// `MODEL`
    Model { alpha: i32, holes: bool, triangles: u32 },
    /// `MODELEbB`: models that shine, and glass
    ModelMirror { sky: Name, blend: bool },
    /// `D_STILL`: grass
    Grass,
    /// `D_TREE`: trees, and things that stand still but are drawn like them
    Tree { holes: bool, thing: bool },
    /// `PARTICLE`
    Particle { mix: u32, clamp: bool },
}

/// `XrRsMaterial`
#[repr(C)]
pub struct Material {
    /// The picture that decides about details, or `$base0` to `$base7` for one that the level gives
    base: Name,
    /// Whether it can have a detail picture, and whether bumps can hide each other
    detailed: u32,
    steep: u32,
    /// Of the file and what the editor writes now
    version: u32,
    newest: u32,
    // C++ sees no more than this.
    priority: u32,
    strict: bool,
    kind: Kind,
}

/// `MK_CLSID`
fn class(name: &[u8; 8]) -> u64 {
    u64::from_be_bytes(*name)
}

/// The file ends too early, or has another property than the kind of material wants
struct Damaged;
impl From<stream::Error> for Damaged {
    fn from(_: stream::Error) -> Damaged {
        Damaged
    }
}

/// The properties in the file: a number for the kind, a name for the editor, the value
struct Properties<'a>(Reader<'a>);
impl Properties<'_> {
    const MARKER: u32 = 0;
    const MATRIX: u32 = 1;
    const TEXTURE: u32 = 3;
    const INTEGER: u32 = 4;
    const BOOL: u32 = 6;
    const TOKEN: u32 = 7;

    fn begin(&mut self, kind: u32) -> Result<(), Damaged> {
        if self.0.r_u32()? != kind {
            return Err(Damaged);
        }
        Ok(self.0.skip_string_z()?)
    }
    fn marker(&mut self) -> Result<(), Damaged> {
        self.begin(Self::MARKER)
    }
    fn name(&mut self, kind: u32) -> Result<Name, Damaged> {
        self.begin(kind)?;
        let mut name = Name([0; 64]);
        name.0.copy_from_slice(self.0.r(64)?);
        name.0[63] = 0;
        Ok(name)
    }
    fn texture(&mut self) -> Result<Name, Damaged> {
        self.name(Self::TEXTURE)
    }
    /// With the least and the most for the editor
    fn integer(&mut self) -> Result<i32, Damaged> {
        self.begin(Self::INTEGER)?;
        let value = self.0.r_u32()? as i32;
        self.0.r(8)?;
        Ok(value)
    }
    fn bool(&mut self) -> Result<bool, Damaged> {
        self.begin(Self::BOOL)?;
        Ok(self.0.r_u32()? != 0)
    }
    /// One of some, whose names follow for the editor
    fn token(&mut self) -> Result<u32, Damaged> {
        self.begin(Self::TOKEN)?;
        let value = self.0.r_u32()?;
        let count = self.0.r_u32()?;
        self.0.r(count.checked_mul(4 + 64).and_then(|n| i32::try_from(n).ok()).ok_or(Damaged)?)?;
        Ok(value)
    }
}

impl Material {
    /// The file has it as the editor writes it now.
    pub(in crate::graphics) fn is_of_this_version(&self) -> bool {
        self.version == self.newest
    }
    /// From its part of `shaders.xr`. `Ok(None)`: this renderer has no use for that kind.
    fn read(data: &[u8]) -> Result<Option<Material>, Damaged> {
        let mut p = Properties(Reader::new(data)?);
        // `CBlender_DESC`: kind, name, computer, time, version
        let kind = u64::from_le_bytes(p.0.r(8)?.try_into().unwrap());
        p.0.r(128 + 32 + 4)?;
        let version = u32::from(p.0.r_u16()?);
        p.0.r(2)?;

        p.marker()?;
        let priority = p.integer()? as u32;
        let strict = p.bool()?;
        p.marker()?;
        let base = p.texture()?;
        p.name(Properties::MATRIX)?;

        let is = |name| kind == class(name);
        let (mut detailed, mut steep, mut newest) = (false, false, 0);
        let kind = if is(b"LM      ") || is(b"V       ") {
            (detailed, steep, newest) = (true, true, 1);
            Kind::Solid { triangles: if version > 0 { p.token()? } else { 0 } }
        } else if is(b"LM_AREF ") || is(b"V_AREF  ") {
            (detailed, steep, newest) = (true, true, 1);
            let light_map = is(b"LM_AREF ");
            if version == 1 {
                Kind::Holes { light_map, alpha: p.integer()? as u32, glass: p.bool()? }
            } else {
                Kind::Holes { light_map, alpha: 200, glass: false }
            }
        } else if is(b"S_SET   ") {
            newest = 4;
            Kind::Screen {
                mix: p.token()?,
                clamp: version == 2 || p.bool()?,
                alpha: p.integer()? as u32,
                test: p.bool()?,
                write: p.bool()?,
                light: p.bool()?,
                fog: p.bool()?,
            }
        } else if is(b"E_WIRE  ") {
            Kind::Wire
        } else if is(b"E_SEL   ") {
            Kind::Selection
        } else if is(b"LmBmmD  ") || is(b"BmmDold ") {
            (detailed, newest) = (true, 3);
            p.marker()?;
            let detail = p.texture()?;
            p.name(Properties::MATRIX)?;
            let near = if version < 3 {
                ["detail\\detail_grnd_grass", "detail\\detail_grnd_asphalt", "detail\\detail_grnd_earth", "detail\\detail_grnd_yantar"]
                    .map(Name::new)
            } else {
                [p.texture()?, p.texture()?, p.texture()?, p.texture()?]
            };
            Kind::Ground { detail, near }
        } else if is(b"LmEbB   ") || is(b"MODELEbB") {
            newest = 1;
            p.marker()?;
            let sky = p.texture()?;
            p.name(Properties::MATRIX)?;
            let blend = version >= 1 && p.bool()?;
            if is(b"LmEbB   ") {
                Kind::LightMapMirror { sky, blend }
            } else {
                Kind::ModelMirror { sky, blend }
            }
        } else if is(b"MODEL   ") {
            (detailed, newest) = (true, 2);
            let (holes, alpha) = if version == 0 { (false, 32) } else { (p.bool()?, p.integer()?) };
            Kind::Model { alpha, holes, triangles: if version > 1 { p.token()? } else { 0 } }
        } else if is(b"D_STILL ") {
            p.bool()?;
            Kind::Grass
        } else if is(b"D_TREE  ") {
            (detailed, newest) = (true, 1);
            Kind::Tree { holes: p.bool()?, thing: version >= 1 && p.bool()? }
        } else if is(b"PARTICLE") {
            let material = Kind::Particle { mix: p.token()?, clamp: p.bool()? };
            p.integer()?;
            material
        } else {
            return Ok(None);
        };
        Ok(Some(Material { base, detailed: detailed.into(), steep: steep.into(), version, newest, priority, strict, kind }))
    }

    pub(super) fn base(&self) -> &CStr {
        self.base.text()
    }
    pub(super) fn detailed(&self) -> bool {
        self.detailed != 0
    }
    pub(super) fn steep(&self) -> bool {
        self.steep != 0
    }
    /// Tells the recorder of one of the six ways to draw it: near, far, for shadows, and some have more
    pub(super) fn make<'a>(&'a self, r: &mut Recorder<'a>) {
        if !matches!(self.kind, Kind::LightMapMirror { .. }) {
            r.element.priority = self.priority & 3;
            r.element.strict = self.strict.into();
        }
        match self.kind {
            Kind::Solid { triangles } => solid(r, triangles),
            Kind::Holes { light_map, alpha, glass } => holes(r, light_map, alpha, glass),
            Kind::Screen { mix, clamp, alpha, test, write, light, fog } => {
                let pass = Pass { test, write, fog, ..Pass::solid(c"", c"stub_default") };
                screen(r, pass, mix, alpha, clamp, light);
            }
            Kind::Wire => {
                r.pass(Pass::flat(c"editor", c"simple_color"));
                r.colors(ALL_COLORS);
                r.end();
            }
            Kind::Selection => {
                r.pass(Pass::seen(c"editor", c"simple_color").blend(blend::ALPHA, blend::REST));
                r.end();
            }
            Kind::Ground { ref detail, ref near } => ground(r, detail.text(), near),
            Kind::LightMapMirror { ref sky, blend } => light_map_mirror(r, sky.text(), blend),
            Kind::Model { alpha, holes, triangles } => {
                // Glass and the like are drawn after the light, from back to front.
                if self.strict || (holes && alpha < 16) {
                    glass_model(r, alpha as u32);
                } else {
                    model(r, holes, triangles);
                }
            }
            Kind::ModelMirror { ref sky, blend: true } => model_glass(r, sky.text()),
            Kind::ModelMirror { blend: false, .. } => model_mirror(r),
            Kind::Grass => grass(r),
            Kind::Tree { holes, thing } => tree(r, holes, thing),
            Kind::Particle { mix, clamp } => particle(r, mix, clamp),
        }
    }
}

const ALL_COLORS: u32 = 15;
const HANDS_RAIN: Picture = (c"s_hud_rain", c"fx\\hud_rain");

// ---- Parts that many use --------------------------------------------------------------------------------

/// What `uber_deffer` and `uber_shadow` find out about the pictures
struct Surface<'a> {
    /// The picture of the bumps and that for the rest of them
    bump: Option<(CString, CString)>,
    light_map: bool,
    detail: &'a CStr,
    /// The same for the bumps of the detail picture
    detail_bump: Option<(CString, CString)>,
    /// Bits of [`Has`]
    has: u32,
}
/// With its other half: `name` and `name#`
fn both(name: &CStr) -> (CString, CString) {
    (name.to_owned(), join(&[name, c"#"]))
}

impl<'a> Recorder<'a> {
    fn surface(&mut self, detail: Option<&'a CStr>) -> Surface<'a> {
        let picture = self.given(0).unwrap_or_default();
        let bump = self.bump(picture).map(both);
        let light_map = self.given(2).is_some_and(|name| name.to_bytes().starts_with(b"lmap"));
        let detail = detail.or(self.detail()).unwrap_or_default();
        let detail_bump = if self.has(DETAIL_BUMP) { self.detail_bump(detail).map(both) } else { None };
        let has = [
            (light_map, Has::LIGHT_MAP),
            (bump.is_some(), Has::BUMP),
            (self.has(DETAIL), Has::DETAIL),
            (self.has(DETAIL_BUMP), Has::DETAIL_BUMP),
            (detail_bump.is_some(), Has::DETAIL_BUMP_PICTURE),
            (self.has(STEEP), Has::STEEP),
        ];
        let has = has.iter().map(|&(yes, bit)| if yes { bit } else { 0 }).sum();
        Surface { bump, light_map, detail, detail_bump, has }
    }
    /// Bits of [`Has`] for more triangles: 1 rounded, 2 with bumps that stand out, 3 both
    fn more_triangles(&self, triangles: u32) -> u32 {
        if !self.has(TESSELLATION) || triangles == 0 {
            return 0;
        }
        let round = if matches!(triangles, 1 | 3) { Has::ROUND } else { 0 };
        let height = if matches!(triangles, 2 | 3) { Has::HEIGHT } else { 0 };
        Has::TESSELLATION | round | height
    }
    /// The sampler for the heights of bumps, and only lines of the triangles if the player wants that
    fn heights(&mut self) {
        if let Some(place) = self.sampler(c"smp_bump_ds") {
            self.address(place, sampling::WRAP);
            self.sampling(place, sampling::ANISOTROPIC, 1);
        }
        if self.has(WIREFRAME) {
            const LINES: u32 = 2;
            self.state(state::FILL, LINES);
        }
    }

    /// `uber_deffer`: a solid thing, whose color, normals and shine go to the targets for light. The names of the
    /// shaders come from what the pictures have. Leaves the pass open.
    fn thing(&mut self, t: Thing<'_, 'a>) {
        let s = self.surface(t.detail);
        let near = if t.near { Has::NEAR } else { 0 };
        let holes = if t.holes { Has::HOLES } else { 0 };
        let has = Has(s.has | near | holes | self.more_triangles(t.triangles));
        let names = shader_make::names(has, t.vertex.to_bytes(), t.pixel.to_bytes());
        let (bump, bump_rest) = s.bump.as_ref().map_or((c"", c""), |(a, b)| (a, b));

        let mut pass = Pass::solid(names.vertex(), names.pixel());
        if names.more_triangles() {
            pass.stages.geometry = Some(c"null");
            pass.stages.triangles = Some((names.hull(), names.domain(), names.options()));
            self.pass(pass);
            self.heights();
            self.textures(&[(c"s_tbump", bump), (c"s_tbumpX", bump_rest)]);
            if let Some((_, rest)) = &s.detail_bump {
                self.texture(c"s_tdetailBumpX", rest);
            }
        } else {
            pass.write = !t.depth_is_done;
            self.pass(pass);
        }
        self.texture_given(c"s_base", 0);
        self.textures(&[(c"s_bumpX", bump_rest), (c"s_bump", bump), (c"s_bumpD", s.detail), (c"s_detail", s.detail)]);
        if let Some((bump, rest)) = &s.detail_bump {
            self.textures(&[(c"s_detailBump", bump), (c"s_detailBumpX", rest)]);
        }
        self.samplers(&[BASE, LINEAR]);
        if s.light_map {
            self.texture_given(c"s_hemi", 2);
            self.sampler(TARGET);
        }
    }
    /// Marks in the stencil that something is there, so that light comes to it
    fn mark(&mut self) {
        self.stencil(compare::ALWAYS, 0xFF, 0x7F, [mark::KEEP, mark::REPLACE, mark::KEEP]);
        self.state(state::STENCIL_REFERENCE, 1);
    }
    /// First pass for things with holes when holes become samples: only depth. Then the second draws where the
    /// first did.
    fn coverage(&mut self, t: Thing<'_, 'a>, name: &CStr) {
        self.thing(Thing { pixel: name, ..t });
        self.mark();
        self.colors(NO_COLOR);
        self.state(state::COVERAGE, 1);
    }
    /// Only where the depth is what it is already
    fn where_drawn(&mut self) {
        self.state(state::DEPTH, compare::EQUAL);
    }
    /// For shadows: only depth
    fn shadow(&mut self, pass: Pass) {
        self.pass(pass);
        self.shadow_end();
    }
    fn shadow_end(&mut self) {
        self.texture_given(c"s_base", 0);
        self.samplers(&[BASE, LINEAR]);
        self.colors(NO_COLOR);
        self.end();
    }
}

/// What [`Recorder::thing`] is told
#[derive(Clone, Copy)]
struct Thing<'t, 'a> {
    vertex: &'t CStr,
    pixel: &'t CStr,
    near: bool,
    holes: bool,
    /// A way of `CBlender_Compile` to make more triangles
    triangles: u32,
    /// Instead of what the base picture has
    detail: Option<&'a CStr>,
    depth_is_done: bool,
}
impl<'t> Thing<'t, '_> {
    fn new(vertex: &'t CStr, pixel: &'t CStr, near: bool) -> Thing<'t, 'static> {
        Thing { vertex, pixel, near, holes: false, triangles: 0, detail: None, depth_is_done: false }
    }
}

const NEAR: u32 = 0;
const FAR: u32 = 1;
const SHADOW_MAP: u32 = 2;

// ---- The level ------------------------------------------------------------------------------------------

/// `CBlender_deffer_flat`
fn solid(r: &mut Recorder, triangles: u32) {
    match r.number() {
        n @ (NEAR | FAR) => {
            r.thing(Thing { triangles, ..Thing::new(c"base", c"base", n == NEAR) });
            r.mark();
            r.end();
        }
        SHADOW_MAP => solid_shadow(r, triangles),
        _ => {}
    }
}
/// `uber_shadow`: with more triangles the shadow has them too.
fn solid_shadow(r: &mut Recorder, triangles: u32) {
    let s = r.surface(None);
    let more = r.more_triangles(triangles);
    if let (Some((bump, rest)), true) = (&s.bump, more != 0) {
        let kinds = Has::BUMP | Has::LIGHT_MAP | Has::DETAIL | Has::DETAIL_BUMP;
        let names = shader_make::names(Has((s.has & kinds) | Has::NEAR | Has::SHADOW | more), b"base", b"");
        let mut pass = Pass::solid(names.vertex(), c"dumb");
        pass.stages.geometry = Some(c"null");
        pass.stages.triangles = Some((names.hull(), names.domain(), names.options()));
        r.pass(pass);
        r.texture_given(c"s_base", 0);
        r.textures(&[(c"s_bumpX", rest), (c"s_bump", bump)]);
        if let Some((bump, rest)) = &s.detail_bump {
            r.textures(&[(c"s_detailBump", bump), (c"s_detailBumpX", rest)]);
        }
        r.heights();
    } else {
        r.pass(Pass::solid(c"shadow_direct_base", c"dumb"));
    }
    r.shadow_end();
}

/// `CBlender_deffer_aref`
fn holes(r: &mut Recorder, light_map: bool, alpha: u32, glass: bool) {
    let n = r.number();
    if glass {
        if n > FAR {
            return;
        }
        let shader = if light_map { c"lmapE" } else { c"vert" };
        r.pass(Pass::seen(shader, shader).fog().blend(blend::ALPHA, blend::REST).holes(alpha));
        r.texture_given(c"s_base", 0);
        r.sampler(BASE);
        if light_map {
            r.texture_given(c"s_lmap", 1);
            r.texture_given(c"s_hemi", 2);
            r.texture(c"s_env", CUBE_0);
            r.samplers(&[LINEAR, TARGET]);
        }
        return r.end();
    }
    r.element.priority = 1;
    r.element.strict = 0;
    match n {
        NEAR | FAR => {
            let thing = Thing { holes: true, ..Thing::new(c"base", c"base", n == NEAR) };
            with_holes(r, thing, c"base_atoc", |_| {});
        }
        SHADOW_MAP => r.shadow(Pass::solid(c"shadow_direct_base_aref", c"shadow_direct_base_aref")),
        _ => {}
    }
}
/// The passes of a thing with holes, and `more` that is said in each before its end
fn with_holes<'a>(r: &mut Recorder<'a>, thing: Thing<'_, 'a>, first: &CStr, more: impl Fn(&mut Recorder)) {
    let coverage = thing.holes && r.has(COVERAGE);
    if coverage {
        r.coverage(thing, first);
        more(r);
        r.end();
    }
    r.thing(thing);
    r.mark();
    more(r);
    if coverage {
        r.where_drawn();
    }
    r.end();
}

/// `CBlender_LmEbB`
fn light_map_mirror(r: &mut Recorder, sky: &CStr, blend: bool) {
    let pass = Pass::solid(c"lmapE", c"lmapE").fog();
    let glass = Pass { write: false, ..pass }.blend(blend::ALPHA, blend::REST).holes(0);
    r.pass(if blend { glass } else { pass });
    r.texture_given(c"s_base", 0);
    r.texture_given(c"s_lmap", 1);
    r.texture_given(c"s_hemi", 2);
    r.texture(c"s_env", sky);
    r.samplers(&[BASE, LINEAR, TARGET]);
    r.end();
}

/// The names in the shader for the four pictures of the ground
pub(super) const GROUND_PICTURES: [&CStr; 4] = [c"s_dt_r", c"s_dt_g", c"s_dt_b", c"s_dt_a"];
/// Those of the ground that was made last. The effect for its height wants them.
static LAST_GROUND: Mutex<Option<[CString; 4]>> = Mutex::new(None);
pub(super) fn last_ground() -> Option<[CString; 4]> {
    LAST_GROUND.lock().ok()?.clone()
}

/// `CBlender_BmmD`: near, far, for shadows, and very far
fn ground<'a>(r: &mut Recorder<'a>, detail: &'a CStr, near: &[Name; 4]) {
    let n = r.number();
    let ssfx = r.has(TERRAIN);
    if n == SHADOW_MAP {
        return r.shadow(Pass::solid(if ssfx { c"shadow_direct_terrain" } else { c"shadow_direct_base" }, c"dumb"));
    }
    if n > 3 {
        return;
    }
    let first = r.has(GROUND_FIRST);
    if first {
        r.element.ground_first = 1;
        r.pass(Pass::solid(c"shadow_direct_base", c"shadow_direct_base"));
        r.colors(NO_COLOR);
        r.end();
    }
    r.element.ground = u32::from(ssfx || n == 3);
    let (vertex, pixel) = match (n, ssfx) {
        (NEAR, true) => (c"terrain", c"terrain_high"),
        (NEAR, false) => (c"impl", c"impl"),
        (FAR, true) => (c"base", c"terrain_mid"),
        (FAR, false) => (c"base", c"impl"),
        _ => (c"base", c"terrain_low"),
    };
    let detail = (!detail.is_empty()).then_some(detail);
    r.thing(Thing { detail, depth_is_done: first, ..Thing::new(vertex, pixel, n == NEAR) });
    if first {
        r.where_drawn();
    }
    let base = r.given(0).unwrap_or_default();
    if n != 3 {
        r.texture(c"s_mask", &join(&[base, c"_mask"]));
        r.sampler(BASE);
    }
    match n {
        NEAR => ground_near(r, near, base, ssfx),
        FAR if ssfx => {
            ground_far(r, c"s_lod_texture", base, c"_lod_textures", c"terrain\\default_lod_textures");
            ground_far(r, c"s_color_texture", base, c"_color", c"none");
        }
        3 if ssfx => ground_far(r, c"s_color_texture", base, c"_color", c"none"),
        _ => {}
    }
    r.sampler(LINEAR);
    r.mark();
    r.end();
}
fn ground_near(r: &mut Recorder, near: &[Name; 4], base: &CStr, ssfx: bool) {
    const BUMPS: [&CStr; 4] = [c"s_dn_r", c"s_dn_g", c"s_dn_b", c"s_dn_a"];
    const HEIGHTS: [&CStr; 4] = [c"s_height_r", c"s_height_g", c"s_height_b", c"s_height_a"];
    r.texture_given(c"s_lmap", 1);
    for (i, picture) in near.iter().map(Name::text).enumerate() {
        r.texture(GROUND_PICTURES[i], picture);
        r.texture(BUMPS[i], &join(&[picture, c"_bump"]));
        if ssfx {
            r.texture(HEIGHTS[i], &join(&[picture, c"_height"]));
        }
    }
    if ssfx {
        if let Ok(mut last) = LAST_GROUND.lock() {
            *last = Some(near.map(|n| n.text().to_owned()));
        }
    }
    if !r.has(SSFX_24) {
        r.texture(c"s_rainsplash", c"fx\\water_sbumpvolume");
    } else if ssfx {
        r.textures(&[(c"s_terrain_h", SSFX_GROUND), (c"s_rainsplash", RIPPLES)]);
    }
    r.textures(&[
        (c"s_puddles_normal", c"fx\\water_normal"),
        (c"s_puddles_perlin", c"fx\\puddles_perlin"),
        (c"s_puddles_mask", &join(&[base, c"_puddles_mask"])),
    ]);
}
/// A picture of the whole ground, if the level has it
fn ground_far(r: &mut Recorder, name: &CStr, base: &CStr, ending: &CStr, otherwise: &CStr) {
    let own = join(&[base, ending]);
    let there = r.has_file(&own);
    r.texture(name, if there { &own } else { otherwise });
}

/// `CBlender_Detail_Still`
fn grass(r: &mut Recorder) {
    let n = r.number();
    if n <= FAR {
        // Those near move in the wind.
        let vertex = if n == NEAR { c"detail_w" } else { c"detail_s" };
        let thing = Thing { holes: true, ..Thing::new(vertex, c"base", false) };
        with_holes(r, thing, c"base_atoc", |r| r.cull(cull::NONE));
    }
}

/// `CBlender_Tree`
fn tree(r: &mut Recorder, holes: bool, thing: bool) {
    let n = r.number();
    let wind = |r: &mut Recorder| {
        r.texture(c"s_waves", c"fx\\wind_wave");
        r.sampler(LINEAR_2);
    };
    if n == SHADOW_MAP {
        let vertex = match (thing, holes) {
            (true, true) => c"shadow_direct_tree_s_aref",
            (true, false) => c"shadow_direct_tree_s",
            (false, true) => c"shadow_direct_tree_aref",
            (false, false) => c"shadow_direct_tree",
        };
        let trunks = r.has(TRUNK_HOLES);
        let pixel = if holes && !trunks { c"shadow_direct_base_aref" } else { c"shadow_direct_base" };
        let pass = Pass::solid(vertex, pixel);
        r.pass(if holes || trunks { pass.blend(blend::ZERO, blend::ONE).holes(200) } else { pass });
        wind(r);
        return r.shadow_end();
    }
    if n > FAR {
        return;
    }
    let branch = n == NEAR && holes && !thing && r.has(BRANCHES);
    let (vertex, pixel, first) = match (branch, thing) {
        (true, _) => (c"tree_branch", c"tree_branch", c"tree_branch_atoc"),
        (_, true) => (c"tree_s", c"base", c"tree_s_atoc"),
        _ => (c"tree", c"base", c"tree_atoc"),
    };
    let t = Thing { holes: holes || r.has(TRUNK_HOLES), ..Thing::new(vertex, pixel, n == NEAR) };
    let coverage = holes && r.has(COVERAGE);
    if coverage {
        r.coverage(t, if n == NEAR { first } else { c"base_atoc" });
        r.end();
    }
    r.thing(t);
    r.mark();
    wind(r);
    if branch && r.has(BRANCH_BACKS) {
        r.cull(cull::NONE);
    }
    if coverage {
        r.where_drawn();
    }
    r.end();
}

// ---- Models ---------------------------------------------------------------------------------------------

/// `CBlender_deffer_model`, solid
fn model(r: &mut Recorder, holes: bool, triangles: u32) {
    match r.number() {
        n @ (NEAR | FAR) => {
            let thing = Thing { holes, triangles, ..Thing::new(c"model", c"base", n == NEAR) };
            let coverage = holes && r.has(COVERAGE);
            if coverage {
                r.coverage(thing, c"base_atoc");
                r.end();
            }
            if n == NEAR && r.has(HANDS) {
                r.thing(Thing { vertex: c"model_hud", pixel: c"base_hud", ..thing });
                r.textures(&[HANDS_RAIN]);
            } else {
                r.thing(thing);
            }
            r.mark();
            if coverage {
                r.where_drawn();
            }
            r.end();
        }
        SHADOW_MAP if holes => r.shadow(Pass::solid(c"shadow_direct_model_aref", c"shadow_direct_base_aref").holes(220)),
        SHADOW_MAP => r.shadow(Pass::solid(c"shadow_direct_model", c"dumb")),
        _ => {}
    }
}
/// The same, drawn over what is behind it
fn glass_model(r: &mut Recorder, alpha: u32) {
    if r.number() <= FAR {
        let shader = c"model_def_lq";
        r.pass(Pass::seen(shader, shader).fog().blend(blend::ALPHA, blend::REST).holes(alpha));
        r.texture_given(c"s_base", 0);
        r.sampler(BASE);
        r.end();
    }
}

/// `CBlender_Model_EbB`
fn model_mirror(r: &mut Recorder) {
    match r.number() {
        n @ (NEAR | FAR) => {
            if n == NEAR && r.has(HANDS) {
                r.thing(Thing::new(c"model_hud", c"base_hud", true));
                r.textures(&[HANDS_RAIN]);
            } else {
                r.thing(Thing::new(c"model", c"base", n == NEAR));
            }
            r.mark();
            r.end();
        }
        SHADOW_MAP => r.shadow(Pass::solid(c"shadow_direct_model", c"dumb")),
        _ => {}
    }
}
fn model_glass(r: &mut Recorder, sky: &CStr) {
    if r.number() > FAR {
        return;
    }
    let shader = if r.has(GLASS) && !r.has(HANDS) { c"ssfx_glass" } else { c"model_env_lq" };
    r.pass(Pass::seen(shader, shader).fog().blend(blend::ALPHA, blend::REST).holes(0));
    r.texture_given(c"s_base", 0);
    r.texture(c"s_env", sky);
    if r.has(GLASS) {
        r.textures(&[(c"s_accumulator", LIGHT), (c"s_screen", SCENE_COPY), (c"s_glass", c"fx\\glass_normal")]);
    }
    r.samplers(&[BASE, TARGET]);
    r.end();
}

// ---- Flat things ----------------------------------------------------------------------------------------

/// `CBlender_Screen_SET`. `pass`: with all but its shaders and how it mixes
fn screen(r: &mut Recorder, pass: Pass, mix: u32, alpha: u32, clamp: bool, light: bool) {
    // As above, then two that need alpha of the vertices, and some with a larger factor
    const WITH_VERTEX_ALPHA: u32 = 6;
    let vertex = match mix {
        9 => c"stub_notransform_t_m4",
        7 | 8 => c"stub_notransform_t_m2",
        _ => c"stub_notransform_t",
    };
    let pixel = if mix == WITH_VERTEX_ALPHA { c"stub_default_ma" } else { pass.stages.pixel };
    let mut pass = Pass { stages: Stages { vertex, pixel, ..pass.stages }, ..pass };
    let how = match mix {
        6 => Some(Mix::Multiply2),
        7 => Some(Mix::Set),
        8 | 9 => Some(Mix::Blend),
        _ => Mix::new(mix),
    };
    pass.blend = how.and_then(Mix::factors);
    pass.holes = match mix {
        1 | 5 | 8 | 9 => Some(alpha),
        7 => Some(0),
        _ => None,
    };
    r.pass(pass);
    if light {
        r.state(state::LIGHTING, 1);
    }
    base_picture(r, clamp);
    r.end();
}
/// Repeated or not beyond its edges
fn base_picture(r: &mut Recorder, clamp: bool) {
    r.texture_given(c"s_base", 0);
    if let (Some(place), true) = (r.sampler(BASE), clamp) {
        r.address(place, sampling::CLAMP);
    }
}

/// `CBlender_Particle`
fn particle(r: &mut Recorder, mix: u32, clamp: bool) {
    let n = r.number();
    if n > SHADOW_MAP {
        return;
    }
    let shadow = n == SHADOW_MAP;
    // A kind that does not exist keeps the shader of the element before.
    if let Some(mix) = Mix::new(mix) {
        let drawn = Pass::seen(c"particle", c"particle").holes(0);
        // In shadows they make the light darker.
        let darker = |pixel| Pass::seen(c"particle-clip", pixel).blend(blend::OLD_COLOR, blend::ZERO).holes(0);
        r.pass(match (mix, shadow) {
            (Mix::Set, false) => Pass::solid(c"deffer_particle", c"deffer_particle"),
            (Mix::Set, true) => Pass::solid(c"particle", c"particle").holes(200),
            (Mix::Blend, true) => darker(c"particle_s-blend"),
            (Mix::Add, true) => darker(c"particle_s-add"),
            (Mix::Multiply | Mix::Multiply2, true) => darker(c"particle_s-mul"),
            (Mix::AlphaAdd, true) => darker(c"particle_s-aadd"),
            (_, false) => Pass { blend: mix.factors(), ..drawn },
        });
        if shadow && mix == Mix::Set {
            r.colors(NO_COLOR);
        }
    }
    base_picture(r, clamp);
    // They fade where they touch something.
    r.texture(c"s_position", POSITION);
    r.sampler(NEAREST);
    r.end();
}

// ---- C interface, only for rigs: xr_rs_blenders.h of oracle/common/last_layers.sh ----

/// From a part of `shaders.xr`. Null: `problem` is 0 for the shadows of the old renderer, which nothing uses here,
/// 1 if the part is damaged, 2 if this renderer has no such kind.
///
/// # Safety
/// `data` has `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_material_read(data: *const u8, size: u32, problem: &mut u32) -> *mut Material {
    let data = std::slice::from_raw_parts(data, size as usize);
    let shadows = data.starts_with(&class(b"SH_WORLD").to_le_bytes());
    let material = if shadows { Ok(None) } else { Material::read(data) };
    *problem = match material {
        Ok(None) if !shadows => 2,
        Err(_) => 1,
        _ => 0,
    };
    material.ok().flatten().map_or(std::ptr::null_mut(), |m| Box::into_raw(Box::new(m)))
}
/// # Safety
/// `material` is from [`xr_rs_material_read`] or null, and not used again.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_material_delete(material: *mut Material) {
    if !material.is_null() {
        drop(Box::from_raw(material));
    }
}
