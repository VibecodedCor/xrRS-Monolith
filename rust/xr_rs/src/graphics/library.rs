//! Shaders by their names, and all that the renderer keeps for its graphics card: the materials of `shaders.xr`, the `.s` scripts,
//! making a shader of one of those, of an effect of the renderer or of a pass that a mod adds, and what happens to all of it when the
//! screen is made anew or goes. Ported from `CResourceManager` and `ShaderMaker` (`Blender.cpp`).

use super::backend::Renderer;
use super::blenders::bus::Pass as BusPass;
use super::blenders::materials::{xr_rs_material_read, Material};
use super::blenders::recorder::{self, Detail, Done, Found, Recorder};
use super::blenders::Element as Wanted;
use super::constant_table::{Reads, Table};
use super::engine::engine;
use super::geometry;
use super::resources::{names_in, xr_rs_library_delete, xr_rs_library_read, BLENDER};
use super::settings::{self, flags};
use super::shader_code::{self, Code, Stage as Kind};
use super::shader_compile::Macro;
use super::shader_make::OPTIONS;
use super::shaders::{self, Element, Parts, Pass, Shader, Stage, State, TextureList};
use super::shared::{Held, Tables};
use super::target::{self, xr_rs_targets_count};
use super::texture::{xr_rs_texture_bump, xr_rs_texture_detail, xr_rs_texture_steep, xr_rs_texture_usage, xr_rs_textures_forget};
use super::texture_upkeep::necessary;
use super::textures::{xr_rs_texture_get, xr_rs_textures_count, Texture};
use super::values;
use crate::file_system::game;
use crate::scripts::lua::State as Lua;
use crate::scripts::shaders as scripts;
use core::ffi::{c_char, c_void, CStr};
use std::collections::HashMap;
use std::ffi::CString;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What shaders are made of
struct Library {
    materials: HashMap<Vec<u8>, Box<Material>>,
    /// Null before the scripts are there
    lua: *mut Lua,
}
// SAFETY: whoever uses the Lua has the lock.
unsafe impl Send for Library {}
/// Only one thread at a time makes shaders. This lock comes before all others.
static LIBRARY: Mutex<Option<Library>> = Mutex::new(None);
/// Shaders that somebody no longer has, but that draw until the level goes
static PINNED: Mutex<Vec<Held<Shader>>> = Mutex::new(Vec::new());
/// Textures that stay though nobody has them, so that the next level need not load them
static NECESSARY: Mutex<Vec<Held<Texture>>> = Mutex::new(Vec::new());
// SAFETY: any thread may count.
unsafe impl<T: super::shared::Counted> Send for Held<T> {}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes the objects of a shader while a [`Recorder`] says what is in it
struct Maker {
    lua: *mut Lua,
    /// Of a pixel, for shaders of one sample only
    sample: i32,
    /// Of the pass. What the next one does not say stays.
    parts: Parts,
    reads: Reads,
    /// `reads` are those of the pass that is made now, which is not finished.
    begun: bool,
    /// What the next shaders are compiled with
    options: Vec<Macro>,
    /// Of the element
    passes: Vec<Held<Pass>>,
    /// The last one that was asked for its bumps
    bumps: Held<Texture>,
    elements: [Held<Element>; 6],
}

