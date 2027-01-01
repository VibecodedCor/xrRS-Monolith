//! What pictures ask of the engine: D3DX for files that Direct3D does not take as they are, other threads, the log, and what the
//! renderer draws into. And the pictures of the screen that players and scripts keep.

use super::screen::{log, screen, Shared};
use crate::core_math::start::is_given;
use crate::crash;
use crate::engine_core::configs::settings;
use crate::engine_core::files::write_whole;
use crate::engine_core::program::CORE;
use crate::engine_core::say::say;
use crate::engine_cpp::{during, During};
use crate::engine_device::data;
use crate::engine_settings::psTextureLOD;
use crate::file_system::game::files;
use crate::gpu::api::Object;
use crate::gpu::api::{making, Answer, Id};
use crate::gpu::api::textures::{through, Info, ThroughD3dx, Wish};
use crate::graphics::backend::Renderer;
use crate::graphics::screenshot::{self, xr_rs_screenshot, xr_rs_screenshot_texture};
use crate::graphics::settings::{
    ps_r4_hdr10_ui_nits, ps_r4_hdr10_whitepoint_nits, ps_r__tex_evict_age_frames, ps_r__tex_evict_batch_size, ps_r__tex_evict_enabled, ps_r_screenshot_token,
};
use crate::graphics::target;
use crate::graphics::texture_files::xr_rs_texture_skipped;
use crate::graphics::texture_upkeep::xr_rs_textures_stalled;
use crate::graphics::textures::{
    file_changed,
    xr_rs_texture_drop, xr_rs_texture_get, xr_rs_texture_load_now, xr_rs_texture_load_queued, xr_rs_texture_prefetch, xr_rs_texture_show, xr_rs_textures_count,
    xr_rs_textures_load_all, Host, Texture,
};
use crate::graphics::textures_ahead::xr_rs_textures_read_ahead;
use crate::{engine_core, workers};
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::ThreadId;
use std::time::Instant;

extern "system" {
    fn CoCreateInstance(class: *const Id, outer: Object, how: u32, face: *const Id, to: *mut Object) -> Answer;
    fn CreateStreamOnHGlobal(memory: *mut c_void, free: i32, to: *mut Object) -> Answer;
}

/// The smaller sizes of a picture out of its largest one: of each four the first
pub(in crate::graphics) unsafe extern "C-unwind" fn make_levels(picture: Object) {
    through::make_levels((*screen()).context.0, picture);
}

extern "C-unwind" fn skipped(path: *const c_char) -> i32 {
    // SAFETY: the engine has its settings before pictures, and these stay.
    unsafe {
        let listed: Vec<_> = settings().section(b"reduce_lod_texture_list").map_or(vec![], |of| of.lines().iter().map(|line| line.first.c_text()).collect());
        xr_rs_texture_skipped(path, listed.as_ptr(), listed.len() as u32, psTextureLOD.get(), true)
    }
}

fn refuses(answer: Answer, path: *const c_char) -> ! {
    // SAFETY: a text
    let path = unsafe { CStr::from_ptr(path) };
    crash::fatal([format!("Direct3D does not take a picture ({answer:#010x}): ").as_bytes(), path.to_bytes()].concat());
}
unsafe extern "C-unwind" fn look(through: *mut c_void, file: *const c_void, size: u32, to: &mut Info) {
    let me = &mut *through.cast::<ThroughD3dx>();
    match through::look(me, file, size) {
        Ok(info) => *to = info,
        Err(answer) => refuses(answer, me.path),
    }
}
unsafe extern "C-unwind" fn make(through: *mut c_void, file: *const c_void, size: u32, wish: &Wish) -> Object {
    let me = &*through.cast::<ThroughD3dx>();
    match through::make(me, (*screen()).device, file, size, wish) {
        Ok(picture) => picture,
        Err([answer, why]) => {
            say(format!("! Texture load HRESULT: 0x{answer:08X}; GetDeviceRemovedReason: 0x{why:08X}"));
            refuses(answer, me.path)
        }
    }
}

/// Loads go to other threads: Direct3D would get in the way of the one that draws.
extern "C-unwind" fn queue(texture: *mut Texture) {
    let texture = texture as usize;
    // SAFETY: who has the last count of it waits for this.
    workers::later(move || unsafe { xr_rs_texture_load_queued(host(), texture as *mut Texture) });
}
extern "C-unwind" fn all_at_once(textures: *const *mut Texture, count: u32) {
    if count == 0 {
        return;
    }
    // SAFETY: whoever asks for this holds them.
    let all = unsafe { core::slice::from_raw_parts(textures.cast::<usize>(), count as usize) };
    workers::each(all, |&texture| unsafe { xr_rs_texture_load_now(host(), texture as *mut Texture) });
}
extern "C-unwind" fn stop(what: *const c_char, which: *const c_char) {
    // SAFETY: texts
    let (what, which) = unsafe { (CStr::from_ptr(what).to_bytes(), CStr::from_ptr(which).to_bytes()) };
    crash::fatal([what, b": ", which].concat());
}

