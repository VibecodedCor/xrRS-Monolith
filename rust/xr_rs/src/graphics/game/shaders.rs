//! What making shaders asks of the engine ([`Engine`]), and where the engine keeps what shaders are told ([`World`]).

use super::face;
use super::screen::{log, screen, Shared};
use super::textures::host as textures;
use super::Stays;
use crate::core_math::ffi::shader_checksum;
use crate::crash;
use crate::engine_core::files::write_whole;
use crate::engine_core::texts::{xr_rs_text_dock, SharedText};
use crate::engine_device::data;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::{Answer, Id};
use crate::gpu::dx11::reflection::Reflection;
use crate::graphics::backend::{self, Renderer};
use crate::graphics::constant_table::{xr_rs_constant_of, xr_rs_numbers_unused, Name};
use crate::graphics::engine::{xr_rs_shader_engine, Engine, Job};
use crate::graphics::shader_compile::{xr_rs_shader_compile, Blob, Host, Includer, Macro, Owned};
use crate::graphics::library::xr_rs_constants_tell;
use crate::graphics::values::{self, Calls, Frame, Lane, Options, Row, World};
use crate::scripts::{bind::registry, lua::State};
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_declare, xr_rs_sb_reads, xr_rs_sb_refuse_name};
use crate::shader_bus_lanes;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::mem::{offset_of, zeroed, MaybeUninit};
use core::ptr::{null, null_mut};
use std::sync::OnceLock;

// The compiler of shaders, Lua and what the game adds to that
extern "system" {
    fn D3DCompile(
        text: *const u8, size: usize, name: *const c_char, defines: *const Macro, include: *const Includer, entry: *const c_char, target: *const c_char, flags: u32, effect: u32,
        code: *mut Blob, errors: *mut Blob,
    ) -> Answer;
    fn D3DReflect(code: *const c_void, size: usize, id: *const Id, to: *mut Reflection) -> Answer;
    fn D3DGetInputSignatureBlob(code: *const c_void, size: usize, to: *mut Object) -> Answer;
    fn D3DDisassemble(code: *const c_void, size: usize, flags: u32, comment: *const c_char, to: *mut Blob) -> Answer;
}
extern "C-unwind" {
    fn luaL_newstate() -> *mut State;
    fn lua_close(l: *mut State);
    fn luaopen_base(l: *mut State) -> c_int;
    fn luaopen_table(l: *mut State) -> c_int;
    fn luaopen_string(l: *mut State) -> c_int;
    fn luaopen_math(l: *mut State) -> c_int;
    fn luaopen_jit(l: *mut State) -> c_int;
}
from_cpp! {
    "?luaopen_lua_extensions@@YAHPEAUlua_State@@_N@Z" fn open_extensions(l: *mut State, is_debug: bool) -> c_int;
}

/// `version` in `src/xrEngine/shader_bus.h`: a shader that was compiled for another one is compiled anew.
const BUS_VERSION: i32 = 8;

unsafe extern "C-unwind" fn write(name: *const c_char, head: *const u32, heads: u32, code: *const u8, size: u32) {
    let head = core::slice::from_raw_parts(head.cast::<u8>(), heads as usize * 4);
    let code = if size == 0 { &[] } else { core::slice::from_raw_parts(code, size as usize) };
    write_whole(CStr::from_ptr(name).to_bytes(), false, &[head, code].concat());
}
unsafe extern "C-unwind" fn source_checksum(text: *const u8, size: u32) -> u32 {
    shader_checksum(text, size, c"r3\\".as_ptr())
}
unsafe extern "C-unwind" fn compile(
    job: &Job, flags: u32, defines: *const Macro, include: *const Includer, target: *const c_char, code: *mut Blob, errors: *mut Blob,
) -> Answer {
    D3DCompile(job.text, job.size as usize, c"".as_ptr(), defines, include, job.entry, target, flags, 0, code, errors)
}
unsafe extern "C" fn bus_version() -> i32 {
    BUS_VERSION
}
static COMPILER: Host = Host { write, source_checksum, compile, bus_version };

