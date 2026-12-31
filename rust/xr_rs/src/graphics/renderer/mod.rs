//! Makes the pictures of the game: what is seen of the level, its shadow maps, lights, passes over the whole screen, and in which
//! order. Ported from `r__dsgraph_render.cpp`, `r__dsgraph_bus_mask.h`, `ModelDraw.cpp`, `CHudInitializer.cpp`, `r4_R_render.cpp`,
//! `r4_frame.cpp`, `r4_rendertarget_pass.cpp` and `r4_rendertarget_lights.cpp`.
//!
//! What is decided is in [`scene`](super::scene), [`frame`](super::frame), [`lighting`](super::lighting), [`passes`](super::passes) and
//! [`bus_mask`](super::bus_mask), which know no graphics card. They ask through tables of functions; those of the game are here, and
//! draw with [`Renderer`]. What only the game itself can do is in [`Parts`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#[cfg(windows)]
pub(super) mod game;
mod grass;
mod lights;
mod maps;
pub(crate) mod marks;
mod masks;
mod models;
mod pass;
mod picture;
mod rays;
pub(in crate::graphics) mod recording;
mod screen_things;
mod things;
mod view;

pub(crate) use screen_things::keep_shown;
use screen_things::ScreenThings;
#[cfg(windows)]
pub(super) use grass::xr_rs_grass_reload;
pub(super) use pass::FORMATS;
pub(super) use things::DRAWER;

use super::backend::{Drawn, Renderer};
use super::bus_mask::Wants;
use super::fog::host as fog;
use super::engine::engine;
use super::frame::lamps::Counts;
use super::options::Options;
use super::painter::{Range, ShaderRef, TextureRef};
use super::passes::canvas::{MoreTarget, Scope, Target};
use super::passes::{Eye, PostEffects};
use super::scene::{xr_rs_scene_clear, xr_rs_scene_sizes, Scene};
use super::blenders::effects::Effect;
use super::shaders::Shader;
use super::target;
use super::targets::Kept;
use super::textures::{self, Texture};
use super::wallmark::InView;
use crate::cdb::LevelModel;
use crate::frame_numbers::FrameNumbers;
use crate::frustum::Frustum;
use crate::gpu::dx11::context::Object;
use crate::gpu::dx11::objects::Any;
use crate::math::{Matrix, Vec3, Vec4};
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::mem::MaybeUninit;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};

/// What the last pass does to the picture from now on. Only the main thread says it.
pub(crate) unsafe fn set_post_effects(to: &PostEffects) {
    *screen_things::post() = *to;
}

/// What is drawn covers all of the target, from near to far.
pub(super) unsafe fn whole_range() {
    view::range(Range::All);
}

/// Something that is done while something else goes on around it
type Work = extern "C-unwind" fn(*mut c_void);

/// `XrRsRendererParts`: what the game has and does for its pictures
#[repr(C)]
struct Parts {
    /// Camera and matrices
    numbers: *mut FrameNumbers,
    camera_to_world: *const Matrix,
    picture_to_world: *const Matrix,
    frame: *const u32,
    /// What is drawn is as large as this now; what is shown; and what is drawn before it is made larger
    screen: *mut [u32; 2],
    target_size: *const [u32; 2],
    real_size: *const [u32; 2],
    /// Seconds since the last picture, and since the start
    time_step: *const f32,
    time: *const f32,
    /// `CRender::phase`: 0 for the picture, 1 for shadow maps. Things ask for it while they are looked for.
    phase: *mut u32,
    lamps: *mut Counts,
    /// What the camera sees, `IRender_interface::ViewBase`
    view: *mut Frustum,
    /// What the camera sees, what the maps of the sun and of the rain show, and the icons of the inventory
    scene: *mut Scene,
    sun: [*mut Scene; 3],
    rain: *mut Scene,
    icons: *mut Scene,

    weather: unsafe extern "C-unwind" fn(&mut Weather),
    /// Of [`Ask`], as bits
    ask: unsafe extern "C-unwind" fn(asked: u32) -> u32,
    act: unsafe extern "C-unwind" fn(Act),
    /// Depth of field: nearest, sharp, farthest
    focus: unsafe extern "C-unwind" fn(&mut Vec3),
    /// The two pictures of the sky that light everything
    sky: unsafe extern "C-unwind" fn(&mut [*mut Texture; 2]),

