//! What shaders are told by name: the sun, the fog, the wind, the time, where the camera is, what the settings and
//! the scripts of mods say. A shader that has a constant with one of the names in [`NAMES`] gets its value each time
//! it comes into use.
//!
//! X-Ray had a class for each of them (`R_constant_setup`), in `Blender_Recorder_StandartBinding.cpp`, `r4.cpp`,
//! `TextureDescrManager.cpp` and the material for fog in a box.
//!
//! A constant whose name begins with `bus_` belongs to a lane of the shader bus, which mods fill.

use super::constant_table::{Constant, Load, PICTURE, STAGES};
use super::constants::{Constants, Transforms, Which};
use crate::math::crt::{sinf, tanf};
use crate::math::matrix::WideRows;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Vec2, Vec3, Vec4};
use crate::weather::{Look, MixerExtra};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::slice;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock};

mod settings;
pub(super) use settings::NAMED;

pub(crate) type Row = [f32; 4];

/// How many cells volumes of fog have along each side
const FOG_CELLS: f32 = super::fog::game::CELLS as f32;

/// Where a value comes from
enum Source {
    Row(fn(&mut World) -> Row),
    /// Only one number is written, whatever the constant is
    Number(fn(&World) -> f32),
    Matrix(fn(&World) -> Matrix),
    /// One of the matrices of what is drawn. Follows it.
    Placed(Which),
    /// Whoever draws a tree or a model fills it: the number in [`World::tree`] or [`World::model`]
    Tree(usize),
    Model(usize),
    Detail,
    /// Below which alpha a pixel is left out. Follows the state.
    Alpha,
    /// Four numbers that stay at one place
    Setting(*const Row),
    /// How often a detail picture repeats. The `.thm` files of a level can change it.
    Scale(Cell<f32>),
    Lane(LaneKind, Lane),
}
/// Who gives a constant its value: `R_constant_setup`. Passes are the same only if theirs are, by address. All
/// but those of detail pictures are never freed.
pub struct Setup(Source);
// SAFETY: the pointers in it are to what stays for the whole game. Only the thread that loads and draws uses a scale.
unsafe impl Send for Setup {}
unsafe impl Sync for Setup {}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LaneKind {
    /// One to four numbers
    Row,
    /// The same, and each thing that is drawn can have its own
    Object,
    /// As they are, also numbers without a point
    Rows,
}

// ---- What the engine shows ----------------------------------------------------------------------------------