unsafe extern "C-unwind" fn make(job: &Job) -> Answer {
    xr_rs_shader_compile(&COMPILER, job)
}
/// Writes a shader into a file that people can read
unsafe extern "C-unwind" fn show(kind: u32, name: *const c_char, code: *const c_void, size: usize) {
    let mut text = Owned::NONE;
    D3DDisassemble(code, size, 0, null(), &mut text.0);
    if !text.is_some() {
        return;
    }
    let end: &[u8] = match kind as u8 {
        b'v' => b".vs",
        b'p' => b".ps",
        _ => b".gs",
    };
    let name = [b"disasm\\", CStr::from_ptr(name).to_bytes(), end].concat();
    let path = crate::file_system::game::files().path_in(c"$logs$", &name);
    write_whole(&path, false, text.bytes());
}

unsafe extern "C" fn hands() -> bool {
    crate::graphics::models_of_hands::are_read()
}
unsafe extern "C" fn entry(text: *const c_char) -> *const u8 {
    xr_rs_text_dock(text).cast()
}
unsafe extern "C" fn name(text: *const c_char, to: *mut Name) {
    to.write_bytes(0, 1);
    (*to.cast::<SharedText>()).set((!text.is_null()).then(|| CStr::from_ptr(text).to_bytes()));
}
unsafe extern "C" fn reflect(code: *const c_void, size: usize, to: *mut Reflection) -> Answer {
    const REFLECTION: Id = [0x8D53_6CA1, 0x4956_0CCA, 0x6978_37A8, 0x8455_7563];
    D3DReflect(code, size, &REFLECTION, to)
}
unsafe extern "C-unwind" fn signature(code: *const c_void, size: usize) -> Object {
    let mut to = null_mut();
    D3DGetInputSignatureBlob(code, size, &mut to);
    to
}
unsafe extern "C" fn refuse(name: *const c_char, why: *const c_char) {
    xr_rs_sb_refuse_name(bus::game(), name, why);
}
unsafe extern "C" fn declare(name: *const c_char, rows: u32, whole: u32, to: *mut Lane) -> u32 {
    let lane = xr_rs_sb_declare(bus::game(), name, rows, u8::from(whole != 0));
    if lane.is_null() {
        return 0;
    }
    to.write(Lane { lane: lane.cast(), value: (&raw const (*lane).bound).cast(), told: &raw mut (*lane).bound_frame });
    1
}
unsafe extern "C" fn count_picture(name: *const c_char, there: bool) {
    xr_rs_sb_reads(bus::game(), name, there);
}

/// A new Lua with its libraries
unsafe extern "C-unwind" fn open_lua() -> *mut State {
    let l = luaL_newstate();
    if !l.is_null() {
        for open in [luaopen_base, luaopen_table, luaopen_string, luaopen_math, luaopen_jit] {
            open(l);
        }
        open_extensions(l, false);
        registry::open(l);
    }
    l
}
unsafe extern "C-unwind" fn close_lua(l: *mut State) {
    lua_close(l);
}

unsafe extern "C" fn level() -> *const c_char {
    crate::the_level::name()
}
unsafe extern "C-unwind" fn say(text: *const c_char) {
    log(text);
}
unsafe extern "C-unwind" fn fatal(what: *const c_char, answer: Answer) {
    crash::fatal(format!("{} ({answer:#010x})", CStr::from_ptr(what).to_string_lossy()));
}
unsafe extern "C-unwind" fn quit(why: *const c_char) {
    crash::leave(CStr::from_ptr(why).to_bytes());
}

/// Before the first shader
pub(super) fn begin() {
    static ALL: OnceLock<Shared<Engine>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        Shared(Engine {
            screen: screen(),
            options: super::options(),
            hands,
            textures,
            text_at: offset_of!(crate::configs::StrValue, text),
            entry,
            name,
            reflect,
            signature,
            compile: make,
            show,
            refuse,
            declare,
            count_picture,
            world,
            open_lua,
            close_lua,
            level,
            log: say,
            fatal,
            quit,
        })
    });
    // SAFETY: it stays.
    unsafe { xr_rs_shader_engine(&all.0) }
}

// ---- what shaders are told ----