    // Of things, `IRenderable`
    lit: unsafe extern "C-unwind" fn(*mut c_void, &mut Drawn),
    tint: unsafe extern "C-unwind" fn(*mut c_void, &mut Vec4) -> bool,
    /// Its number in the game + 1, or 0
    number_of: unsafe extern "C-unwind" fn(*mut c_void) -> u32,
    /// It draws what is on its own screen.
    draw_screen: unsafe extern "C-unwind" fn(*mut c_void),
    /// `CObject::renderable_Render`
    show: unsafe extern "C-unwind" fn(*mut c_void, *mut Scene),
    /// `fog_bodies`: things and people that stir fog
    bodies: fog::BodiesNear,

    /// The graphics card for targets, and how their textures are made
    targets: unsafe extern "C-unwind" fn(&mut MaybeUninit<target::Host>),

    /// The bodies of the level, for any thread
    level: unsafe extern "C-unwind" fn() -> *const LevelModel,

    // Grass
    bends: unsafe extern "C-unwind" fn(&mut MaybeUninit<Bends>),
    /// Whether grass goes through a material; for any thread
    passable: unsafe extern "C" fn(material: u32) -> bool,
    /// A number of `[details]`
    grass_setting: unsafe extern "C-unwind" fn(name: *const c_char) -> f32,
    /// From now on another thread does this for each picture, or no longer
    grass_beside: unsafe extern "C-unwind" fn(on: bool, look: unsafe extern "C-unwind" fn()),

    // Who measures. More is below
    measure: unsafe extern "C" fn(Measured, begins: bool),
    marks_seen: unsafe extern "C" fn(&InView),

    // The bus of mods
    /// Bits of tags that are in use, and those of them that go through walls, are hidden or are not solid
    tags: unsafe extern "C-unwind" fn(&mut [u32; 4]),
    /// False: no masks at all
    mask_wants: unsafe extern "C-unwind" fn(&mut Wants) -> bool,
    /// Which of them there are now: with the hands, objects, particles
    mask_is: unsafe extern "C-unwind" fn(&Wants, hands: bool, ids: bool, particles: bool),

    // Other threads, and who measures
    /// One of [`Beside`](maps::Beside). Another thread does it, and calculates as this one.
    begin: unsafe extern "C-unwind" fn(which: u32, Work, data: *mut c_void),
    wait: unsafe extern "C-unwind" fn(which: u32),
    scope: unsafe extern "C-unwind" fn(Scope, Work, data: *mut c_void),

    /// Fills the smaller sizes of a picture, each of them with every other point of the one before.
    point_mips: unsafe extern "C-unwind" fn(picture: Object),
    /// Pictures left that nobody sees yet
    precache_left: *const u32,
    /// Since the last picture
    milliseconds: *const u32,
}
const _: () = assert!(size_of::<Parts>() == 18 * 8 + 28 * 8);

/// `XrRsRendererWeather`
#[repr(C)]
#[derive(Default)]
struct Weather {
    /// How far one sees, below 0 without a weather
    far: f32,
    rain: f32,
    /// How far the wind has blown, where to and how fast
    wind_place: f32,
    wind_direction: f32,
    wind_speed: f32,
    sunshafts: f32,
    fog_distance: f32,
    /// Of the second one, while it changes
    weight: f32,
    wetness: f32,
    tree_strength: f32,
    /// Makes everything brighter
    light_scale: f32,
    ambient: Vec3,
    sky: Vec3,
    fog: Vec3,
    /// From the sun
    sun_direction: Vec3,
    sun_color: Vec3,
}
/// `XrRsRendererBends`: who bends grass and trees
#[repr(C)]
struct Bends {
    /// Shaders are told with it whether grass is drawn.
    is_grass: *mut f32,
    /// How strong the wind is for grass
    wind: f32,
}
/// `XrRsRendererMeasured`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Measured {
    /// By any thread
    GrassSeen,
    GrassDrawn,
    Marks,
}
/// `XrRsRendererAsk`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Ask {
    /// The menu draws the picture.
    Menu = 1,
    /// The level is drawn.
    Scene = 2,
    /// This picture is for a scope.
    Second = 4,
    /// `-r4_dev`: no sun
    NoSun = 8,
    /// Something is drawn on what is in the hands, or beside the camera.
    HandsScreen = 16,
    CameraScreen = 32,
    /// The picture for a scope will be used.
    SecondReady = 64,
}
/// `XrRsRendererAct`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Act {
    MenuPicture,
    MenuDistort,
    /// The sky for the vectors of motion
    SkyMoves,
    Sky,
    /// Rain and thunderbolts
    Last,
    Flares,
    /// What is in the hands adds what it shows.
    FindHands,
    HandsScreen,
    CameraScreen,
    ForgetTextures,
    /// Between these, calls to the graphics card come from a library.
    ForeignBegin,
    ForeignEnd,
}

