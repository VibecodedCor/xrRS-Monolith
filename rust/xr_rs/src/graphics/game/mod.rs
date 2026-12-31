//! The renderer as the game knows it (`IRender_interface`, which C++ calls `Render`), and what it asks of the engine and of the game
//! around it. Ported from `src/Layers`: `r4.cpp`, `r4_loader.cpp`, `r__dsgraph_build.cpp`, `r__screenshot.cpp`, `ModelPool.cpp`,
//! `dxRenderDeviceRender.cpp`, `dx10HW.cpp`, `dx10SH_Texture.cpp`, `dx10ShaderLua.cpp`, `dx10GpuTimeline.cpp` and others.
//!
//! What is still C++ is asked through [`face`]. All the rest of the renderer asks through tables of functions (`Host`, `Engine`,
//! `Parts`), because the test rigs have their own; those of the game are filled here.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

pub(super) mod beside;
pub(crate) mod face;
pub(crate) mod level;
pub(crate) mod models;
pub(crate) use models::give_back;
pub(in crate::graphics) mod scenes;
pub(super) mod screen;
mod shaders;
pub(crate) mod textures;
pub(crate) use screen::sizes_of_the_monitor;
pub(crate) use textures::{screenshot_for_script, wants_picture};
pub(in crate::graphics) use textures::take_waiting;
pub(crate) mod windows;
pub(crate) use level::{mark_level, mark_object, xr_rs_mark_wall};

pub(crate) use beside::{before_picture, delete_models, forget as forget_work, parallel_render};
pub(crate) use level::{first_light, new_lamp};
pub(crate) use scenes::bones_of;
pub(crate) use textures::read_textures;
pub(crate) use models::{export_particles, import_particles};
pub(super) use scenes::{all as scenes, find_hands};
pub(super) use textures::{forget_old, give_targets, make_levels};

pub(crate) use level::{forget_marks_at, take_marks};
/// The graphics card that draws, or none yet
pub(in crate::graphics) fn adapter() -> crate::gpu::dx11::objects::Adapter1 {
    // SAFETY: it stays, and only changes when the renderer starts.
    unsafe { (*screen::screen()).adapter() }
}
use super::device::{exports::xr_rs_device_open, xr_rs_device_parts, Act, Parts};
use super::fog::game::{xr_rs_fog_begin, xr_rs_fog_end, xr_rs_fog_new_screen};
use super::lamp::game::xr_rs_lamps_free_left;
use super::model_pool::xr_rs_pool_delete_due;
use super::options::{xr_rs_renderer_jitter, xr_rs_renderer_options, Options};
use super::painter::xr_rs_painter_engine;
use super::renderer::{ffi as renderer, xr_rs_grass_reload};
use super::settings::{details_reload_pending, ps_r__gpu_timeline};
use super::upscaler::{self, xr_rs_upscalers_start, Upscaling};
use crate::engine_core::program::random;
use crate::engine_cpp::{now, List, OnIt, Told};
use crate::engine_device::{data, tell_no_more, tell_too};
use crate::frustum::Frustum;
use crate::grass::xr_rs_grass_frame;
use crate::gpu::dx11::screen::calls::xr_rs_screen_supported;
use crate::gpu::marks::{wide, xr_rs_mark_begin, xr_rs_mark_end, Mark};
use crate::gpu::renderdoc::{self, xr_rs_renderdoc_describe, xr_rs_renderdoc_is_there};
use crate::gpu::timeline::{xr_rs_timeline_forget, xr_rs_timeline_scope_begin, xr_rs_timeline_scope_end, NO_SCOPE};
use crate::graphics::backend::Renderer;
use crate::math::Vec3;
use crate::shader_bus_ffi::{self as bus, xr_rs_sb_allow, xr_rs_sb_old_command, SharedBus};
use crate::text_and_console::console_ffi::xr_rs_render_settings;
use crate::text_and_console::console_window::xr_rs_console_caller;
use crate::text_and_console::settings::Choice;
use crate::windows_api::Handle;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::mem::zeroed;
use core::ptr::null_mut;
use std::sync::OnceLock;

/// Something that only the thread that draws changes, and that stays where it is
struct Stays<T>(UnsafeCell<T>);
// SAFETY: as it says
unsafe impl<T> Sync for Stays<T> {}
impl<T> Stays<T> {
    const fn new(it: T) -> Self {
        Self(UnsafeCell::new(it))
    }
    fn at(&self) -> *mut T {
        self.0.get()
    }
}