/// Where the engine keeps what the shaders are told. All pointers are valid for the whole game, except
/// those of [`Game`].
#[repr(C)]
pub struct World {
    pub(crate) constants: *const Constants,
    pub(crate) transforms: *mut Transforms,
    /// `R_tree`, `R_hemi` and `R_LOD`: the constants that whoever draws fills
    pub(crate) tree: *mut [*const u8; 8],
    pub(crate) model: *mut [*const u8; 5],
    pub(crate) detail: *mut *const u8,
    pub(crate) frame: Frame,
    pub(crate) settings: Settings,
    pub(crate) options: Options,
    pub(crate) game: Game,
    pub(crate) calls: Calls,
    /// `cl_eye_PL` and `cl_eye_DL`: where the camera was and looked, and still does a little
    pub(crate) late: [Vec3; 2],
}
/// Of `Device`
#[repr(C)]
pub(crate) struct Frame {
    pub(crate) number: *const u32,
    pub(crate) time: *const f32,
    pub(crate) time_step: *const f32,
    pub(crate) position: *const Vec3,
    pub(crate) direction: *const Vec3,
    pub(crate) top: *const Vec3,
    pub(crate) full: *const Matrix,
    pub(crate) view: *const Matrix,
    pub(crate) view_inverse: *const Matrix,
    pub(crate) fov: *const f32,
    pub(crate) aspect: *const f32,
    pub(crate) near: *const f32,
    /// Of the picture as it is drawn, and as it is shown
    pub(crate) width: *const u32,
    pub(crate) height: *const u32,
    pub(crate) real_width: *const u32,
    pub(crate) real_height: *const u32,
    pub(crate) scale: *const f32,
    /// 72 of them
    pub(crate) halton: *const Vec2,
}
impl Frame {
    /// The camera is that of these numbers.
    pub(crate) unsafe fn camera_from(&mut self, n: *const crate::frame_numbers::FrameNumbers) {
        self.position = &raw const (*n).position;
        self.direction = &raw const (*n).direction;
        self.top = &raw const (*n).top;
        self.full = &raw const (*n).full;
        self.view = &raw const (*n).view;
        self.fov = &raw const (*n).fov;
        self.aspect = &raw const (*n).aspect;
        self.near = &raw const (*n).near;
    }
}
/// Of the console. The ones whose four numbers are given as they are come by name: [`Named`].
#[repr(C)]
struct Settings {
    scope_late: *const f32,
    /// `scope_scrollpower`, `scope_innerblur`, `scope_outerblur`, `scope_brightness`
    scope_1: [*const f32; 4],
    /// `scope_ca`, `scope_fog_attack`, `scope_fog_mattack`, `scope_fog_travel`
    scope_2: [*const f32; 4],
    /// `scope_radius`, `scope_fog_radius`, `scope_fog_sharp`
    scope_3: [*const f32; 3],
    mark: *const i32,
    marks: *const i32,
    heat: *const i32,
    heat_steps: *const Row,
    heat_blurring: *const Row,
    heat_mode: *const f32,
    exposure: *const f32,
    gamma: *const f32,
    saturation: *const f32,
    grading: *const Vec3,
    weapon_dof: *const f32,
    underground: *const i32,
    gloss_range: *const Vec3,
    gloss: *const f32,
    shadow_bias: *const Vec3,
    hands_hemi: *const f32,
    bloom_of_weather: *const i32,
    bloom: *const Row,
    larger: *const i32,
    /// `ps_ssfx_taa`
    smooth: *const Row,
    ice_far: *const Vec3,
    /// `r__dtex_range`, `r_dtex_range`
    detail_range: *const f32,
    bump_range: *const f32,
    bump_height: *const f32,
    hdr: Hdr,
}
/// `ps_r4_hdr10_`
#[repr(C)]
struct Hdr {
    white: *const f32,
    interface: *const f32,
    pda_intensity: *const f32,
    pda: *const i32,
    colors: *const i32,
    tone: *const i32,
    tone_mode: *const i32,
    exposure: *const f32,
    contrast: *const f32,
    contrast_middle: *const f32,
    saturation: *const f32,
    brightness: *const f32,
    gamma: *const f32,
    interface_saturation: *const f32,
    bloom: *const i32,
    bloom_blur: *const f32,
    bloom_intensity: *const f32,
    flare_from: *const f32,
    flare_power: *const f32,
    ghosts: *const i32,
    ghosts_apart: *const f32,
    flare_falloff: *const f32,
    halo_scale: *const f32,
    halo_colors: *const f32,
    ghost_colors: *const f32,
    flare_blur: *const f32,
    ghost_intensity: *const f32,
    halo_intensity: *const f32,
    lens: *const Vec3,
    sun: *const i32,
    sun_intensity: *const f32,
    sun_inner: *const f32,
    sun_outer: *const f32,
    /// Dawn from and to, dusk from and to
    sun_times: [*const f32; 4],
}
/// Of the renderer
#[repr(C)]
pub(crate) struct Options {
    pub(crate) shadow_size: u32,
    pub(crate) hdr: u32,
    /// Can edges be smoothed over several pictures?
    pub(crate) smooth: u32,
    /// Screen Space Shaders 24
    pub(crate) ssfx_24: u32,
}
/// Of `g_pGamePersistent`, which is a new one with each game
#[repr(C)]
pub(crate) struct Game {
    /// `CurrentEnv`
    pub(crate) weather: *const *const u8,
    /// In that, in bytes: a [`Look`] and a [`MixerExtra`]
    pub(crate) look: u32,
    pub(crate) extra: u32,
    pub(crate) wetness: *const f32,
    pub(crate) wind: *const Row,
    pub(crate) scripts: *const *const Scripts,
    /// `actor_data`
    pub(crate) actor: *const Actor,
    /// `pda_shader_data`
    pub(crate) pda: *const [f32; 3],
}
#[repr(C)]
pub(crate) struct Actor {
    /// Health, stamina, bleeding
    pub(crate) state: [f32; 3],
    helmet: i32,
}
/// `ShadersExternalData`
#[repr(C)]
pub(crate) struct Scripts {
    pub(crate) matrix: Matrix,
    pub(crate) hands: Row,
    pub(crate) hands_fov: Row,
    pub(crate) mode: Row,
}
#[repr(C)]
pub(crate) struct Calls {
    /// Is this the picture of a scope?
    pub(crate) scope: unsafe extern "C" fn() -> u32,
    pub(crate) game_time: unsafe extern "C" fn() -> f32,
    pub(crate) alpha: unsafe extern "C" fn(*const u8),
    /// Gives a constant the lane's value, and that of each thing when it is drawn
    pub(crate) object: unsafe extern "C" fn(*const u8, *mut c_void),
    /// The rows of a lane, null if it has one only
    pub(crate) rows: unsafe extern "C" fn(*mut c_void, *mut u32) -> *const Row,
}
/// `XrRsLane`: of a lane of the shader bus. They are never removed.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Lane {
    pub(crate) lane: *mut c_void,
    pub(crate) value: *const Row,
    /// The last frame in which a shader got it
    pub(crate) told: *mut u32,
}
/// `XrRsNamed`: four numbers that are given as they are
#[repr(C)]
pub struct Named {
    name: *const c_char,
    row: *const Row,
}
// SAFETY: a setting stays where it is, and only the thread that draws reads it here.
unsafe impl Sync for Named {}