unsafe extern "C" fn is_for_scope() -> u32 {
    face::is_for_scope().into()
}
unsafe extern "C" fn game_time() -> f32 {
    face::now().and_then(|game| game.weather.as_ref()).map_or(0.0, |e| e.game_time())
}
unsafe extern "C" fn alpha(constant: *const u8) {
    Renderer::game().keep_alpha(constant.cast());
}
unsafe extern "C" fn object(constant: *const u8, lane: *mut c_void) {
    Renderer::game().lane(constant.cast(), &*lane.cast::<shader_bus_lanes::Lane>());
}
unsafe extern "C" fn rows(lane: *mut c_void, count: *mut u32) -> *const Row {
    let rows = &*(*lane.cast::<shader_bus_lanes::Lane>()).rows_bound;
    *count = rows.len() as u32;
    rows.as_ptr().cast()
}

/// `world` fills it before anybody reads it.
static WORLD: Stays<MaybeUninit<World>> = Stays::new(MaybeUninit::zeroed());
/// Only the thread that draws, as all that is told
unsafe extern "C-unwind" fn world() -> *mut World {
    if let Some(own) = backend::recorder::world_now() {
        return own;
    }
    let w = WORLD.at().cast::<World>();
    if (*w).constants.is_null() {
        let d = data();
        let (constants, transforms, tree, light, detail) = Renderer::game().told();
        (*w).constants = constants;
        (*w).transforms = transforms;
        (*w).tree = tree.cast();
        (*w).model = light.cast();
        (*w).detail = detail.cast();
        let n = &raw const (*d).numbers;
        (*w).frame = Frame {
            number: &raw const (*d).frame,
            time: &raw const (*d).time.global,
            time_step: &raw const (*d).time.delta,
            position: &raw const (*n).position,
            direction: &raw const (*n).direction,
            top: &raw const (*n).top,
            full: &raw const (*n).full,
            view: &raw const (*n).view,
            view_inverse: face::the().from_view,
            fov: &raw const (*n).fov,
            aspect: &raw const (*n).aspect,
            near: &raw const (*n).near,
            width: &raw const (*d).size[0],
            height: &raw const (*d).size[1],
            real_width: &raw const (*d).real[0],
            real_height: &raw const (*d).real[1],
            scale: &raw const (*d).scale,
            halton: (&raw const (*d).jitter).cast(),
        };
        (*w).calls = Calls { scope: is_for_scope, game_time, alpha, object, rows };
    }
    // Before the first level the game has no persistent part, and shaders then ask for nothing of it.
    match face::now() {
        Some(game) if !game.weather.is_null() => {
            let e = &*game.weather;
            let (weather, [look, extra]) = e.for_shaders();
            (*w).game = values::Game {
                weather,
                look: look as u32,
                extra: extra as u32,
                wetness: e.wetness(),
                wind: (&raw const *e.wind_anim()).cast(),
                scripts: game.scripts.cast(),
                actor: game.player,
                pda: game.pda,
            };
        }
        _ => (*w).game = zeroed(),
    }
    let o = &*super::options();
    (*w).options = Options { shadow_size: o.smapsize, hdr: o.dx11_hdr10.into(), smooth: o.ssfx.taa.into(), ssfx_24: o.ssfx.is_24.into() };
    w
}

// ---- drawing ----

unsafe extern "C-unwind" fn find(table: *const crate::graphics::constant_table::Table, name: *const c_char) -> *const crate::graphics::constant_table::Constant {
    xr_rs_constant_of(table, name)
}
unsafe extern "C-unwind" fn base_name() -> *const u8 {
    static NAME: OnceLock<usize> = OnceLock::new();
    *NAME.get_or_init(|| entry(c"s_base".as_ptr()) as usize) as *const u8
}
/// Before anything is drawn
pub(super) unsafe fn begin_drawing() {
    static ALL: OnceLock<Shared<backend::Host>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        Shared(backend::Host {
            screen: screen(),
            samplers: super::screen::bound(),
            frame: &raw const (*data()).frame,
            textures,
            tell: xr_rs_constants_tell,
            delete_buffer: xr_rs_numbers_unused,
            find,
            base_name,
        })
    });
    Renderer::game().begins(&all.0);
}