/// `IRender_interface`. C++ reads all of it.
#[repr(C)]
pub struct Face {
    /// 0 for the picture, 1 for shadow maps. Things ask for it while they are looked for.
    pub(super) phase: u32,
    /// What is drawn of a level is loaded.
    pub(super) has_level: i32,
    /// What the camera sees
    pub(super) view: Frustum,
}
const _: () = assert!(core::mem::offset_of!(Face, view) == 8);

// SAFETY: zeros are no level, and nothing in sight.
static FACE: Stays<Face> = Stays::new(unsafe { zeroed() });
pub(super) fn it() -> *mut Face {
    FACE.at()
}
fn view() -> *mut Frustum {
    // SAFETY: only an address
    unsafe { &raw mut (*it()).view }
}
fn has_drawn_level() -> bool {
    // SAFETY: only the main thread changes it.
    unsafe { (*it()).has_level != 0 }
}

// SAFETY: numbers and switches
static OPTIONS: Stays<Options> = Stays::new(unsafe { zeroed() });
/// They change only when the renderer starts.
fn options() -> *mut Options {
    OPTIONS.at()
}

variables_for_cpp! {
    "?Render@@3PEAVIRender_interface@@EA" RENDER: *mut Face = null_mut();
}

// ---- before there is a graphics card ----

/// The game knows the renderer from now on, and the console its settings.
pub(crate) unsafe fn begin() {
    if !(&raw const RENDER).read().is_null() {
        return;
    }
    RENDER = it();
    screen::begin();
    static PARTS: OnceLock<Shared<Parts>> = OnceLock::new();
    /// Only the old engine had a use for it.
    static HALF_SIZE: Stays<[f32; 2]> = Stays::new([0.0; 2]);
    let parts = PARTS.get_or_init(|| {
        let d = data();
        Shared(Parts {
            screen: screen::screen(),
            screen_host: screen::host(),
            options: options(),
            level_loaded: &raw const (*it()).has_level,
            size: &raw mut (*d).size,
            target_size: &raw mut (*d).target,
            real_size: &raw const (*d).real,
            half_size: HALF_SIZE.at(),
            scale: &raw const (*d).scale,
            is_ready: &raw const (*d).is_ready,
            upscaling: Box::leak(Box::new(upscaling())),
            targets: give_targets,
            forget,
            act,
            is_shown,
            depth_of_field,
            screenshot,
            bus: the_bus,
            old_command,
        })
    });
    xr_rs_device_parts(&parts.0);
    xr_rs_render_settings();
}
use screen::Shared;

/// Whether this computer can draw with Direct3D 11
pub(crate) unsafe fn has_direct3d() -> bool {
    begin();
    xr_rs_screen_supported(screen::log)
}
/// The graphics card, with all that the renderer asks the engine for
pub(crate) unsafe fn open(window: Handle) {
    xr_rs_painter_engine(renderer::xr_rs_renderer_range, random());
    screen::tell_timeline();
    shaders::begin_drawing();
    xr_rs_device_open(window);
    shaders::begin();
}

unsafe fn upscaling() -> Upscaling<'static> {
    extern "C" fn log(text: *const c_char) {
        // SAFETY: a text
        unsafe { screen::log(text) }
    }
    let d = data();
    Upscaling { target: &(*d).target, real: &mut (*d).real, scale: &mut (*d).scale, log }
}