const _: () = assert!(size_of::<World>() == 904 && size_of::<Lane>() == 24 && size_of::<Named>() == 16 && size_of::<Host>() == 56);

/// Reads through a pointer of the engine
macro_rules! get {
    ($p:expr) => {
        // SAFETY: `World` says so. The engine has all of them before it makes a shader.
        unsafe { $p.read() }
    };
}

impl World {
    fn look(&self) -> &Look {
        let weather = get!(self.game.weather);
        // SAFETY: as above
        unsafe { &*weather.add(self.game.look as usize).cast() }
    }
    fn extra(&self) -> &MixerExtra {
        let weather = get!(self.game.weather);
        // SAFETY: as above
        unsafe { &*weather.add(self.game.extra as usize).cast() }
    }
    fn scripts(&self) -> &Scripts {
        let scripts = get!(self.game.scripts);
        // SAFETY: as above
        unsafe { &*scripts }
    }
    fn transforms(&self) -> &Transforms {
        // SAFETY: as above
        unsafe { &*self.transforms }
    }
    /// The game keeps its settings here in Rust, so C++ leaves them out.
    pub(super) fn with_settings(&mut self) -> &mut Self {
        if self.settings.scope_late.is_null() {
            self.settings = settings::SETTINGS;
        }
        self
    }
    fn drawn(&self) -> [f32; 2] {
        [get!(self.frame.width) as f32, get!(self.frame.height) as f32]
    }
    /// `Fvector::lerp`, with what is left of the pictures before
    fn follow(&mut self, which: usize, to: Vec3) -> Vec3 {
        let part = get!(self.settings.scope_late);
        let rest = 1.0 - part;
        let was = self.late[which];
        self.late[which] = Vec3::new(was.x * rest + to.x * part, was.y * rest + to.y * part, was.z * rest + to.z * part);
        self.late[which]
    }
    /// Tells a constant its value.
    ///
    /// # Safety
    /// The constant is a `R_constant`, and the buffers it names are there.
    unsafe fn tell(&mut self, setup: &Setup, constant: *const u8) {
        let to = &*self.constants;
        match &setup.0 {
            Source::Row(value) => {
                let row = value(self);
                to.set_row(constant, row);
            }
            Source::Setting(row) => to.set_row(constant, row.read()),
            Source::Number(value) => to.set_number(constant, value(self)),
            Source::Matrix(value) => to.set(constant, &WideRows::of(&value(self))),
            Source::Placed(which) => (*self.transforms).keep(*which, constant, to),
            Source::Tree(i) => (*self.tree)[*i] = constant,
            Source::Model(i) => (*self.model)[*i] = constant,
            Source::Detail => self.detail.write(constant),
            Source::Alpha => (self.calls.alpha)(constant),
            Source::Scale(by) => to.set_row(constant, [by.get(), by.get(), by.get(), 1.0 / self.settings.detail_range.read()]),
            Source::Lane(kind, lane) => {
                lane.told.write(self.frame.number.read());
                match kind {
                    LaneKind::Row => to.set_row(constant, lane.value.read()),
                    LaneKind::Object => (self.calls.object)(constant, lane.lane),
                    LaneKind::Rows => {
                        let mut count = 0;
                        let rows = (self.calls.rows)(lane.lane, &mut count);
                        let rows = if count == 0 { slice::from_raw_parts(lane.value, 1) } else { slice::from_raw_parts(rows, count as usize) };
                        to.set_rows(constant, rows);
                    }
                }
            }
        }
    }
}

// ---- The values ---------------------------------------------------------------------------------------------

const DAY: f32 = 86400.0;