/// Loads it for somebody who will ask for it later.
pub(crate) unsafe fn prefetch_texture(name: *const c_char) {
    xr_rs_texture_prefetch(host(), name);
}

pub(super) extern "C" fn host() -> &'static Host {
    static ALL: OnceLock<Shared<Host>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        // SAFETY: only addresses. All of it stays.
        unsafe {
            let (screen, d) = (screen(), data());
            Shared(Host {
                device: (&raw const (*screen).device).cast(),
                context: (&raw const (*screen).context).cast(),
                binding: Renderer::game().binding(),
                frame: &raw const (*d).frame,
                clock: &raw const (*d).time_continual,
                ready: (&raw const (*d).is_ready).cast(),
                no_copies: (&raw const (*super::options()).no_ram_textures).cast(),
                unknown_bumps: is_given("r4_dev"),
                no_sharp: is_given("no_bump_mode1"),
                no_bumps: is_given("no_bump_mode2"),
                skipped,
                look,
                make,
                queue,
                all_at_once,
                log,
                stop,
            })
        }
    });
    &all.0
}

// ---- what the renderer draws into ----

extern "C-unwind" fn texture(name: *const c_char) -> *mut c_void {
    // SAFETY: a text
    unsafe { xr_rs_texture_get(host(), name).cast() }
}
extern "C-unwind" fn show(texture: *mut c_void, surface: Object) -> Object {
    // SAFETY: one that `texture` gave
    unsafe {
        let texture = texture.cast::<Texture>();
        xr_rs_texture_show(host(), &mut *texture, surface);
        (*texture).card.seen
    }
}
extern "C-unwind" fn release(texture: *mut c_void) {
    // SAFETY: as above
    unsafe { xr_rs_texture_drop(texture.cast()) }
}
/// For tools that show what the graphics card does
extern "C-unwind" fn tell_name(surface: Object, name: *const c_char) {
    if surface.is_null() || name.is_null() {
        return;
    }
    // SAFETY: a text, and an object of Direct3D
    unsafe {
        let name = CStr::from_ptr(name).to_bytes();
        if !name.is_empty() {
            making::tell_name(surface, name);
        }
    }
}
extern "C-unwind" fn refused(name: *const c_char, wish: &target::Wish, answer: i32) {
    // SAFETY: a text
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    say(format!(
        "! The graphics card cannot make the target {name}: {} x {}, format {}, samples {}, error 0x{answer:08x}",
        wish.size[0], wish.size[1], wish.format, wish.samples as i32
    ));
}
/// As things are now
pub(super) fn targets() -> target::Host {
    const LEVEL_11: u32 = 0xB000; // D3D_FEATURE_LEVEL_11_0
    // SAFETY: only the thread that draws changes them.
    unsafe {
        let s = &*screen();
        target::Host {
            device: s.device,
            ready: (*data()).is_ready != 0,
            standard_pattern: (*super::options()).dx10_msaa_opt,
            level_11: s.feature_level >= LEVEL_11,
            texture,
            show,
            release,
            tell_name,
            refused,
        }
    }
}
pub(in crate::graphics) unsafe extern "C-unwind" fn give_targets(to: &mut MaybeUninit<target::Host>) {
    to.write(targets());
}

// ---- pictures to keep ----

unsafe extern "C-unwind" fn write(for_screenshots: bool, name: *const c_char, data: *const u8, size: u32) {
    let name = CStr::from_ptr(name).to_bytes();
    let path = if for_screenshots { files().path_in(c"$screenshots$", name) } else { name.to_vec() };
    write_whole(&path, false, core::slice::from_raw_parts(data, size as usize));
    file_changed(&path);
}
static KEEPER: screenshot::Host = screenshot::Host {
    remake: through::remake,
    save: through::save,
    create: CoCreateInstance,
    stream: CreateStreamOnHGlobal,
    log,
    write,
};
unsafe fn wish(time: *const c_char) -> screenshot::Wish {
    let level = crate::the_level::name();
    screenshot::Wish {
        user: (&raw const CORE.user).cast(),
        time,
        level: if level.is_null() { c"mainmenu".as_ptr() } else { level },
        kind: ps_r_screenshot_token.get(),
        white: ps_r4_hdr10_ui_nits.get(),
        brightest: ps_r4_hdr10_whitepoint_nits.get(),
    }
}