unsafe fn of<'a>(to: *mut c_void) -> &'a mut Maker {
    &mut *to.cast()
}
unsafe extern "C-unwind" fn begin(to: *mut c_void) {
    of(to).reads.clear();
    of(to).begun = true;
}
unsafe extern "C-unwind" fn shader(to: *mut c_void, kind: u32, name: *const c_char) {
    let m = of(to);
    let Some(kind) = Kind::of(kind as u8) else { return engine().stop("unknown kind of shader") };
    let code = shader_code::get(kind, CStr::from_ptr(name), m.sample, &m.options);
    if let Some(code) = code.get() {
        m.reads.merge(&code.reads);
    }
    m.parts.codes[kind as usize] = code;
}
unsafe extern "C-unwind" fn compile_with(to: *mut c_void, options: u32) {
    let all = &mut of(to).options;
    if options == 0 {
        all.clear();
    }
    all.extend(OPTIONS.iter().enumerate().filter(|(i, _)| options >> i & 1 != 0).map(|(_, (_, name))| Macro::one(name)));
}
unsafe extern "C-unwind" fn find(to: *mut c_void, name: *const c_char, found: *mut Found) -> u32 {
    let m = of(to);
    // An element that begins no pass of its own goes on with that of the one before.
    let reads = if m.begun { Some(&m.reads) } else { m.parts.constants.get().map(Table::reads) };
    let Some(c) = reads.and_then(|reads| reads.get(CStr::from_ptr(name))) else { return 0 };
    *found = Found { kind: c.kind.into(), place: c.place().into(), dimension: c.dimension.into(), returns: c.return_type.into(), components: c.components.into() };
    1
}
unsafe extern "C-unwind" fn fog(to: *mut c_void) {
    let all = &of(to).reads.constants;
    values::xr_rs_values_map_fog(engine().text_at as u32, all.as_ptr().cast(), all.len() as u32);
}
unsafe fn texture(name: *const c_char) -> Held<Texture> {
    Held::over(xr_rs_texture_get((engine().textures)(), name))
}
unsafe extern "C" fn has_picture(to: *mut c_void, place: u32) -> u32 {
    (*to.cast::<Vec<Stage>>()).iter().any(|s| s.place == place).into()
}
unsafe extern "C" fn picture(to: *mut c_void, place: u32, name: *const c_char) {
    (*to.cast::<Vec<Stage>>()).push(Stage { place, texture: texture(name) });
}
unsafe extern "C-unwind" fn finish(to: *mut c_void, done: &Done) {
    let m = of(to);
    let engine = engine();
    let mut textures: Vec<Stage> = done.pictures().iter().map(|p| Stage { place: p.place, texture: texture(p.picture) }).collect();
    if std::mem::take(&mut m.begun) {
        let host = values::Host {
            pass: (&raw mut textures).cast(),
            named: values::NAMED.as_ptr(),
            named_count: values::NAMED.len() as u32,
            text_at: engine.text_at as u32,
            refuse: engine.refuse,
            declare: engine.declare,
            has_picture,
            picture,
        };
        let reads = std::mem::take(&mut m.reads);
        values::xr_rs_values_map(&host, reads.constants.as_ptr().cast(), reads.constants.len() as u32, done.scale);
        m.parts.constants = reads.into_table();
    }
    m.parts.state = State::of(done.settings());
    m.parts.textures = TextureList::of(textures);
    if m.passes.len() == 2 {
        let name = m.parts.codes[Kind::Pixel as usize].get().map_or(c"", Code::name);
        return engine.say(format!("! A shader has more than 2 passes: '{}' is left out", name.to_string_lossy()));
    }
    m.passes.push(Pass::of(m.parts.clone()));
}
unsafe extern "C-unwind" fn element(to: *mut c_void, number: u32, wanted: &Wanted) {
    let m = of(to);
    m.elements[number as usize] = Element::of(wanted.flags(), std::mem::take(&mut m.passes));
}
unsafe extern "C-unwind" fn water(to: *mut c_void) {
    Element::becomes_water(&of(to).elements[0]);
}
unsafe extern "C-unwind" fn bump(to: *mut c_void, picture: *const c_char) -> *const c_char {
    if *picture == 0 {
        return null();
    }
    let bumps = &mut of(to).bumps;
    *bumps = texture(picture);
    bumps.get().map_or(null(), |t| t.bump).as_ref().filter(|&&first| first != 0).map_or(null(), |first| first)
}
unsafe extern "C-unwind" fn has_file(_: *mut c_void, picture: *const c_char) -> u32 {
    game::files().exists(Some(c"$game_textures$"), &[CStr::from_ptr(picture).to_bytes(), b".dds"].concat()).into()
}
unsafe extern "C-unwind" fn has_script(to: *mut c_void, script: *const c_char, function: *const c_char) -> u32 {
    scripts::has_function(of(to).lua, CStr::from_ptr(script), CStr::from_ptr(function)).into()
}
unsafe extern "C-unwind" fn script(to: *mut c_void, script: *const c_char, function: *const c_char, recorder: *mut c_void, pictures: &[*const c_char; 3]) {
    scripts::run(of(to).lua, CStr::from_ptr(script), CStr::from_ptr(function), recorder.cast::<Recorder>(), pictures);
}
unsafe extern "C-unwind" fn fatal(what: *const c_char) {
    engine().stop(CStr::from_ptr(what).to_bytes());
}