fn point(v: Vec3, w: f32) -> Row {
    [v.x, v.y, v.z, w]
}
fn one(x: f32) -> Row {
    [x, 0.0, 0.0, 0.0]
}
fn same(x: f32) -> Row {
    [x, x, x, 0.0]
}
/// A size, and that of a pixel
fn size([w, h]: [f32; 2]) -> Row {
    [w, h, 1.0 / w, 1.0 / h]
}
/// From where something is to where that lies in a picture of the screen
fn picture_place(full: &Matrix) -> Matrix {
    let adjust = Matrix {
        i: Vec3::new(0.5, 0.0, 0.0),
        j: Vec3::new(0.0, -0.5, 0.0),
        k: Vec3::new(0.0, 0.0, 1.0),
        c: Vec3::new(0.5, 0.5, 0.0),
        ..Matrix::IDENTITY
    };
    adjust.mul(full)
}
/// How deep in the fog a point is
fn fog_plane(full: &Matrix, near: f32, far: f32) -> Row {
    let m = full.rows();
    let [x, y, z, w] = [0, 1, 2, 3].map(|i| -(m[i][3] + m[i][2]));
    let by = -1.0 / (x * x + y * y + z * z).sqrt();
    let [x, y, z, w] = [x * by, y * by, z * by, w * by];
    let b = 1.0 / (far - near);
    [-x * b, -y * b, -z * b, 1.0 - (w - near) * b]
}
fn fog(near: f32, far: f32) -> Row {
    let by = 1.0 / (far - near);
    FOG.iter().zip([-near * by, by]).for_each(|(to, n)| to.store(n.to_bits(), Relaxed));
    [-near * by, near, far, by]
}
fn game_times(t: f32) -> Row {
    let hours = t / (DAY / 24.0);
    [t, t / DAY, hours, hours.floor()]
}
fn screen(w: &World) -> Row {
    let fov = get!(w.frame.fov);
    [fov, get!(w.frame.aspect), tanf(deg2rad(fov) / 2.0), w.look().far_plane * 0.75]
}
/// From the depth of a pixel to where it is
fn unproject(w: &World) -> Row {
    let [width, height] = w.drawn();
    let y = -1.0 * tanf(deg2rad(get!(w.frame.fov) / 2.0));
    let x = -y / get!(w.frame.aspect);
    [x, y, (2.0 * x) / width, (2.0 * y) / height]
}
fn bloom(w: &World) -> Row {
    if get!(w.settings.bloom_of_weather) != 0 {
        let l = w.look();
        [l.bloom_threshold, l.bloom_exposure, 0.0, l.bloom_sky_intensity]
    } else {
        let [x, y, _, sky] = get!(w.settings.bloom);
        [x, y, 0.0, sky]
    }
}
/// What the shaders were last told by `ssfx_jitter`: how far this picture is moved, in the unit from -1 to 1, up and to the right.
/// Nothing if no shader asks for it, as those of the game: then nothing is moved.
static MOVED: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
pub(super) fn moved() -> [f32; 2] {
    [0, 1].map(|i| f32::from_bits(MOVED[i].load(Relaxed)))
}
/// The same of `fog_params`: how much there is, and how much more with each metre
static FOG: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
pub(super) fn fog_now() -> [f32; 2] {
    [0, 1].map(|i| f32::from_bits(FOG[i].load(Relaxed)))
}
/// How far the picture is moved, to make edges smooth over several pictures: this one and the one before.
/// Screen Space Shaders 23 have two of the settings in place of the one before.
fn jitter(w: &World) -> Row {
    let frame = get!(w.frame.number);
    let frames = [frame, frame.wrapping_sub(1)];
    let [on, strength, _, sharp] = get!(w.settings.smooth);
    let [now, before] = if get!(w.settings.larger) > 0 {
        let (width, height) = (get!(w.frame.real_width) as f32, get!(w.frame.real_height) as f32);
        frames.map(|f| {
            // SAFETY: there are 72.
            let at = unsafe { *w.frame.halton.add(f as usize % 72) };
            [at.x * 2.0 / width, at.y * 2.0 / height]
        })
    } else if on > 0.0 && w.options.smooth != 0 {
        const PLACES: [[f32; 2]; 4] = [[0.0, -1.0], [-1.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let [width, height] = w.drawn();
        frames.map(|f| {
            let [x, y] = PLACES[f as usize % 4];
            [x / width * strength, y / height * strength]
        })
    } else {
        [[0.0; 2]; 2]
    };
    MOVED.iter().zip(now).for_each(|(to, n)| to.store(n.to_bits(), Relaxed));
    if w.options.ssfx_24 == 0 {
        return [now[0], now[1], on, sharp];
    }
    [now[0], now[1], before[0], before[1]]
}

use Source::{Alpha, Detail, Model, Number, Placed, Tree};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
const fn row(value: fn(&mut World) -> Row) -> Source {
    Source::Row(value)
}

/// What is not in here are the [`Named`] of the console and the lanes of the shader bus.
static NAMES: [(&CStr, Setup); 97] = {
    macro_rules! names {
        ($($name:literal: $source:expr,)*) => { [$(($name, Setup($source)),)*] };
    }
    names! {
        // Of the picture before. In the game the position is the first of all numbers of the frame.
        c"ssfx_wind_anim_prev": Source::Row(|w| {
            let numbers = w.frame.position.cast::<crate::frame_numbers::FrameNumbers>();
            // SAFETY: as it says. A rig gives a row of its own for this name.
            let p = unsafe { (&raw const (*numbers).wind_prev).read() };
            [p.x, p.y, p.z, p.w]
        }),
        // Where things are
        c"m_W": Placed(Which::World),
        c"m_invW": Placed(Which::Inverse),
        c"m_V": Placed(Which::View),
        c"m_P": Placed(Which::Project),
        c"m_WV": Placed(Which::WorldView),
        c"m_VP": Placed(Which::ViewProject),
        c"m_WVP": Placed(Which::Full),
        c"m_v_prev": Placed(Which::ViewBefore),
        c"m_p_prev": Placed(Which::ProjectBefore),
        c"m_wv_prev": Placed(Which::WorldViewBefore),
        c"m_vp_prev": Placed(Which::ViewProjectBefore),
        c"m_wvp_prev": Placed(Which::FullBefore),
        c"m_inv_V": Source::Matrix(|w| get!(w.frame.view_inverse)),
        c"m_texgen": Source::Matrix(|w| picture_place(w.transforms().full())),
        c"mVPTexgen": Source::Matrix(|w| picture_place(w.transforms().view_project())),

        c"m_xform_v": Tree(0),
        c"m_xform": Tree(1),
        c"consts": Tree(2),
        c"wave": Tree(3),
        c"wind": Tree(4),
        c"c_scale": Tree(5),
        c"c_bias": Tree(6),
        c"c_sun": Tree(7),
        c"hemi_cube_pos_faces": Model(0),
        c"hemi_cube_neg_faces": Model(1),
        c"L_material": Model(2),
        c"L_hotness": Model(3),
        c"L_glowing": Model(4),
        c"triLOD": Detail,
        c"m_AlphaRef": Alpha,

        // The camera and the screen
        c"eye_position": row(|w| point(get!(w.frame.position), 1.0)),
        c"eye_direction": row(|w| point(get!(w.frame.direction), 0.0)),
        c"eye_normal": row(|w| point(get!(w.frame.top), 0.0)),
        c"eye_position_lerp": row(|w| point(w.follow(0, get!(w.frame.position)), 1.0)),
        c"eye_direction_lerp": row(|w| point(w.follow(1, get!(w.frame.direction)), 0.0)),
        c"screen_res": row(|w| size(w.drawn())),
        c"pos_decompression_params2": row(|w| size(w.drawn())),
        c"screen_res_real": row(|w| size([get!(w.frame.real_width) as f32, get!(w.frame.real_height) as f32])),
        c"ogse_c_screen": row(|w| screen(w)),
        c"pos_decompression_params": row(|w| unproject(w)),
        c"near_far_plane": row(|w| [get!(w.frame.near), w.look().far_plane, 0.0, 0.0]),
        c"ssfx_jitter": row(|w| jitter(w)),
        c"ssfx_upscaling_setup": row(|w| [get!(w.settings.larger) as f32, get!(w.frame.scale), get!(w.settings.smooth)[0], 0.0]),
        // SAFETY: `World` says so.
        c"ssfx_issvp": row(|w| one(unsafe { (w.calls.scope)() } as f32)),
        c"m_SMAP_res": row(|w| one(w.options.shadow_size as f32)),

        // The time
        c"timers": row(|w| { let t = get!(w.frame.time); [t, t * 10.0, t / 10.0, sinf(t)] }),
        // SAFETY: `World` says so.
        c"timers_game": row(|w| game_times(unsafe { (w.calls.game_time)() })),
        c"ssfx_timedelta": row(|w| [get!(w.frame.time_step), get!(w.frame.number) as f32, 0.0, 0.0]),

        // The weather
        c"fog_plane": row(|w| fog_plane(&get!(w.frame.full), w.extra().fog_near, w.extra().fog_far)),
        c"fog_params": row(|w| fog(w.extra().fog_near, w.extra().fog_far)),
        c"fog_color": row(|w| point(w.look().fog_color, w.look().fog_density)),
        c"wind_params": row(|w| [w.look().wind_direction, w.look().wind_velocity, 0.0, 0.0]),
        c"ssfx_wind_anim": row(|w| get!(w.game.wind)),
        c"rain_params": row(|w| [w.look().rain_density, get!(w.game.wetness), 0.0, 0.0]),
        c"L_sun_color": row(|w| point(w.look().sun_color, 0.0)),
        c"L_sun_dir_w": row(|w| point(w.look().sun_dir, 0.0)),
        c"L_sun_dir_e": row(|w| point(get!(w.frame.view).transform_dir(w.look().sun_dir).normalize(), 0.0)),
        c"L_hemi_color": row(|w| { let c: Vec4 = w.look().hemi_color; [c.x, c.y, c.z, c.w] }),
        c"L_ambient": row(|w| point(w.look().ambient, w.extra().weight)),
        c"sky_color": row(|w| point(w.look().sky_color, w.look().sky_rotation)),
        c"water_intensity": row(|w| same(w.look().water_intensity)),
        c"sun_shafts_intensity": row(|w| same(w.look().sun_shafts_intensity)),
        c"hmodel_stuff": row(|w| { let l = w.look(); [l.hemi_vibrance, l.hemi_contrast, l.wet_surfaces, 0.0] }),
        c"ssfx_bloom_1": row(|w| bloom(w)),

        // The player, and what scripts say
        c"m_hud_params": row(|w| w.scripts().hands),
        c"m_hud_fov_params": row(|w| w.scripts().hands_fov),
        c"m_script_params": Source::Matrix(|w| w.scripts().matrix),
        c"m_blender_mode": row(|w| w.scripts().mode),
        c"actor_data": row(|w| { let Actor { state: [health, stamina, bleeding], helmet } = get!(w.game.actor); [health, stamina, bleeding, helmet as f32] }),
        c"pda_params": row(|w| { let [factor, psy, brightness] = get!(w.game.pda); [factor, psy, brightness, 0.0] }),

        // The console
        c"pp_img_corrections": row(|w| [get!(w.settings.exposure), get!(w.settings.gamma), get!(w.settings.saturation), 1.0]),
        c"pp_img_cg": row(|w| point(get!(w.settings.grading), 1.0)),
        c"parallax": row(|w| { let (h, by) = (get!(w.settings.bump_height), 1.0 / get!(w.settings.bump_range)); [h, -h / 2.0, by, by] }),
        c"ssfx_ice_color_far": row(|w| point(get!(w.settings.ice_far), 1.0)),
        c"ssfx_hud_hemi": row(|w| one(get!(w.settings.hands_hemi))),
        c"ssfx_shadow_bias": row(|w| { let b = get!(w.settings.shadow_bias); [b.x, b.y, 0.0, 0.0] }),
        c"ssfx_wpn_dof_2": row(|w| one(get!(w.settings.weapon_dof))),
        c"ssfx_is_underground": row(|w| one(get!(w.settings.underground) as f32)),
        c"ssfx_gloss": row(|w| { let r = get!(w.settings.gloss_range); [r.x, r.y, get!(w.settings.gloss), 0.0] }),
        c"markswitch_current": row(|w| one(get!(w.settings.mark) as f32)),
        c"markswitch_count": row(|w| one(get!(w.settings.marks) as f32)),
        c"fakescope_params1": row(|w| w.settings.scope_1.map(|p| get!(p))),
        c"fakescope_params2": row(|w| w.settings.scope_2.map(|p| get!(p))),
        c"fakescope_params3": row(|w| { let [x, y, z] = w.settings.scope_3.map(|p| get!(p)); [x, y, z, 0.0] }),
        c"heatvision_params1": row(|w| { let [x, y, z, _] = get!(w.settings.heat_steps); [get!(w.settings.heat) as f32, x, y, z] }),
        c"heatvision_params2": row(|w| { let [x, y, z, _] = get!(w.settings.heat_blurring); [x, y, z, get!(w.settings.heat_mode)] }),

        // A screen with more light
        c"hdr10_parameters1": row(|w| { let h = &w.settings.hdr; let white = get!(h.white); [white, get!(h.interface) / white, w.options.hdr as f32, get!(h.pda) as f32] }),
        c"hdr10_parameters2": row(|w| { let h = &w.settings.hdr; [get!(h.colors) as f32, get!(h.pda_intensity), 1u32.wrapping_shl(get!(h.tone) as u32) as f32, get!(h.tone_mode) as f32] }),
        c"hdr10_parameters3": row(|w| { let h = &w.settings.hdr; [get!(h.exposure), get!(h.contrast) + 1.0, get!(h.saturation) + 1.0, get!(h.contrast_middle)] }),
        c"hdr10_parameters4": row(|w| { let h = &w.settings.hdr; [get!(h.bloom) as f32, get!(h.bloom_blur), get!(h.bloom_intensity), get!(h.sun_intensity)] }),
        c"hdr10_parameters5": row(|w| w.settings.hdr.sun_times.map(|p| get!(p))),
        c"hdr10_parameters6": row(|w| { let h = &w.settings.hdr; [get!(h.brightness), 1.0 / get!(h.gamma), get!(h.flare_from), get!(h.flare_power)] }),
        c"hdr10_parameters7": row(|w| { let h = &w.settings.hdr; [get!(h.ghosts) as f32, get!(h.ghosts_apart), get!(h.flare_falloff), get!(h.halo_scale)] }),
        c"hdr10_parameters8": row(|w| { let h = &w.settings.hdr; [get!(h.halo_colors), get!(h.ghost_colors), get!(h.flare_blur), get!(h.interface_saturation) + 1.0] }),
        c"hdr10_parameters9": row(|w| { let h = &w.settings.hdr; [get!(h.ghost_intensity), get!(h.halo_intensity), get!(h.sun_inner), get!(h.sun_outer)] }),
        c"hdr10_parameters10": row(|w| point(get!(w.settings.hdr.lens), get!(w.settings.hdr.sun) as f32)),
    }
};
/// For the shaders of fog in a box only
static FOG_BOX: [(&CStr, Setup); 6] = [
    (c"textureWidth", Setup(Number(|_| FOG_CELLS))),
    (c"textureHeight", Setup(Number(|_| FOG_CELLS))),
    (c"textureDepth", Setup(Number(|_| FOG_CELLS))),
    (c"maxGridDim", Setup(Number(|_| FOG_CELLS))),
    (c"gridDim", Setup(Source::Row(|_| [FOG_CELLS, FOG_CELLS, FOG_CELLS, 0.0]))),
    (c"recGridDim", Setup(Source::Row(|_| [1.0 / FOG_CELLS, 1.0 / FOG_CELLS, 1.0 / FOG_CELLS, 0.0]))),
];

// ---- Which constant gets which ------------------------------------------------------------------------------

/// `XrRsValuesHost`: what is asked of the engine while a pass is made
#[repr(C)]
pub struct Host {
    pub(super) pass: *mut c_void,
    pub(super) named: *const Named,
    pub(super) named_count: u32,
    /// In a `str_value`, in bytes: a pointer to its text
    pub(super) text_at: u32,
    /// Tells once why the shader bus does not take a constant
    pub(super) refuse: unsafe extern "C" fn(name: *const c_char, why: *const c_char),
    /// The lane of a constant with so many rows, whole numbers or not. 0 if there is none.
    pub(super) declare: unsafe extern "C" fn(name: *const c_char, rows: u32, whole: u32, out: *mut Lane) -> u32,
    /// Has the pass a picture at this place?
    pub(super) has_picture: unsafe extern "C" fn(pass: *mut c_void, place: u32) -> u32,
    pub(super) picture: unsafe extern "C" fn(pass: *mut c_void, place: u32, name: *const c_char),
}

/// `ShaderBus::max_object_lanes` and `max_rows`
const MOST_OBJECT_LANES: u32 = 16;
const MOST_ROWS: u32 = 4096;
const NUMBER: u16 = 0; // RC_float
const INT: u16 = 1;
const BOOL: u16 = 2;
const UINT: u16 = 3;
/// `D3D_SRV_DIMENSION_BUFFER`, `D3D_RETURN_TYPE_UINT` and `D3D_RETURN_TYPE_FLOAT`
const BUFFER: u8 = 1;
const RETURNS_UINT: u8 = 4;
const RETURNS_FLOAT: u8 = 5;

/// The names that never change, with those of the console
fn names(host: &Host) -> &'static HashMap<&'static [u8], &'static Setup> {
    static ALL: OnceLock<HashMap<&'static [u8], &'static Setup>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: HashMap<_, _> = NAMES.iter().map(|(name, setup)| (name.to_bytes(), setup)).collect();
        // SAFETY: the engine has so many, for the whole game.
        for named in unsafe { slice::from_raw_parts(host.named, host.named_count as usize) } {
            // SAFETY: as above
            let name: &'static [u8] = unsafe { CStr::from_ptr(named.name) }.to_bytes();
            all.insert(name, Box::leak(Box::new(Setup(Source::Setting(named.row)))));
        }
        all
    })
}
/// One and the same for a lane, so that passes that only read it can be the same
fn lane_setup(kind: LaneKind, lane: Lane) -> &'static Setup {
    static LANES: Mutex<Option<HashMap<(LaneKind, usize), &'static Setup>>> = Mutex::new(None);
    let mut lanes = LANES.lock().unwrap_or_else(|e| e.into_inner());
    lanes.get_or_insert_with(HashMap::new).entry((kind, lane.lane as usize)).or_insert_with(|| Box::leak(Box::new(Setup(Source::Lane(kind, lane)))))
}