/// `delayed_texture_shot`: a picture that a script wants
struct Shot {
    path: CString,
    size: [f32; 2],
    encoding: i32,
}
/// Pictures that are taken when the next one is about to be shown: the game asks for them beside the thread that draws, or after a
/// picture that was only for a scope.
struct Waiting {
    of_player: bool,
    for_scripts: Vec<Shot>,
    /// Who draws
    thread: Option<ThreadId>,
}
static WAITING: Mutex<Waiting> = Mutex::new(Waiting { of_player: false, for_scripts: Vec::new(), thread: None });
fn waiting() -> MutexGuard<'static, Waiting> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}
/// `ScreenshotPending`: so the next picture has to be drawn, also if nobody sees the window.
pub(crate) fn wants_picture() -> bool {
    let waiting = waiting();
    waiting.of_player || !waiting.for_scripts.is_empty() || crate::engine_device::was_for_scope() || crate::interface::main_menu::takes_picture()
}
/// `DoAsyncScreenshot`: a picture is drawn, and not shown yet.
pub(in crate::graphics) unsafe fn take_waiting() {
    let (of_player, for_scripts) = {
        let mut all = waiting();
        all.thread = Some(std::thread::current().id());
        if crate::engine_device::was_for_scope() {
            return;
        }
        (core::mem::take(&mut all.of_player), core::mem::take(&mut all.for_scripts))
    };
    if of_player {
        screenshot(0, core::ptr::null());
    }
    for shot in for_scripts {
        xr_rs_screenshot_texture(&*screen(), &KEEPER, &wish(c"".as_ptr()), shot.path.as_ptr(), &shot.size, shot.encoding);
    }
}

/// `ScreenshotMode`: 0 as it is, 1 and 3 square ones, 2 for a saved game
pub(in crate::graphics) unsafe fn screenshot(mode: u32, name: *const c_char) {
    if mode == 0 {
        let mut all = waiting();
        if all.thread != Some(std::thread::current().id()) || crate::engine_device::was_for_scope() {
            all.of_player = true;
            return;
        }
    }
    let mut time = [0; 64];
    let time = engine_core::texts::timestamp(time.as_mut_ptr());
    xr_rs_screenshot(&*screen(), &KEEPER, &wish(time), mode, name);
}

/// For scripts: a file for the folder of textures, of any size, from the next picture that is shown. `encoding` is `DxEncoding`.
pub(crate) unsafe fn screenshot_for_script(path: &CStr, size: [f32; 2], encoding: i32) {
    if (*data()).is_ready == 0 {
        return;
    }
    let mut name = path.to_bytes().to_vec();
    if !name.rsplit(|&c| c == b'\\' || c == b'/').next().unwrap_or_default().contains(&b'.') {
        name.extend(b".dds");
    }
    let path = CString::new(files().path_in(c"$game_textures$", &name)).unwrap_or_default();
    waiting().for_scripts.push(Shot { path, size, encoding });
}

for_cpp! {
    /// `Screenshot`: names in [`screenshot`]
    "?Screenshot@IRender_interface@@QEAAXW4ScreenshotMode@1@PEBD@Z" fn keep_picture(_me: *mut super::Face, mode: u32, name: *const c_char) {
        screenshot(mode, name);
    }
}
/// `ResourcesPrefetchCreateTexture`: it is loaded with those that a level needs.
pub(crate) unsafe fn prefetch(name: *const c_char) {
    xr_rs_texture_prefetch(host(), name);
}
/// Loads all that are not loaded
pub(crate) unsafe fn load_all() {
    if (*data()).is_ready == 0 {
        return;
    }
    say(format!("CResourceManager::DeferredUpload -> START, size = {}", xr_rs_textures_count(None)));
    let began = Instant::now();
    xr_rs_textures_load_all(host());
    say(format!("texture loading time: {}", began.elapsed().as_millis()));
}


pub unsafe fn read_ahead() { xr_rs_textures_read_ahead(host()); }

/// Those that a level may need. For any thread
pub(crate) unsafe fn read_textures() {
    during(During::Textures, || {
        read_ahead();
        load_all();
    });
}

/// Those that nobody has drawn for long
pub(in crate::graphics) unsafe fn forget_old() {
    if ps_r__tex_evict_enabled.get() != 0 && (*data()).is_ready != 0 {
        xr_rs_textures_stalled((*data()).frame, ps_r__tex_evict_age_frames.get() as u32, ps_r__tex_evict_batch_size.get() as u32);
    }
}
