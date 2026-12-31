//! The loading screen of `CApplication` (`src/xrEngine/x_ray.cpp`): from the first to the last of those who load, its stages, texts
//! and pictures, and the level that is entered. How it looks is in [`crate::graphics::loading`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

mod engine;
mod levels;

use crate::callback_lists::{xr_rs_callbacks_add, xr_rs_callbacks_remove};
use crate::configs;
use crate::core_math::start::is_given;
use crate::engine_core::memory::in_use_text;
use crate::engine_device::reshade;
use crate::text_and_console::settings::execute;
use crate::engine_cpp::{self as cpp, during, say, the, During, List, OnIt, Told};
use crate::engine_settings::psLoadingScreenEarly;
use crate::graphics::loading::Loading;
use crate::graphics::shaders::Shader;
use crate::text_and_console::game_font::GameFont;
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;
use core::sync::atomic::{
    AtomicBool, AtomicPtr,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use levels::{stages, Levels};
use std::ffi::CString;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// One that the renderer counts for us
struct Picture(*mut Shader);
// SAFETY: the renderer counts with atomics, and any thread may drop one.
unsafe impl Send for Picture {}
unsafe impl Sync for Picture {}
impl Picture {
    fn new(name: &CStr) -> Option<Arc<Self>> {
        Some(Arc::new(Picture(engine::picture(name))))
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: it is ours, and this is the only time.
            unsafe { engine::drop_picture(self.0) };
        }
    }
}

/// The picture with the bar, those beside it, and that of the level
#[derive(Clone, Default)]
struct Pictures {
    screen: Option<Arc<Picture>>,
    sides: Option<Arc<Picture>>,
    level: Option<Arc<Picture>>,
}

#[derive(Default)]
struct Screen {
    /// How many load
    users: u32,
    stage: i32,
    stages: i32,
    /// The title, the number of the tip, and the tip
    texts: [CString; 3],
    pictures: Pictures,
    /// When the stage began
    since: Option<Instant>,
}

static LEVELS: Levels = Levels::new();
static SCREEN: LazyLock<Mutex<Screen>> = LazyLock::new(Mutex::default);
/// The font of the engine, or null
pub(crate) fn font() -> *mut GameFont {
    FONT.load(Acquire)
}
static FONT: AtomicPtr<GameFont> = AtomicPtr::new(null_mut());

unsafe fn open_font() {
    const SECTION: &CStr = c"ui_font_letterica18_russian";
    let settings = &*cpp::settings();
    match FONT.load(Acquire).as_mut() {
        Some(font) => font.open_section(settings, SECTION, false),
        None => FONT.store(Box::into_raw(Box::new(GameFont::of_section(settings, SECTION, false, false))), Release),
    }
}
/// # Safety
/// Nobody writes with it any more.
pub(crate) unsafe fn close_font() {
    let font = FONT.swap(null_mut(), AcqRel);
    if !font.is_null() {
        drop(Box::from_raw(font));
    }
}

/// Never held while something else is called
fn screen() -> MutexGuard<'static, Screen> {
    SCREEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The picture of the level. An empty name: none
fn show(picture: &[u8]) {
    let new = if picture.is_empty() { None } else { Picture::new(&CString::new(picture).unwrap_or_default()) };
    let _old = core::mem::replace(&mut screen().pictures.level, new);
}

fn is_early() -> bool {
    psLoadingScreenEarly.get() != 0
}

fn log_time(since: Option<Instant>) {
    configs::log(format!("* phase time: {} ms", since.map_or(0, |s| s.elapsed().as_millis())).as_bytes());
}

/// `CApplication::LoadBegin`
pub(crate) unsafe fn begin() {
    let is_first = {
        let mut s = screen();
        s.users = s.users.wrapping_add(1);
        s.users == 1
    };
    if !is_first {
        return;
    }
    let h = the();
    *h.is_loaded = 0;
    *h.is_complete = 0;
    engine::keep_shader_files(true);
    open_font();
    let (new, sides) = (Picture::new(c"ui\\ui_actor_loadgame_screen"), Picture::new(c"ui\\ui_actor_widescreen_sidepanels.dds"));
    let _old = {
        let now = &mut screen().pictures;
        (core::mem::replace(&mut now.screen, new), core::mem::replace(&mut now.sides, sides))
    };
    (*h.discord).loads(true);
    if is_early() {
        show(&LEVELS.early());
    }
    let mut s = screen();
    s.since = Some(Instant::now());
    s.stage = 0;
}

/// `CApplication::LoadEnd`
pub(crate) unsafe fn end() {
    let since = {
        let mut s = screen();
        s.users = s.users.wrapping_sub(1);
        if s.users != 0 {
            return;
        }
        s.since
    };
    log_time(since);
    // What developers want to see in the log when everybody has loaded
    if ["dbg", "dbgdev", "dbgact", "dbgbullet"].into_iter().any(is_given) {
        say(format!("* phase cmem: {}", in_use_text(true)));
        execute(b"stat_memory");
    }
    *the().is_loaded = 1;
    engine::keep_shader_files(false);
    LEVELS.forget_early();
}