/// `textures`: names with commas between them. `hands`: for something that the player holds. `say` tells the recorder what is in it.
unsafe fn make(library: &Library, textures: *const c_char, hands: bool, sample: i32, say: impl FnOnce(&recorder::Host)) -> Held<Shader> {
    use super::blenders::options as bit;
    let names = if textures.is_null() { b"" } else { CStr::from_ptr(textures).to_bytes() };
    let names: Vec<CString> = names_in(names).map(|n| CString::new(n.to_ascii_lowercase()).unwrap_or_default()).collect();
    let pictures: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();

    let o = engine().options();
    let set = |flags: &crate::text_and_console::settings::Setting<u32>, flag: u32| flags.get() & flag != 0;
    let options = [
        (o.ssfx.is_24, bit::SSFX_24),
        (o.ssfx.terrain, bit::TERRAIN),
        (o.ssfx.glass, bit::GLASS),
        (o.ssfx.branches, bit::BRANCHES),
        (true, bit::BLEND_LIGHT),
        (o.dx10_msaa, bit::MSAA),
        (o.dx10_msaa_alphatest == 1, bit::COVERAGE),
        (o.dx11_enable_tessellation, bit::TESSELLATION),
        (set(&settings::ps_r2_ls_flags, flags::R2FLAG_TERRAIN_PREPASS), bit::GROUND_FIRST),
        (set(&settings::ps_r2_ls_flags_ext, flags::R2FLAGEXT_WIREFRAME), bit::WIREFRAME),
        (settings::trees_trunk_alphamask.get() != 0, bit::TRUNK_HOLES),
        (settings::trees_branches_cullmode.get() != 0, bit::BRANCH_BACKS),
        (hands, bit::HANDS),
        (o.advancedpp && set(&settings::ps_r2_ls_flags, flags::R2FLAG_DETAIL_BUMP), bit::DETAIL_BUMPS_ALLOWED),
    ];
    let mut maker = Maker {
        lua: library.lua,
        sample,
        parts: Parts::default(),
        reads: Reads::default(),
        begun: false,
        options: Vec::new(),
        passes: Vec::new(),
        bumps: Held::NONE,
        elements: Default::default(),
    };
    let host = recorder::Host {
        to: (&raw mut maker).cast(),
        begin,
        shader,
        compile_with,
        find,
        fog,
        finish,
        element,
        water,
        detail: xr_rs_texture_detail as unsafe extern "C-unwind" fn(*mut c_void, *const c_char, *mut Detail) -> u32,
        usage: xr_rs_texture_usage,
        steep: xr_rs_texture_steep,
        bump,
        detail_bump: xr_rs_texture_bump,
        has_file,
        has_script,
        script,
        fatal,
        pictures: pictures.as_ptr(),
        picture_count: pictures.len() as u32,
        options: options.iter().filter(|(is, _)| *is).fold(0, |all, (_, bit)| all | bit),
    };
    say(&host);
    Shader::of(std::mem::take(&mut maker.elements))
}
/// What is made now is for the hands of the player, and Screen Space Shaders wants to know that.
unsafe fn for_hands() -> bool {
    engine().in_hands() && engine().options().ssfx.core
}