/// What there is while there is a screen of this size
struct Made {
    /// How bright the picture was and is: their names are known to shaders.
    brightness: [Option<TextureRef>; 2],
    sky: [Option<TextureRef>; 2],
    /// For openings that are too far away
    portal: Option<ShaderRef>,
    eye: Eye,
    lights: lights::Bodies,
    light_kept: super::lighting::Kept,
    masks: masks::Masks,
    /// They go last.
    things: ScreenThings,
}

/// All of it 0
const NO_MATRIX: Matrix = Matrix { i: Vec3::ZERO, iw: 0.0, j: Vec3::ZERO, jw: 0.0, k: Vec3::ZERO, kw: 0.0, c: Vec3::ZERO, cw: 0.0 };

/// Something that only the thread that draws has
struct Mine<T>(UnsafeCell<T>);
// SAFETY: as it says
unsafe impl<T> Sync for Mine<T> {}
impl<T> Mine<T> {
    const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }
    fn at(&self) -> *mut T {
        self.0.get()
    }
}

static PARTS: AtomicPtr<Parts> = AtomicPtr::new(null_mut());
static MADE: Mine<Option<Box<Made>>> = Mine::new(None);

fn parts() -> &'static Parts {
    // SAFETY: C++ gave it for good before anything is drawn.
    unsafe { &*PARTS.load(Ordering::Acquire) }
}
/// `active_phase() != 0`: what is drawn now is for a shadow.
pub(crate) fn draws_shadows() -> bool {
    // SAFETY: as above, on the thread that sets it
    unsafe { *parts().phase != 0 }
}
/// Whether some of that ball is in the picture
pub(crate) fn camera_sees(at: Vec3, radius: f32) -> bool {
    // SAFETY: as above, on the thread that sets it
    unsafe { (*parts().view).test_sphere_dirty(at, radius) }
}
/// Null without a screen. No reference to it may be kept while anything is called that draws.
/// Of what is drawn to now, wide and high
pub(crate) fn size() -> [u32; 2] {
    // SAFETY: as above
    unsafe { if made().is_null() { *parts().screen } else { (*kept()).size } }
}
fn made() -> *mut Made {
    // SAFETY: only the thread that draws comes here.
    unsafe { (*MADE.at()).as_deref_mut().map_or(null_mut(), |m| m) }
}
fn kept() -> *mut Kept {
    // SAFETY: as above
    unsafe { &raw mut *(*made()).things.kept }
}
/// `IsSun`: it shines, and the player wants to see it.
pub(crate) fn sun_is_seen() -> bool {
    use super::settings::{flags::R2FLAG_SUN, ps_r2_ls_flags};
    // SAFETY: it stays where it is.
    let sun = unsafe { super::lamp::level::xr_rs_sun().as_ref() };
    !options().sunstatic && sun.is_some_and(|sun| ps_r2_ls_flags.get() & R2FLAG_SUN != 0 && lights::gloss().of(sun.color) > crate::math::EPS)
}
fn options() -> &'static Options {
    engine().options()
}
fn card() -> Renderer {
    Renderer::game()
}
fn numbers() -> *mut FrameNumbers {
    parts().numbers
}
fn weather() -> Weather {
    let mut to = Weather::default();
    // SAFETY: C++ fills it.
    unsafe { (parts().weather)(&mut to) };
    to
}
fn is(what: Ask) -> bool {
    // SAFETY: C++ looks it up.
    unsafe { (parts().ask)(what as u32) != 0 }
}
fn act(what: Act) {
    // SAFETY: only the thread that draws comes here.
    unsafe { (parts().act)(what) }
}
unsafe fn target<'a>(which: Target) -> Option<&'a target::Target> {
    (*kept()).target(which as u32)
}
unsafe fn more_target<'a>(which: MoreTarget) -> Option<&'a target::Target> {
    (*kept()).target(which as u32)
}
/// Before a level goes: a picture that was not finished may have left others at work on it. Then nothing of it is in the lists.
pub(super) unsafe fn level_goes() {
    maps::wait_for_all();
    rays::level_goes();
    let p = parts();
    for scene in [p.scene, p.rain].into_iter().chain(p.sun) {
        xr_rs_scene_clear(scene);
    }
}
/// The ground is another one, or its shader is
pub(super) unsafe fn new_ground() {
    picture::new_ground();
}
/// Shaders of water and ground, for a level that is there now
pub(super) unsafe fn ground_shaders() {
    if let Some(made) = made().as_mut() {
        made.things.ground_shaders();
    }
}
pub(super) use grass::{load as load_grass, unload as unload_grass};
/// What the lists of things ask for
pub(super) fn looks() -> super::scene::Now {
    let (o, p) = (options(), parts());
    // SAFETY: it stays.
    let normal = unsafe { *p.phase } == models::PICTURE;
    super::scene::Now { normal, water_list: o.ssfx.water || o.ssfx.ice, sss_24: o.ssfx.is_24, far_plane: weather().far }
}
/// The marks of a model with bones that are in view go to those that are drawn.
pub(super) unsafe fn see_marks(body: &super::skeleton::body::Body) {
    let p = parts();
    if let Some(marks) = marks::game() {
        super::skin::xr_rs_skin_marks_look(body, *p.frame, *p.time, &*p.view, marks);
    }
}
/// Finds what there is to draw
unsafe fn finds<R>(work: impl FnOnce() -> R) -> R {
    work()
}
/// A texture shows this, or nothing.
unsafe fn show(texture: *mut Texture, surface: Object) {
    if let Some(texture) = texture.as_mut() {
        textures::xr_rs_texture_show((engine().textures)(), texture, surface);
    }
}
/// What a texture shows, for a while
unsafe fn with_picture_of(texture: *mut Texture, work: impl FnOnce(Object)) {
    let Some(texture) = texture.as_mut() else { return };
    let picture = textures::xr_rs_texture_picture((engine().textures)(), texture);
    work(picture);
    if !picture.is_null() {
        Any(picture).Release();
    }
}