unsafe extern "C-unwind" fn forget() {
    Renderer::game().forget((*options()).dx10_msaa);
}
/// This picture is for the player and not for a scope.
unsafe extern "C-unwind" fn is_shown() -> bool {
    !face::is_for_scope() && !*face::the().scope_is_ready
}
unsafe extern "C-unwind" fn depth_of_field(places: &[f32; 3]) {
    crate::game_around::focus_usual(&Vec3::new(places[0], places[1], places[2]));
}
unsafe extern "C-unwind" fn screenshot(name: *const c_char) {
    textures::screenshot(0, name);
}
/// `ScreenshotMode`: 1 a side of a cube, 3 the map
pub(crate) unsafe fn picture_named(mode: u32, name: *const c_char) {
    textures::screenshot(mode, name);
}
/// `ViewBase`: what the camera sees
pub(crate) fn view_seen() -> *const Frustum {
    // SAFETY: only its address. It is there before any picture.
    unsafe { &raw const (*RENDER).view }
}
/// What `vid_mode` can be. Null: not known yet
pub(crate) unsafe fn sizes() -> *const Choice {
    (&raw const screen::MODES).read().cast_const()
}
/// What the player asked for with a key
pub(crate) unsafe fn screenshot_now() {
    textures::screenshot(0, core::ptr::null());
}
/// For a saved game, or where all pictures go
pub(crate) unsafe fn keep_picture(name: Option<&core::ffi::CStr>) {
    const FOR_SAVED_GAME: u32 = 2;
    match name {
        Some(name) => textures::screenshot(FOR_SAVED_GAME, name.as_ptr()),
        None => screenshot_now(),
    }
}
/// The shader bus. C++ makes it when somebody asks for the first time.
unsafe extern "C-unwind" fn the_bus() -> *const SharedBus {
    crate::shader_bus_ffi::game()
}
/// One of the old commands of mods, which the bus has in their place
unsafe extern "C-unwind" fn old_command(name: *const c_char) {
    let mut caller = [0; 256];
    xr_rs_console_caller(&mut caller);
    xr_rs_sb_old_command(bus::game(), name, caller.as_ptr().cast(), (*data()).is_ready != 0);
}

unsafe extern "C-unwind" fn act(what: Act) {
    match what {
        Act::Start => {
            the_bus();
            start();
            allow_bus();
        }
        Act::BeforeReset => renderer::xr_rs_renderer_before_screen(has_drawn_level()),
        Act::AfterReset => {
            renderer::xr_rs_renderer_after_screen(has_drawn_level());
            xr_rs_fog_new_screen();
        }
        Act::Count => {}
        Act::PresentStart => screen::presents(|record| (record.present[0], record.presented) = (now(), false)),
        Act::Presented => screen::presents(|record| record.presented = true),
        Act::PresentEnd => screen::presents(|record| record.present[1] = now()),
        Act::CallsEnd => screen::calls_end(),
    }
}
/// What mods can do with this graphics card
unsafe fn allow_bus() {
    // `XrRsBusAllow`
    const NUMBERS: u32 = 0;
    const SLOTS: u32 = 1;
    const BUFFERS: u32 = 2;
    const MASK: u32 = 3;
    const MASK_MSAA: u32 = 4;
    const TARGETS: u32 = 5;
    /// So many pictures a shader can read
    const PICTURES: u32 = 128;
    let bus = bus::game();
    for (what, value) in [(NUMBERS, 1), (SLOTS, PICTURES), (BUFFERS, 1), (MASK, 1), (MASK_MSAA, u32::from((*options()).dx10_msaa)), (TARGETS, 1)] {
        xr_rs_sb_allow(bus, what, value);
    }
}

// ---- its life, once there is a graphics card ----

static FRAME: Told<OnIt> = Told::new(&(on_frame as OnIt));
/// Before all others: `REG_PRIORITY_HIGH` and more
const FIRST: i32 = 0x3333_3333 + 0x1234_5678;

unsafe fn start() {
    if super::texture_budget::is_on() {
        crate::engine_core::say::say(super::texture_budget::report(0));
    }
    if crate::core_math::start::is_given("r4_stream_sky") {
        crate::engine_core::say::say("* [R4] Sky streaming enabled");
    }
    tell_too(List::Frame, FRAME.object() as _, FIRST);
    let (d, s) = (data(), &*screen::screen());
    let o = &mut *options();
    xr_rs_renderer_options(s.vendor, s.feature_level, o);
    xr_rs_renderer_jitter(&mut *(&raw mut (*d).jitter).cast());

    let host = upscaler::Host {
        sdks: &raw const upscaler::SDKS,
        screen: screen::screen(),
        target: &raw const (*d).target,
        real: &raw const (*d).real,
        hdr10: o.dx11_hdr10,
    };
    xr_rs_upscalers_start(&mut upscaling(), &host, o.ssfx.is_24, o.dx10_msaa);

    super::renderer::game::begin();
    renderer::xr_rs_renderer_begin();
    level::begin();
    models::begin();
    renderer::xr_rs_renderer_range(super::painter::Range::All);
    xr_rs_fog_begin();
}
/// Before the graphics card goes
pub(crate) unsafe fn end() {
    xr_rs_fog_end();
    models::end();
    renderer::xr_rs_renderer_end();
    xr_rs_timeline_forget();
    models::forget_particles();
    tell_no_more(List::Frame, FRAME.object() as _);
}