/// The name of the script of a shader
fn script_name(shader: &CStr) -> CString {
    CString::new(shader.to_bytes().iter().map(|&c| if c == b'\\' { b'_' } else { c }).collect::<Vec<_>>()).unwrap_or_default()
}
unsafe fn from_script(library: &Library, name: &CStr, textures: *const c_char) -> Option<Held<Shader>> {
    let name = script_name(name);
    let has = |function: &CStr| !library.lua.is_null() && scripts::has_function(library.lua, &name, function);
    (has(c"normal") || has(c"l_special")).then(|| make(library, textures, false, -1, |host| recorder::xr_rs_shader_from_script(host, name.as_ptr())))
}
unsafe fn from_library(library: &Library, name: &CStr, textures: *const c_char) -> Option<Held<Shader>> {
    let Some(material) = library.materials.get(name.to_bytes()) else {
        engine().say(format!("DX10: Shader '{}' not found in library.", name.to_string_lossy()));
        return None;
    };
    Some(make(library, textures, for_hands(), -1, |host| recorder::xr_rs_shader_from_material(host, material)))
}

fn with<R>(what: impl FnOnce(&Library) -> R) -> R {
    let mut library = lock(&LIBRARY);
    what(library.get_or_insert_with(|| Library { materials: HashMap::new(), lua: null_mut() }))
}

// ---- When the graphics card, the screen or a level comes and goes ------------------------------------------------

unsafe fn read_materials(file: &[u8]) -> HashMap<Vec<u8>, Box<Material>> {
    let engine = engine();
    let mut all = HashMap::new();
    let (mut parts, mut count, mut whole) = (null(), 0, 0);
    let library = xr_rs_library_read(file.as_ptr(), file.len() as u32, &mut parts, &mut count, &mut whole);
    let list = if count == 0 { &[] } else { std::slice::from_raw_parts(parts, count as usize) };
    for part in list.iter().filter(|p| p.kind == BLENDER) {
        let name = CStr::from_ptr(part.name.cast());
        let mut problem = 0;
        let material = xr_rs_material_read(part.data, part.size, &mut problem);
        let shown = name.to_string_lossy();
        if material.is_null() {
            match problem {
                0 => {}
                2 => engine.say(format!("! Renderer doesn't support blender '{shown}'")),
                _ => engine.say(format!("! Shader '{shown}' is damaged and was left out")),
            }
            continue;
        }
        let material = Box::from_raw(material);
        if !material.is_of_this_version() {
            engine.say(format!("! Version conflict in shader '{shown}'"));
        }
        if all.insert(name.to_bytes().to_vec(), material).is_some() {
            engine.stop("shader.xr - found duplicate name!!!");
        }
    }
    if whole == 0 {
        engine.say(format!("! shaders.xr is damaged: {count} parts of it were read"));
    }
    xr_rs_library_delete(library);
    all
}
/// Reads the materials and the scripts. `file`: the whole path of `shaders.xr`
/// # Safety
/// It ends with a zero, and there is no library now.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shaders_open(file: *const c_char) {
    let path = CStr::from_ptr(file).to_bytes();
    let Some(file) = game::files().open(path) else { return engine().stop([b"there is no " as &[u8], path].concat()) };
    if file.starts_with(b"shENGINE") {
        return engine().stop("Unsupported blender library. Compressed?");
    }
    let lua = scripts::open();
    let materials = read_materials(&file);
    *lock(&LIBRARY) = Some(Library { materials, lua });
}
/// The graphics card goes.
/// # Safety
/// Nobody draws or loads.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shaders_close() {
    xr_rs_shaders_unpin();
    xr_rs_textures_forget();
    if let Some(library) = lock(&LIBRARY).take() {
        if !library.lua.is_null() {
            (engine().close_lua)(library.lua);
        }
    }
}
/// The screen is made anew: what hangs on it goes, from here to [`xr_rs_shaders_after_reset`].
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shaders_before_reset(targets: &target::Host) {
    shaders::states_go();
    target::xr_rs_targets_before_reset(targets);
    Renderer::game().free_buffers();
}
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shaders_after_reset(targets: &target::Host) {
    geometry::new_streams();
    target::xr_rs_targets_after_reset(targets);
    shaders::states_again();
}
/// Keeps a shader that somebody is about to give back, as something may still draw with it, until the level goes.
/// # Safety
/// It is a living one.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_pin(shader: *mut Shader) {
    let mut pinned = lock(&PINNED);
    if !pinned.iter().any(|p| p.at() == shader) {
        pinned.push(Held::of(shader));
    }
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_shaders_unpin() {
    let pinned = std::mem::take(&mut *lock(&PINNED));
    drop(pinned);
}
/// Keeps the textures of things, which the next level needs too.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_textures_keep_necessary() {
    let mut kept = lock(&NECESSARY);
    if kept.is_empty() {
        *kept = necessary();
    }
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_textures_drop_necessary() {
    let kept = std::mem::take(&mut *lock(&NECESSARY));
    drop(kept);
}