/// `CApplication::load_draw_internal`: in a picture that has begun
unsafe fn draw_inside() {
    engine::clear();
    reshade::draw();
    let ([width, height], is_active) = engine::window();
    let (pictures, texts, stage, stages) = {
        let s = screen();
        (s.pictures.clone(), s.texts.clone(), s.stage, s.stages)
    };
    let shader = |p: &Option<Arc<Picture>>| p.as_ref().map_or(null_mut(), |p| p.0);
    let l = Loading {
        width,
        height,
        stage,
        stages,
        screen: shader(&pictures.screen),
        sides: shader(&pictures.sides),
        level: shader(&pictures.level),
        font: FONT.load(Acquire),
        title: texts[0].as_ptr(),
        tip_number: texts[1].as_ptr(),
        tip: texts[2].as_ptr(),
    };
    engine::draw(&l, is_active);
}

/// `CApplication::LoadDraw`: a whole picture, unless nobody loads any more
pub(crate) unsafe fn draw() {
    if *the().is_loaded == 0 && engine::begin() {
        draw_inside();
        engine::end();
    }
}

/// `CApplication::LoadStage`
pub(crate) unsafe fn next_stage(game_type: i32, alife: &[u8]) {
    let since = {
        let mut s = screen();
        s.stage = s.stage.wrapping_add(1);
        s.stages = stages(game_type, alife);
        s.since.replace(Instant::now())
    };
    log_time(since);
    draw();
}

/// A title, the number of a tip, and the tip
pub(crate) fn show_texts(texts: [&[u8]; 3]) {
    screen().texts = texts.map(|t| CString::new(&t[..t.len().min(LONGEST)]).unwrap_or_default());
}

/// `CApplication::destroy_loading_shaders`: nobody shows it any more.
unsafe fn gone() {
    let _old = core::mem::take(&mut screen().pictures);
    (*the().discord).loads(false);
    *the().is_complete = 1;
}

/// `CApplication::Level_Set`
pub(crate) fn enter(number: u32) {
    if let Some(picture) = LEVELS.enter(number as usize, is_early()) {
        show(&picture);
    }
}

/// `CApplication::Level_ID`: the number of a level, and enters it if `enters`
pub(crate) unsafe fn level(name: &[u8], version: &[u8], enters: bool) -> Option<u32> {
    let is_new = engine::mount(name, version);
    if is_new {
        LEVELS.scan();
    }
    let number = LEVELS.find(name).map(|n| n as u32);
    if let Some(number) = number.filter(|_| enters) {
        enter(number);
    }
    if is_new {
        crate::persistent::files_changed();
    }
    number
}

/// `CApplication::LoadScreenSetLevelLogo`
pub(crate) fn choose(level: &[u8]) {
    if !is_early() {
        LEVELS.forget_early();
    } else if let Some(picture) = Some(level).filter(|level| !level.is_empty()).and_then(|level| LEVELS.choose_early(level)) {
        if screen().users != 0 {
            show(&picture);
        }
    }
}

/// How long a text of the loading screen can be, a `string2048`
const LONGEST: usize = 2047;

/// The application begins.
pub(crate) fn open() {
    LEVELS.scan();
}
/// The application ends.
pub(crate) fn close() {
    let _old = core::mem::take(&mut *screen());
    LEVELS.clear();
    FONT.store(null_mut(), Release);
}
pub(crate) fn no_texts() {
    screen().texts = Default::default();
}
/// Another game begins: no level is entered.
pub(crate) fn leave() {
    LEVELS.leave();
}

// ---- the picture over those that nobody sees: `CLoadScreenRenderer` ----

static IS_SHOWN: AtomicBool = AtomicBool::new(false);
pub(crate) fn is_shown() -> bool {
    IS_SHOWN.load(Relaxed)
}
static OBJECT: Told<OnIt> = Told::new(&{
    unsafe extern "C-unwind" fn on_render(_: *mut c_void) {
        during(During::LoadingScreen, || draw_inside());
    }
    on_render as OnIt
});

pub(crate) unsafe fn show_itself(waits_for_key: bool) {
    if !IS_SHOWN.swap(true, Relaxed) {
        xr_rs_callbacks_add(&mut *the().list(List::Render), OBJECT.object(), 0, 0);
        *the().needs_key = waits_for_key;
    }
}
pub(crate) unsafe fn hide() {
    if IS_SHOWN.swap(false, Relaxed) {
        xr_rs_callbacks_remove(&mut *the().list(List::Render), OBJECT.object());
        gone();
        *the().needs_key = false;
    }
}

/// C interface, declared in `src/xrEngine/xr_rs_loading.h`
///
/// # Safety of all of these
/// Texts end with a zero or are null. Only the thread that draws calls them, but any may enter a level.
#[allow(clippy::missing_safety_doc)]
mod ffi {
    

}

/// `g_bootComplete`: nothing is behind the screen any more.
pub fn is_complete() -> bool {
    // SAFETY: the engine has it for as long as it runs
    unsafe { *the().is_complete != 0 }
}