/// `bus_slot_fits`: is there room for a picture at this place? Each kind of shader has 256 places, of which it can use
/// fewer.
pub(super) fn place_fits(place: u32) -> bool {
    const VERTEX: u32 = 257; // CTexture::rstVertex
    const GEOMETRY: u32 = VERTEX + 256;
    const COMPUTE: u32 = GEOMETRY + 3 * 256;
    match place {
        0..VERTEX => place < 128,
        VERTEX..GEOMETRY => place - VERTEX < 16,
        COMPUTE.. => place - COMPUTE < 128,
        _ => (place - GEOMETRY) % 256 < 16,
    }
}
/// Where it is in the buffers of the kinds of shader that read it
fn loads(c: &Constant) -> impl Iterator<Item = &Load> {
    STAGES.iter().zip(&c.loads).filter(|(stage, _)| c.destination & stage.0 != 0).map(|(_, load)| load)
}

/// A constant or a picture for the shader bus
unsafe fn bus(host: &Host, c: &mut Constant, name: &CStr, objects: &mut u32) {
    let refuse = |why: &CStr| (host.refuse)(name.as_ptr(), why.as_ptr());
    let mut lane = Lane { lane: core::ptr::null_mut(), value: core::ptr::null(), told: core::ptr::null_mut() };

    // A picture or a buffer, unless the `.s` file has given one
    if c.kind == PICTURE {
        let place = u32::from(c.sampler.index);
        if !place_fits(place) {
            return refuse(c"is bound past the texture slots its shader stage has");
        }
        if (host.has_picture)(host.pass, place) != 0 {
            return;
        }
        let prefix = if c.dimension == BUFFER {
            let whole = c.return_type == RETURNS_UINT;
            if !whole && c.return_type != RETURNS_FLOAT {
                return refuse(c"is a buffer of a type other than float4 or uint4");
            }
            if (host.declare)(name.as_ptr(), 1, whole.into(), &mut lane) == 0 {
                return;
            }
            if whole { "$user$busbufu_" } else { "$user$busbuf_" }
        } else {
            "$user$bus_"
        };
        let mut picture = Vec::from(prefix);
        picture.extend(&name.to_bytes()[4..]);
        let picture = CString::new(picture).unwrap_or_default();
        return (host.picture)(host.pass, place, picture.as_ptr());
    }

    if !c.used {
        return;
    }
    if c.kind != NUMBER && c.kind != UINT {
        if c.kind == INT || c.kind == BOOL {
            refuse(c"is an int or bool, a lane binds float or uint only");
        }
        return;
    }
    // Numbers without a point are always copied as they are. The classes 0 to 3 are one to four numbers.
    let fits = c.kind == NUMBER && loads(c).all(|l| l.class <= 3 && l.size <= 16);
    let rows = loads(c).map(|l| l.size.wrapping_add(15) / 16).fold(1, u32::max);
    let object = name.to_bytes().starts_with(b"bus_obj_");
    if object && !fits {
        return refuse(c"is an object lane, which binds one float to float4 only");
    }
    if object && *objects == MOST_OBJECT_LANES {
        return refuse(c"is past the 16 object lanes one pass binds");
    }
    if rows > MOST_ROWS {
        return refuse(c"is larger than the 4096 rows a lane allows");
    }
    if (host.declare)(name.as_ptr(), rows, (c.kind == UINT).into(), &mut lane) == 0 {
        return;
    }
    let kind = match (object, fits) {
        (true, _) => LaneKind::Object,
        (_, true) => LaneKind::Row,
        _ => LaneKind::Rows,
    };
    *objects += u32::from(object);
    c.handler = lane_setup(kind, lane);
}