// ---- for the bus of mods, `bus/game.rs`

/// The picture that is made now
pub(super) struct Moment {
    pub frame: u32,
    pub screen: [u32; 2],
    /// Seconds since the last one
    pub time: f32,
    /// It is for a scope, and such a one is used.
    pub second: bool,
    pub second_ready: bool,
}
pub(super) fn moment() -> Moment {
    let p = parts();
    // SAFETY: they stay, and only the thread that draws comes here.
    unsafe { Moment { frame: *p.frame, screen: *p.screen.cast(), time: *p.time_step, second: is(Ask::Second), second_ready: is(Ask::SecondReady) } }
}
pub(super) fn target_host() -> target::Host {
    let mut host = MaybeUninit::uninit();
    // SAFETY: C++ fills it.
    unsafe {
        (parts().targets)(&mut host);
        host.assume_init()
    }
}
/// # Safety
/// The targets are there, and only the thread that draws comes here.
pub(super) unsafe fn target_now<'a>(which: Target) -> Option<&'a target::Target> {
    target(which)
}
/// Draws the four corners from `first` on.
/// # Safety
/// Only the thread that draws
pub(super) unsafe fn four_corners(first: u32) {
    pass::corners_geometry(0);
    card().triangles(first, 4, 0, 2);
}
// ---- for volumes of fog, `fog/game.rs`

pub(super) fn bodies_near() -> fog::BodiesNear {
    parts().bodies
}
/// While volumes are made there is no weather and no camera yet.
pub(super) unsafe fn only_card() -> fog::Now {
    let screen = &*card().screen();
    let card = crate::gpu::dx11::card::Card { device: screen.device, context: screen.context.0 };
    let (view, projection, sky, ambient) = (NO_MATRIX, NO_MATRIX, Vec3::ZERO, Vec3::ZERO);
    fog::Now { card, view, projection, sky, ambient, near: 0.0, far: 0.0, time: 0.0, screen: [0; 2], msaa: 0, kept: null_mut(), screen_depth: null_mut() }
}
pub(super) unsafe fn for_fog() -> fog::Now {
    let (p, r, w) = (parts(), card(), weather());
    fog::Now {
        view: r.transform_now(super::backend::Transform::View),
        projection: r.transform_now(super::backend::Transform::Project),
        sky: w.sky,
        ambient: w.ambient,
        near: (*p.numbers).near,
        far: w.far,
        time: *p.time,
        screen: *p.screen,
        msaa: options().dx10_msaa.into(),
        kept: kept(),
        screen_depth: (*r.screen()).base_zb.0,
        ..only_card()
    }
}
/// The model that all of the room at this place belongs to. Null: it is outside of the level.
pub(super) unsafe fn room_of(place: Vec3) -> *mut super::model::Visual {
    use super::{model::{kind, Visual}, sector};
    let at = sector::at(place);
    let Some(rooms) = sector::game().filter(|_| at != sector::NONE) else { return null_mut() };
    let root = rooms.root(at).visual.cast_mut().cast::<Visual>();
    if root.as_ref().is_some_and(|v| v.kind == kind::GROUP) { root } else { null_mut() }
}
/// What was counted of the lamps since the last time, for the developer's numbers on the screen
pub(crate) unsafe fn show_lamps(mut line: impl FnMut(String)) {
    let c = core::mem::take(&mut *parts().lamps);
    line(format!(" **** LV:{:2} **** ", c.drawn));
    line(format!("LP sh(in:{},vis:{},r:{}) pk({}/{})", c.shadowed, c.shadowed_seen, c.shadowed_drawn, c.shadowed_most, c.shadowed_seen_most));
    line(format!("LP uns p(in:{},r:{}) s(in:{},r:{})", c.round, c.round_drawn, c.cones, c.cones_drawn));
    line(format!("LP sh skip: inv[{}]", c.shadowed_unseen));
}
/// Work that profilers show under this name
pub(super) fn scope(name: Scope, mut work: &mut dyn FnMut()) {
    extern "C-unwind" fn call(work: *mut c_void) {
        unsafe { (*work.cast::<&mut dyn FnMut()>())() }
    }
    // SAFETY: it is called at once.
    unsafe { (parts().scope)(name, call, (&raw mut work).cast()) }
}