unsafe extern "C-unwind" fn on_frame(_: *mut c_void) {
    xr_rs_pool_delete_due(false);
    if details_reload_pending.get() {
        details_reload_pending.set(false);
        if has_drawn_level() {
            xr_rs_grass_reload();
        }
    }
    xr_rs_lamps_free_left();
    if has_drawn_level() {
        xr_rs_grass_frame();
    }
}

// ---- pictures ----

/// Tools that show what the graphics card does have this name for what is done in `work`, and the page of times too.
pub(super) unsafe fn marked<R>(name: &'static [u16], color: u32, work: impl FnOnce() -> R) -> R {
    struct Open(Mark);
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: it has begun.
            unsafe { xr_rs_mark_end(&self.0) }
        }
    }
    // SAFETY: zeros are none.
    let mut open = Open(zeroed());
    xr_rs_mark_begin((*screen::screen()).annotation.0, (*data()).frame, name.as_ptr(), color, &mut open.0);
    work()
}
/// `dx10_marker_color`
pub(super) const GREY: u32 = 0xff8a_8f98;

/// While RenderDoc captures: where the camera is
unsafe fn describe() {
    if !xr_rs_renderdoc_is_there() {
        return;
    }
    let d = &*data();
    let n = &d.numbers;
    let level = crate::the_level::name();
    xr_rs_renderdoc_describe(&renderdoc::Frame {
        number: d.frame,
        time: d.time.global,
        eye: [n.position.x, n.position.y, n.position.z],
        direction: [n.direction.x, n.direction.y, n.direction.z],
        fov: n.fov,
        aspect: n.aspect,
        width: d.size[0],
        height: d.size[1],
        is_second: face::is_for_scope().into(),
        level: if level.is_null() { c"".as_ptr() } else { level },
    });
}

/// `Calculate`: what the camera sees of the level is looked for.
pub(crate) unsafe fn look_around() {
    renderer::xr_rs_renderer_calculate((*options()).sunstatic);
}
/// `Render`: and drawn
pub(crate) unsafe fn draw_seen() {
    marked(wide!("CRender_Render"), GREY, || {
        describe();
        renderer::xr_rs_renderer_picture();
    });
}

/// Icons of the inventory that are drawn as models
pub(crate) mod icons {
    use super::super::hands::Look;
    use super::scenes::{self, all};
    use super::renderer;
    use crate::math::Matrix;
    use core::ptr::null_mut;

    /// The size of the picture for all of them and its pixels for each of the screen, if there is one
    pub(crate) unsafe fn picture() -> Option<([u32; 2], f32)> {
        let (mut size, mut resolution) = ([0; 2], 0.0);
        renderer::xr_rs_renderer_icons_size(&mut size, &mut resolution).then_some((size, resolution))
    }
    pub(crate) unsafe fn begin() -> bool {
        renderer::xr_rs_renderer_icons_begin()
    }
    pub(crate) unsafe fn end() {
        renderer::xr_rs_renderer_icons_end();
    }
    /// Models that are added belong to icons, or no longer.
    pub(crate) unsafe fn collect(on: bool) {
        (*all().icons).is_icon = on;
    }
    /// None of them belongs to an object of the world.
    pub(crate) unsafe fn no_owner() {
        scenes::set_object(all().icons, null_mut());
    }
    pub(crate) unsafe fn add(model: Look, place: &Matrix) {
        crate::graphics::scene::xr_rs_scene_add(all().icons, model.cast(), place);
    }
    /// All that was added, to the screen
    pub(crate) unsafe fn draw_direct() {
        renderer::xr_rs_renderer_icons_now();
    }
    pub(crate) unsafe fn model(name: &core::ffi::CStr) -> Look {
        crate::graphics::model_pool::xr_rs_pool_create(name.as_ptr(), false)
    }
    pub(crate) unsafe fn drop_model(model: Look) {
        super::give_back(model, false);
    }
}

for_cpp! {
    /// Something that is drawn outside of the renderer has this name on the page of times.
    "?ScopeBegin@IRender_interface@@QEAAIPEB_W@Z" fn scope_begin(_me: *mut Face, name: *const u16) -> u32 {
        if ps_r__gpu_timeline.get() != 0 { xr_rs_timeline_scope_begin(name) } else { NO_SCOPE }
    }
    "?ScopeEnd@IRender_interface@@QEAAXI@Z" fn scope_end(_me: *mut Face, scope: u32) {
        if scope != NO_SCOPE {
            xr_rs_timeline_scope_end(scope);
        }
    }
}