/// The constants of a table with their names. Of two with the same name the first counts.
unsafe fn each(constants: *const *mut Constant, count: u32, text_at: u32, mut work: impl FnMut(&mut Constant, &CStr)) {
    let mut last = core::ptr::null();
    for i in 0..count as usize {
        let c = &mut **constants.add(i);
        let entry = c.name.entry;
        if !entry.is_null() && entry != last {
            last = entry;
            let text = *entry.add(text_at as usize).cast::<*const c_char>();
            work(c, CStr::from_ptr(text));
        }
    }
}

// ---- C interface, only for rigs: xr_rs_values.h of oracle/common/last_layers.sh ----

/// `CBlender_Compile::SetMapping`: finds out who gives the constants of a pass their values. `scale` is for its detail
/// picture, or null.
///
/// # Safety
/// The constants are valid and nobody else uses them now.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_values_map(host: &Host, constants: *const *mut Constant, count: u32, scale: *const Setup) {
    let names = names(host);
    let mut objects = 0;
    each(constants, count, host.text_at, |c, name| {
        let bytes = name.to_bytes();
        if bytes.starts_with(b"bus_") {
            bus(host, c, name, &mut objects);
        } else if let Some(setup) = names.get(bytes) {
            c.handler = *setup;
        } else if !scale.is_null() && bytes == b"dt_params" {
            c.handler = scale;
        }
    });
}
/// The same for the shaders of fog in a box, before that
///
/// # Safety
/// See [`xr_rs_values_map`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_values_map_fog(text_at: u32, constants: *const *mut Constant, count: u32) {
    each(constants, count, text_at, |c, name| {
        if let Some((_, setup)) = FOG_BOX.iter().find(|(n, _)| *n == name) {
            c.handler = setup;
        }
    });
}
/// Tells all constants of the shaders that come into use now what they need.
///
/// # Safety
/// The constants are valid, and so is all in `world`. Only the thread that draws does this.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_values_tell(world: *mut World, constants: *const *const Constant, count: u32) {
    let world = &mut *world;
    for i in 0..count as usize {
        let c = *constants.add(i);
        let setup = (*c).handler;
        if !setup.is_null() {
            world.tell(&*setup, c.cast());
        }
    }
}
/// Who tells a shader how often a detail picture repeats: a new one, or `setup` with another number
///
/// # Safety
/// `setup` is null or from here, and nobody draws now.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_values_scale(setup: *const Setup, by: f32) -> *const Setup {
    if let Some(Setup(Source::Scale(now))) = setup.as_ref() {
        now.set(by);
        return setup;
    }
    Box::into_raw(Box::new(Setup(Source::Scale(Cell::new(by)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_there_once() {
        let mut names: Vec<&CStr> = NAMES.iter().chain(&FOG_BOX).map(|(name, _)| *name).collect();
        assert!(names.iter().all(|n| !n.to_bytes().starts_with(b"bus_")));
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }
    #[test]
    fn places() {
        assert!(place_fits(127) && !place_fits(128) && !place_fits(256));
        assert!(place_fits(257 + 15) && !place_fits(257 + 16));
        assert!(place_fits(513 + 256 + 15) && !place_fits(513 + 256 + 16));
        assert!(place_fits(1281 + 127) && !place_fits(1281 + 128) && !place_fits(0xFFFF));
    }
}