impl Made {
    unsafe fn new() -> Self {
        let things = ScreenThings::new();
        let named = |name| TextureRef::make(name, false);
        Self {
            brightness: [named(c"$user$tonemap_src"), named(c"$user$tonemap")],
            sky: [named(c"$user$env_s0"), named(c"$user$env_s1")],
            portal: ShaderRef::make_with(c"portal", None),
            eye: Eye { bloom: 0.5, brightness: 0.5, noise_time: 1.0 / 100.0, noise_at: [0; 2] },
            lights: lights::Bodies::new((*card().screen()).device),
            light_kept: super::lighting::Kept { marker: 5, cleared: 0, beams: 0, lamp_beams: 0, clouds: 0.0 },
            masks: masks::Masks::default(),
            things,
        }
    }
}
impl Drop for Made {
    fn drop(&mut self) {
        for texture in self.brightness.iter().chain(&self.sky).flatten() {
            // SAFETY: nobody draws now.
            unsafe { show(texture.address(), null_mut()) };
        }
    }
}

// ---- C interface, only for rigs: xr_rs_renderer.h of oracle/common/last_layers.sh ----
//
// SAFETY of all: only the thread that draws calls them, after the first two. The game may be called meanwhile.
#[allow(clippy::missing_safety_doc)]
pub(super) mod ffi {
    use super::*;
    use crate::graphics::detail_draw::xr_rs_meadow_is_old;
    
    

    /// Before anything is drawn. It stays.
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C" fn xr_rs_renderer_parts(parts: &'static Parts) {
        PARTS.store((&raw const *parts).cast_mut(), Ordering::Release);
    }
    /// The renderer starts, once it was told its options.
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_begin() {
        *MADE.at() = Some(Box::new(Made::new()));
    }
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_end() {
        rays::end();
        drop((*MADE.at()).take());
    }
    /// The screen will change. `has_level`: what is drawn of one is loaded
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_before_screen(has_level: bool) {
        if has_level && xr_rs_meadow_is_old() {
            unload_grass();
        }
        xr_rs_renderer_end();
    }
    /// It has changed. The first picture is not made, as not all it needs is there.
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_after_screen(has_level: bool) {
        xr_rs_renderer_begin();
        if has_level {
            if xr_rs_meadow_is_old() {
                load_grass();
            }
            ground_shaders();
        }
        picture::again();
    }
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_picture() {
        picture::draw();
    }
    /// Before each picture: the sizes that count as small, the room of the camera, and the sun. `fixed`: its shadows are those of the level.
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_calculate(fixed: bool) {
        let [width, height] = (*kept()).size;
        xr_rs_scene_sizes(width * height, (*numbers()).fov);
        crate::graphics::sector::xr_rs_rooms_follow_camera();
        let w = weather();
        crate::graphics::lamp::level::xr_rs_sun_update(&w.sun_direction, &w.sun_color, fixed);
    }
    /// What is drawn is nearer than all else (1), farther (2) or neither (0). It covers all of the target.
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_range(range: Range) {
        view::range(range);
    }

    // Icons for the inventory: straight onto the screen, or all in one picture

    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_icons_now() {
        picture::icons_now();
    }
    /// False: there is no such picture
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C" fn xr_rs_renderer_icons_size(size: &mut [u32; 2], resolution: &mut f32) -> bool {
        picture::icons_size(size, resolution)
    }
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_icons_begin() -> bool {
        picture::icons_begin()
    }
    #[no_mangle]
    pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_renderer_icons_end() {
        picture::icons_end();
    }
}