extern "C-unwind" fn tell(references: u32, name: *const c_char) {
    // SAFETY: a name of a texture or target
    engine().say(format!("*        : {references:3}: {}", unsafe { CStr::from_ptr(name) }.to_string_lossy()));
}
/// Writes into the log how much there is of everything, and with `all` what.
/// # Safety
/// C++ gave the engine.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shaders_dump(all: bool) {
    let say = |what: &str, count: usize| engine().say(format!("* RM_Dump: {what}: {count}"));
    let each = all.then_some(tell as extern "C-unwind" fn(u32, *const c_char));
    say("textures  ", xr_rs_textures_count(None) as usize);
    if all {
        xr_rs_textures_count(each);
    }
    say("rtargets  ", xr_rs_targets_count(None) as usize);
    if all {
        xr_rs_targets_count(each);
    }
    for (what, kind) in [("vs        ", Kind::Vertex), ("ps        ", Kind::Pixel)] {
        let codes: Vec<(u32, CString)> = Tables::with(|t| {
            let count = |e: &super::resources::Entry| (*(e.thing() as *const Code)).uses();
            t.codes[kind as usize].all().map(|e| (count(e), CString::new(e.name()).unwrap_or_default())).collect()
        });
        say(what, codes.len());
        if all {
            codes.iter().for_each(|(count, name)| tell(*count, name.as_ptr()));
        }
    }
    let counts = Tables::with(|t| {
        [("dcl       ", &t.declarations), ("states    ", &t.states), ("tex_list  ", &t.lists), ("v_passes  ", &t.passes), ("v_elements", &t.elements), ("v_shaders ", &t.shaders)]
            .map(|(what, list)| (what, list.count()))
    });
    counts.iter().for_each(|(what, count)| say(what, *count));
}

// ---- C interface, only for rigs: xr_rs_shaders.h of oracle/common/last_layers.sh ----
// All that these return is counted for the caller. Names end with a zero.

/// That of a script, else that of the library, else a stub. `textures`: names with commas between them, or null
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_get(name: *const c_char, textures: *const c_char) -> *mut Shader {
    let name = CStr::from_ptr(name);
    with(|library| {
        let made = from_script(library, name, textures).or_else(|| from_library(library, name, textures)).or_else(|| from_script(library, c"stub_default", textures));
        if made.is_none() {
            engine().stop("Can't find stub_default.s");
        }
        made.unwrap_or_default().give()
    })
}
/// One of the renderer's own, see `blenders/effects.rs`. `sample`: of a pixel, for its own shader. -1: for all of them
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_effect(effect: u32, sample: i32, textures: *const c_char) -> *mut Shader {
    with(|library| {
        make(library, textures, for_hands(), sample, |host| {
            if recorder::xr_rs_shader_from_effect(host, effect, sample) == 0 {
                engine().stop("there is no such effect");
            }
        })
        .give()
    })
}
/// One that a mod adds
/// # Safety
/// All that `pass` points to is valid.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_shader_bus(pass: &mut BusPass) -> *mut Shader {
    with(|library| make(library, null(), for_hands(), -1, |host| recorder::xr_rs_shader_from_bus(host, pass)).give())
}
/// A pixel shader alone
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_code_pixel(name: *const c_char) -> *mut Code {
    with(|_| shader_code::get(Kind::Pixel, CStr::from_ptr(name), -1, &[]).give())
}
/// Tells the constants of the shaders that come into use now their values.
/// # Safety
/// The table is a living one. Only the thread that draws does this.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_constants_tell(table: *const Table) {
    let all = (*table).constants();
    values::xr_rs_values_tell((*(engine().world)()).with_settings(), all.as_ptr(), all.len() as u32);
}
