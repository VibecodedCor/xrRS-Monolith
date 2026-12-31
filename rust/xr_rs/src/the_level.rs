//! The level that is played, as a client of its own server: its name and the options it was started with, how it starts, what its messages do,
//! how objects come into the world, and what it tells the server. Takes the place of most of `CLevel` in `src/xrGame`.
//!
//! In which order things happen is in `level_order.rs`, what waits to happen in `level_events.rs`, single rules in `level_client.rs`, and who
//! hears what in `level_heard.rs`. `IGame_Level` and `CLevel` are how C++ sees the level. `src/xrGame/Level.cpp` has what is still C++: the
//! server, the objects and the scripts. Any of that can come back here, and scripts throw, so nothing is borrowed while the game is asked.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::items::on_screen::Hands;
use crate::player::Player;
use crate::configs::SharedStr;
use crate::entities::fields::{set_own_text, set_text, ALifeItemWeaponFields, ALifeObjectFields, AbstractFields, Entity};
use crate::entities::kinds::Kind;
use crate::entities::packets;
use crate::environment::{self, Environment};
use crate::game_around::show_tip;
use crate::game_server;
use crate::level_client::*;
use crate::level_events::{LevelEvents, Takes};
use crate::level_order::{self, Ask, Start};
use crate::{level_heard, level_input, level_picture};
use crate::ltx;
use crate::navigation::zones_ffi::{xr_rs_zones_clear, xr_rs_zones_here};
use crate::net_packet::{self, NetPacket, NET_PACKET_SIZE_LIMIT};
use crate::crews::ffi::xr_rs_crews_end;
use crate::attached::life;
use crate::attached::owner::{self as fastened, Named};
use crate::camera_lists::{show_no_effect, Cameras};
use crate::cdb::Tri;
use crate::engine_cpp::{self, the, told, Hears, List};
use crate::work_lists::xr_rs_later;
use crate::engine_device::beside::xr_rs_script_memory_from;
use crate::engine_device::{self, data};
use crate::engine_settings::{flags, psDeviceFlags};
use crate::ai_space::xr_rs_ai_unload;
use crate::attached;
use crate::configs::Config;
use crate::engine_core::configs::{self, config_of, Ini};
use crate::engine_settings::flags::mtPhysics;
use crate::graphics::hands;
use crate::navigation::here;
use crate::object::{self as known, Object};
use crate::physics::show;
use crate::physics::the_world::{create_physics_world, destroy_physics_world, physics_world};
use crate::scripts::engine::engine;
use crate::scripts::saved_games::xr_rs_saved_game_level;
use crate::scripts::{cleaning, threads};
use crate::events;
use crate::file_system::game::files;
use crate::{crash, game_orders, object_lists, object_pool, persistent, quests, shader_bus_ffi, shots, stats, the_game, things};
use crate::interface::overlay;
use crate::interface::tutorial_run::xr_rs_tutorials_stop;
use crate::game_settings::{flags::*, *};
use crate::core_math::start;
use crate::game_sound::calls::hear;
use crate::game_sound::level::LevelSounds;
use crate::graphics::renderer::marks;
use crate::graphics::upscaler::latency_mark;
use crate::graphics::library::xr_rs_textures_keep_necessary;
use crate::graphics::texture_upkeep::xr_rs_textures_memory;
use crate::graphics::textures;
use crate::graphics::wallmark;
use crate::interface::game_windows::{self, xr_rs_game_windows_begin_anew, xr_rs_game_windows_connected};
use crate::input::owner;
use crate::interface::map_marks::{xr_rs_map_marks_end, xr_rs_map_marks_forget_list, xr_rs_map_marks_start, xr_rs_map_marks_tell_lost, xr_rs_map_marks_update};
use crate::interface::screen::{HIGH, LOW, NORMAL};
use crate::items::gun::Arm;
use crate::items::prices_ffi::xr_rs_traders_end;
use crate::level_space::LevelSpace;
use crate::materials::xr_rs_materials_translate;
use crate::object_lists::ObjectLists;
use crate::rules::ffi::exports;
use crate::rules::relations;
use crate::scripts::markers::xr_rs_script_markers_forget;
use crate::senses::Touching;
use crate::stats::{Counted, Timer};
use crate::the_game::Time as GameTime;
use crate::leftovers::calls::{self, xr_rs_calls_clear};
use crate::leftovers::spawn_waits::{xr_rs_spawn_waits_came, xr_rs_spawn_waits_clear, xr_rs_spawn_waits_end};
use crate::object::Object as Known;
use crate::whole::{Deed, What};
use crate::level_files::Things;
use crate::reactions::shown::clear_shown;
use crate::loading_screen;
use crate::scripts::lights::xr_rs_script_lights_update;
use crate::stalkers::animations::ffi::xr_rs_stalker_animations_forget_models;
use crate::rules::Game as Asked;
use crate::text_and_console::{console_ffi::execute, console_window};
use core::mem::{offset_of, size_of};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use core::cell::{Cell, RefCell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr;
use std::ffi::CString;

/// Of the messages that only the level sends
mod sent {
    pub const UPDATE: u16 = 0;
    pub const SAVE_GAME: u16 = 16;
    pub const SAVE_PACKET: u16 = 17;
    pub const CONNECTION_DATA: u16 = 24;
}

const OWNERSHIP_TAKE: u16 = 1;
const OWNERSHIP_REJECT: u16 = 3;
const DESTROY: u16 = 8;
const DESTROY_REJECT: u16 = 9;

/// `M_SPAWN_OBJECT_LOCAL`, `M_SPAWN_UPDATE`
const LOCAL: u16 = 1;
const HAS_UPDATE: u16 = 1 << 6;

/// So much may still come into a packet with what objects save
const MOST_TO_SAVE: u32 = 8 * 1024;
/// and there is room for so much of the options.
const OPTIONS: usize = 4096;


/// What the renderer has of the level
#[cfg(windows)]
mod picture {
    use crate::core_code::stream::Reader;
    use crate::crash;
    use crate::engine_core::files;
    use crate::graphics::game::{self, level, models, textures, RENDER};

    /// `fsL_HEADER` and `XRCL_PRODUCTION_VERSION`
    const HEADER: u32 = 1;
    const VERSION: u16 = 14;

    pub(super) unsafe fn draw() {
        game::look_around();
        game::draw_seen();
    }
    /// The file `level`
    pub(super) unsafe fn load() {
        let file = files::fs_open(&*files::FS, c"$level$".as_ptr(), c"level".as_ptr());
        if file.is_null() {
            crash::fatal("The level has no file 'level'.");
        }
        let header = Reader::new((*file).whole()).and_then(|mut all| all.open_chunk(HEADER)).ok().flatten().and_then(|chunk| chunk.reader().r_u16().ok());
        if header != Some(VERSION) {
            crash::fatal("Incompatible level version.");
        }
        level::load(RENDER, file);
        files::fs_close(&*files::FS, &mut { file });
    }
    pub(super) unsafe fn unload() {
        level::unload(RENDER);
    }
    pub(super) unsafe fn load_textures() {
        textures::load_all();
    }
    pub(super) unsafe fn clear_models() {
        models::clear(RENDER, 0);
    }
}
/// In a test program there is no renderer.
#[cfg(not(windows))]
mod picture {
    pub(super) unsafe fn draw() {}
    pub(super) unsafe fn load() {}
    pub(super) unsafe fn unload() {}
    pub(super) unsafe fn load_textures() {}
    pub(super) unsafe fn clear_models() {}
}

/// `level.ltx`
fn open_config() -> *mut Ini {
    if !files().exists(Some(c"$level$"), b"level.ltx") {
        crash::fatal("Can't find level configuration file 'level.ltx'.");
    }
    Box::into_raw(Box::new(configs::make(&files().path_in(c"$level$", b"level.ltx"), true, true, true)))
}
unsafe fn close_config(config: *mut Ini) {
    if !config.is_null() {
        configs::ini_drop(&mut *config);
        drop(Box::from_raw(config.cast::<core::mem::ManuallyDrop<Ini>>()));
    }
}

unsafe fn make_physics(level: *const LevelSpace) {
    create_physics_world(psDeviceFlags.get() & mtPhysics != 0, level, ptr::null_mut(), ptr::null_mut());
}
unsafe fn end_physics() {
    if !physics_world().is_null() {
        destroy_physics_world();
        xr_rs_calls_clear(calls::Which::Steps);
    }
}

/// What can be done beside a frame
#[derive(Clone, Copy)]
enum Beside {
    Map,
    Sounds,
    Scripts,
    Bullets,
}
/// On another thread, until the frame ends
unsafe extern "C-unwind" fn later(what: *mut c_void) {
    const ALL: [Beside; 4] = [Beside::Map, Beside::Sounds, Beside::Scripts, Beside::Bullets];
    it().beside(ALL[what.addr()])
}

/// `Latency...` for the graphics card
mod latency {
    pub const BEGINS: u32 = 0;
    pub const ENDS: u32 = 1;
}

/// All of it. C++ sees the first part.
#[repr(C)]
pub struct Level {
    // ---- `IGame_Level` ----
    objects: *mut ObjectLists,
    /// Of the objects: who has which number
    numbers: *const AtomicUsize,
    space: UnsafeCell<LevelSpace>,
    cameras: *mut Cameras,
    /// It takes objects.
    is_ready: AtomicI32,
    /// `CInifile`
    config: Cell<*mut c_void>,

    // ---- `CLevel` ----
    /// `CObject`: whom the player controls
    attachments: UnsafeCell<Named>,

    // ---- C++ knows nothing of the rest ----
    /// What the player may not pick up for a while
    denied: Touching,
    name: UnsafeCell<SharedStr>,
    version: RefCell<CString>,
    server_options: RefCell<CString>,
    client_options: RefCell<CString>,
    start: Cell<Start>,
    /// The server has sent all that was there when the level came.
    configured: Cell<bool>,
    events: LevelEvents,
    /// Its particles and the sounds that wait. Only the main thread uses them.
    things: RefCell<Option<Things>>,
    /// Its sounds and its music, which another thread can update
    sounds: Mutex<LevelSounds>,
    /// The player wants another track.
    skips_track: AtomicBool,
    /// Packets that nobody uses. They are too big for the stack.
    spare: RefCell<Vec<Box<NetPacket>>>,
}

fn c_text(what: impl Into<Vec<u8>>) -> CString {
    CString::new(what).unwrap_or_default()
}

/// The first text of a packet, without its end
fn text_of(p: &mut NetPacket) -> CString {
    c_text(p.r_string_z().unwrap_or_default())
}

const _: () = assert!(
    offset_of!(Level, space) == 16 && offset_of!(Level, is_ready) == 80 && offset_of!(Level, attachments) == 96 && size_of::<Named>() == 24
);

/// Null without a level. The main thread makes and deletes it.
#[no_mangle]
#[allow(non_upper_case_globals)]
pub static g_pGameLevel: AtomicPtr<Level> = AtomicPtr::new(ptr::null_mut());
/// What hangs in the level. There is one.
pub(crate) unsafe fn attachments() -> *mut Named {
    now().expect("something hangs in no level").attachments.get()
}
fn now() -> Option<&'static Level> {
    // SAFETY: it stays until the level ends, which the main thread does while no other one asks.
    unsafe { g_pGameLevel.load(Relaxed).as_ref() }
}
fn it() -> &'static Level {
    now().expect("there is a level")
}
pub(crate) fn is_there() -> bool {
    now().is_some()
}
/// Of the music
pub(crate) fn skip_track() {
    it().skips_track.store(true, Relaxed)
}
/// The server reads what begins with the kind of a message.
pub(crate) fn send_bytes(packet: &[u8]) {
    it().with_copy(packet, |p| it().send(p));
}
pub(crate) fn is_ready() -> bool {
    now().is_some_and(Level::is_ready)
}
/// Null without a level
pub(crate) fn name() -> *const c_char {
    let Some(level) = now() else { return ptr::null() };
    let name = level.name().c_text();
    if name.is_null() { c"".as_ptr() } else { name }
}
/// What the level that is played says of itself, `level.ltx`
pub(crate) fn config<'a>() -> Option<&'a Config> {
    let config = now()?.config.get();
    // SAFETY: it goes with the level, as whoever asks for it does.
    (!config.is_null()).then(|| unsafe { &*config_of(config.cast()) })
}
/// Was this game saved on the level that is played?
fn is_saved_here(game: &CStr) -> bool {
    // SAFETY: a text
    !crate::alife::simulator::xr_rs_alife().is_null() && here::level_number() == Some(unsafe { xr_rs_saved_game_level(game.as_ptr()) }.into())
}
/// The clock of the game's weather goes on from here, as fast as said.
pub(crate) fn set_weather_clock(milliseconds: i32, factor: f32) {
    the_game::xr_rs_game_set_clock(true, milliseconds as i64 as u64, factor);
}

// SAFETY of all calls of C++: these functions take what is given, and objects are used while they are there.
impl Level {
    unsafe fn new() -> Level {
        let objects = ObjectLists::open();
        Level {
            objects,
            numbers: (*objects).numbers(),
            space: UnsafeCell::new(LevelSpace::EMPTY),
            cameras: Cameras::begin(false),
            is_ready: AtomicI32::new(0),
            config: Cell::new(ptr::null_mut()),
            attachments: UnsafeCell::default(),
            denied: Touching::default(),
            name: UnsafeCell::new(SharedStr::NULL),
            version: RefCell::default(),
            server_options: RefCell::default(),
            client_options: RefCell::default(),
            start: Cell::new(Start::NEW),
            configured: Cell::new(false),
            events: LevelEvents::new(),
            things: RefCell::new(Some(Things::new())),
            sounds: Mutex::default(),
            skips_track: AtomicBool::new(false),
            spare: RefCell::default(),
        }
    }

    fn stop(&self, why: &str) -> ! {
        crash::fatal(why)
    }

    fn log(&self, what: impl Into<Vec<u8>>) {
        engine_cpp::say(what.into());
    }

    fn objects(&self) -> &ObjectLists {
        // SAFETY: as long as the level
        unsafe { &*self.objects }
    }

    fn ok<T>(&self, result: net_packet::Result<T>) -> T {
        result.unwrap_or_else(|error| self.stop(&error.to_string()))
    }

    /// Does something with an empty packet.
    fn with_packet<T>(&self, work: impl FnOnce(&mut NetPacket) -> T) -> T {
        let spare = self.spare.borrow_mut().pop();
        let mut p = spare.unwrap_or_else(NetPacket::new);
        (p.count, p.r_pos) = (0, 0);
        let result = work(&mut p);
        self.spare.borrow_mut().push(p);
        result
    }

    /// The packet is copied: what it brings may bring more.
    fn with_copy(&self, packet: &[u8], work: impl FnOnce(&mut NetPacket)) {
        self.with_packet(|p| {
            self.ok(p.construct(packet));
            work(p);
        });
    }

    /// The server reads it at once.
    fn send(&self, p: &mut NetPacket) {
        game_server::xr_rs_server_message(p);
    }

    fn is_ready(&self) -> bool {
        self.is_ready.load(Relaxed) != 0
    }

    /// Of the level that is played. It changes only while the level starts, and with a saved game.
    fn name(&self) -> &SharedStr {
        unsafe { &*self.name.get() }
    }

    fn copy(text: &RefCell<CString>) -> CString {
        text.borrow().clone()
    }

    fn bytes(text: &RefCell<CString>) -> Vec<u8> {
        text.borrow().as_bytes().to_vec()
    }

    fn set_options(which: &RefCell<CString>, mut to: Vec<u8>, room: usize) {
        to.truncate(room - 1);
        which.replace(c_text(to));
    }

    // ---- what the server tells ----

    /// `ClientReceive`: everything that has come. Events and objects wait until the events of the frame are gone through.
    fn receive(&self, at_once: Option<bool>) {
        self.with_packet(|p| {
            while game_server::now().is_some_and(|server| server.next_for_level(p)) {
                if p.count >= 2 {
                    self.hear(p, at_once);
                }
            }
        });
    }

    fn hear(&self, p: &mut NetPacket, at_once: Option<bool>) {
        use message::*;
        let wait = |packet: &[u8]| {
            self.events.push(packet);
            if let Some(ahead) = at_once {
                self.events.work_off(ahead, self);
            }
        };
        let kind = u32::from(p.r_begin().0);
        match kind {
            SPAWN if !self.is_ready() => self.log("! Unconventional M_SPAWN received : the level is not ready"),
            SPAWN | EVENT => wait(p.bytes()),
            EVENT_PACK => unpack(&p.bytes()[2..]).for_each(wait),
            NEW_CLIENT => {
                if the_game::begin_on_level() {
                    self.new_game();
                }
            }
            GAME_STATE => {
                if self.ok(the_game::read(p)) {
                    unsafe { environment::xr_rs_environment_invalidate(weather()) };
                }
            }
            CONFIGURED => self.configured.set(true),
            RELOAD_GAME | LOAD_GAME | CHANGE_LEVEL => {
                xr_rs_script_memory_from(None);
                let saved = if kind == LOAD_GAME { text_of(p) } else { CString::default() };
                if !saved.is_empty() && is_saved_here(&saved) {
                    game_orders::load_here(saved.as_bytes());
                } else {
                    self.start_anew();
                }
            }
            SAVE_GAME => self.save_states(MOST_TO_SAVE),
            _ => {}
        }
    }

    /// `MakeReconnect`: leaves the level and starts one with these options, unless it leaves already
    fn start_anew(&self) {
        if !events::waits(c"KERNEL:disconnect") {
            game_orders::start_anew(&Self::bytes(&self.server_options), &Self::bytes(&self.client_options));
        }
    }

    /// `cl_Process_Event`
    fn tell(&self, to: u16, kind: u16, p: &mut NetPacket) {
        let find = |id| self.objects().numbered(id);
        let Some(object) = find(to) else { return };
        // SAFETY: it is in the lists of the level.
        let tell = |object: Known, kind: u16, p: &mut NetPacket| unsafe { _ = object.is_told(Deed::of(What::Event, kind.into(), p)) };
        if kind != DESTROY_REJECT {
            return tell(object, kind, p);
        }
        // It lets go of another one, which goes then.
        let at = p.r_tell();
        let other = find(self.ok(p.r_u16()));
        p.r_seek(at);
        tell(object, OWNERSHIP_REJECT, p);
        if let Some(other) = other {
            tell(other, DESTROY, p);
        }
    }

    // ---- objects ----

    fn done(&self, e: Entity, result: Result<(), crate::server_entity::SpawnError>) {
        if let Err(error) = result {
            self.stop(&format!("The packet of an object is wrong: {error}, {}", String::from_utf8_lossy(e.of::<AbstractFields>().name.text())));
        }
    }

    /// `cl_Process_Spawn`: an object from the packet of its server object
    fn spawn_from(&self, p: &mut NetPacket) {
        p.r_begin();
        let section = text_of(p);
        // SAFETY: a server object of its own, until it is freed below
        unsafe {
            let made = game_server::make_one(&section);
            if made.is_null() {
                self.stop(&section.to_string_lossy());
            }
            let e = Entity::new(made);
            let all = || e.of::<AbstractFields>();
            e.spawn_read(p);
            if all().flags & HAS_UPDATE != 0 {
                self.done(e, packets::update_read(e.kind(), e, p, game_server::time_of_frame()));
            }
            if e.fits_renderer() {
                all().flags |= LOCAL;
                self.bring(e);
            }
            game_server::delete(e);
        }
    }

    /// `g_sv_Spawn`
    fn bring(&self, e: Entity) {
        let all = || e.of::<AbstractFields>();
        let name = c_text(all().name.text());
        let failed = |why: &str| self.log([b"! Failed to spawn entity '", name.as_bytes(), b"'", why.as_bytes()].concat());
        let Some(object) = (unsafe { self.objects().create(&name) }) else { return failed(", O is nullptr") };
        // SAFETY: it is new, and so is what the server says of it.
        if !unsafe { object.is_told(Deed::of(What::Comes, 0, e.address())) } {
            failed(", net_Spawn failed");
            things::leaves(object);
            xr_rs_spawn_waits_end(object.id());
            // SAFETY: nobody else has it.
            return unsafe { self.objects().delete(object) };
        }
        unsafe { xr_rs_spawn_waits_came(object) };
        let id = object.id();
        let (flags, parent) = (all().flags, all().id_parent);
        if is_player(flags) {
            // SAFETY: both are there.
            unsafe {
                play(object);
            }
        }
        if parent != NOBODY {
            self.with_packet(|p| {
                self.ok(p.w_u16(id));
                self.tell(parent, OWNERSHIP_TAKE, p);
            });
        }
    }

    /// `spawn_item`: a new object, for the server or as a server object for the one who asks
    fn ask_for(&self, section: &CStr, at: &[f32; 3], vertex: u32, parent: u16, give: bool) -> *mut AbstractFields {
        // SAFETY: a server object of its own, and nobody else has it yet
        unsafe {
            let made = game_server::make_one(section);
            if made.is_null() {
                self.stop(&format!("Cannot find item with section {}", section.to_string_lossy()));
            }
            let e = Entity::new(made);
            if e.is(Kind::ALifeDynamicObject) {
                let object = e.of::<ALifeObjectFields>();
                if here::has_level() {
                    object.node_id = vertex;
                }
                if let Some(place) = here::place_of(vertex) {
                    object.graph_id = place;
                }
            }
            if e.is(Kind::ALifeItemWeapon) {
                // Weapons come with a full magazine.
                e.of::<ALifeItemWeaponFields>().ammo_elapsed = self.events.number(section, c"ammo_mag_size") as u16;
            }
            let all = e.of::<AbstractFields>();
            set_text(&mut all.name, section.as_ptr());
            set_own_text(&mut all.name_replace, section.as_ptr());
            all.position = crate::math::Vec3::new(at[0], at[1], at[2]);
            all.rp = 0xff;
            all.id = NOBODY;
            all.id_parent = parent;
            all.id_phantom = NOBODY;
            all.flags = LOCAL;
            all.respawn_time = 0;
            if give {
                return made;
            }
            self.with_packet(|p| {
                e.spawn_write(p, true);
                self.send(p);
            });
            game_server::delete(e);
            ptr::null_mut()
        }
    }

    // ---- what the level tells the server ----

    /// `ClientSend`: where everything is
    fn send_states(&self) {
        const MOST_OF_ONE: u32 = 2 * 1024;
        self.with_packet(|p| {
            let mut next = 0;
            loop {
                self.ok(p.w_begin(sent::UPDATE));
                next = unsafe { self.objects().write_states((&raw mut *p).cast(), next, MOST_OF_ONE) };
                if p.count <= 2 {
                    break;
                }
                self.send(p);
            }
        });
    }

    /// `ClientSave`: all that has something to save, several things in one packet
    fn save_states(&self, most: u32) {
        self.with_packet(|p| {
            let mut at = 0;
            loop {
                self.ok(p.w_begin(sent::SAVE_PACKET));
                loop {
                    // SAFETY: what is in the lists of the level is there.
                    let Some(object) = (unsafe { self.objects().next(&mut at, |object| !object.goes() && object.is_saved()) }) else { break };
                    let place = self.ok(p.w_u16(object.id()).and_then(|()| p.w_chunk_open16()));
                    unsafe { object.is_told(Deed::of(What::SaveState, 0, &raw mut *p)) };
                    self.ok(p.w_chunk_close16(place));
                    // The next one could need as much.
                    if most >= NET_PACKET_SIZE_LIMIT as u32 - p.w_tell() {
                        break;
                    }
                }
                if p.count <= 2 {
                    break;
                }
                self.send(p);
            }
        });
    }

    fn save_after_crash(&self, saves: &[CrashSave], most: i32) {
        let name = crash_save_name(saves, most, |file| self.log([b"!error getting save number from ", file].concat()));
        self.with_packet(|p| {
            self.ok(p.w_begin(sent::SAVE_GAME).and_then(|()| p.w_string_z(&name)).and_then(|()| p.w_u8(1)));
            self.send(p);
        });
    }

    // ---- the start ----

    /// `net_Start`
    fn begin(&self, server: &[u8], client: &[u8], player: &[u8]) {
        Self::set_options(&self.client_options, with_players_name(client, &player[..player.len().min(63)]), 1024);
        self.server_options.replace(c_text(server));
        self.start.set(Start::NEW);
    }

    /// The next step of the start
    fn step(&self) -> Outcome {
        let mut now = self.start.get();
        self.ordered(|game| now = level_order::start(game, now));
        self.start.set(now);
        match (now.is_done(), now.is_good) {
            (false, _) => Outcome::GoesOn,
            (true, true) => Outcome::Plays,
            (true, false) => Outcome::GivenUp,
        }
    }

    fn show_title(&self) {
        // SAFETY: the main thread
        unsafe {
            persistent::show_loading();
            show_tip(name());
        }
    }

    /// The number of the level. It is entered with this.
    fn number(&self) -> Option<u32> {
        let version = Self::copy(&self.version);
        // SAFETY: the main thread
        unsafe { loading_screen::level(self.name().text(), version.to_bytes(), true) }
    }

    /// New objects wait until their models are loaded, but not while the game starts.
    fn waits_for_models() -> bool {
        spawn_antifreeze.get() != 0 && unsafe { *the().is_complete } != 0
    }

    fn do_beside(&self, is_beside: u32, what: Beside) {
        if is_beside != 0 {
            xr_rs_later(what as usize as *mut c_void, later);
        } else {
            self.beside(what);
        }
    }

    fn beside(&self, what: Beside) {
        match what {
            Beside::Map => unsafe { xr_rs_map_marks_update() },
            Beside::Sounds => self.update_sounds(),
            // SAFETY: they have a lock.
            Beside::Bullets => unsafe { shots::work() },
            Beside::Scripts => {
                if mt_ph_commander.get() != 0 {
                    self.play_calls();
                }
                unsafe { cleaning::step() };
            }
        }
    }

    fn sounds(&self) -> MutexGuard<'_, LevelSounds> {
        self.sounds.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update_sounds(&self) {
        let device = data();
        // SAFETY: nobody writes them while something is done beside the frame.
        let (is_hidden, now) = unsafe { ((*device).hidden_left != 0, (*device).time.global_ms) };
        if engine_device::is_paused() || is_hidden {
            return;
        }
        let skips = self.skips_track.swap(false, Relaxed);
        let time_of_day = the_game::time(GameTime::Game).map_or(0, |time| xr_rs_time_of_day(time));
        self.sounds().update(skips, time_of_day, now);
    }

    /// What lies beside the level's own file: particles, sounds, music, reverbs and what muffles sounds
    fn load_things(&self, game: u32) {
        let files = files();
        let open = |name: &[u8]| {
            let path = files.path_in(c"$level$", name);
            files.exists(None, &path).then(|| files.open(&path)).flatten().map(|file| (path, file))
        };
        if let Some((path, file)) = open(b"level.ps_static") {
            let damaged = self.things.borrow_mut().as_mut().map_or(0, |things| things.play_static_particles(&file, game));
            if damaged != 0 {
                self.log([b"! ", &path[..], format!(" is damaged, {damaged} of the particles of the level are left out").as_bytes()].concat());
            }
        }

        let mut sounds = self.sounds();
        if let Some((_, file)) = open(b"level.snd_static") {
            if sounds.add_statics(&file).is_err() {
                self.stop("level.snd_static is damaged");
            }
        }
        sounds.begin();
        let config = configs::of_game();
        let tracks = config.section(self.name().text()).and_then(|level| level.line(b"music_tracks")).map(|line| line.second.text());
        if let Some(tracks) = tracks.filter(|name| !name.is_empty()) {
            match config.section(tracks) {
                Some(tracks) => sounds.add_tracks(tracks.lines()),
                None => self.stop(&format!("Can't open section '{}'", String::from_utf8_lossy(tracks))),
            }
        }
        drop(sounds);

        // A level without them does not keep those of the last one.
        let (zones, walls) = (open(b"level.snd_env"), open(b"level.som"));
        hear(zones.as_ref().map(|(_, file)| &file[..]), walls.as_ref().map(|(_, file)| &file[..]));
    }

    /// Of scripts and the game that wait for their time
    fn play_calls(&self) {
        unsafe { threads::go_on(threads::OF_LEVEL) };
        calls::update(calls::Which::Contacts);
        calls::update(calls::Which::Scripts);
    }

    /// What stays of a level when all its objects have gone
    fn clear_world(&self) {
        // SAFETY: the main thread
        unsafe {
            fastened::clear(self.attachments.get());
            life::delete_going();
        }
        unsafe { shots::forget_all() };
        xr_rs_calls_clear(calls::Which::Contacts);
        xr_rs_calls_clear(calls::Which::Scripts);
        xr_rs_zones_clear(xr_rs_zones_here());
        xr_rs_game_windows_begin_anew();
        unsafe { cleaning::all() };
        xr_rs_stalker_animations_forget_models();
        unsafe { picture::clear_models() };
        if let Some(marks) = unsafe { marks::xr_rs_wm_game().as_ref() } {
            wallmark::xr_rs_wm_clear(marks);
        }
        xr_rs_spawn_waits_clear();
        clear_shown(false);
    }

    /// `-$name value` of the command line is a command for the console.
    fn play_command_line() {
        let given = the().params().to_bytes();
        let Some(at) = given.windows(2).position(|two| two == b"-$") else { return };
        let mut words = given[at + 2..].split(|&c| c == b' ').filter(|word| !word.is_empty());
        let (name, value) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        execute([name, value].join(&b' '));
    }

    /// What the level is asked in its start, its frame and its end.
    fn answer(&self, what: Ask, a: u32) -> u32 {
        // SAFETY: only the main thread changes them, and it is this one.
        let (now, frame, hidden) = (|| unsafe { (*data()).time.global }, || unsafe { (*data()).frame }, || unsafe { (*data()).hidden_left });
        let is_on = |setting: u32| -> u32 { (g_mt_config.get() & setting != 0).into() };
        match what {
            // ---- a frame ----
            Ask::BeginSimulation => latency_mark(latency::BEGINS),
            Ask::UpdateMarks => {
                if let Some(marks) = unsafe { marks::xr_rs_wm_game().as_ref() } {
                    wallmark::xr_rs_wm_update(marks, now());
                }
            }
            Ask::FeelDenied => self.denied.allow_expired(unsafe { (*data()).time.global_ms }),
            Ask::PlayBullets => measure(|all| &mut all.test_0, || {
                unsafe { shots::play() };
                self.do_beside(is_on(mtBullets), Beside::Bullets);
            }),
            Ask::Receive => {
                let at_once = start::is_given("debug_ge").then(Self::waits_for_models);
                measure(|all| &mut all.net_received, || self.receive(at_once));
            }
            Ask::PlayEvents => self.events.work_off(Self::waits_for_models(), self),
            Ask::HasNewObjects => return self.events.waiting().1,
            Ask::MakeNewObjects => self.events.bring(self),
            Ask::TellRemovedSpots => unsafe { xr_rs_map_marks_tell_lost() },
            Ask::IsMapParallel => return is_on(mtMap),
            Ask::UpdateMap => self.do_beside(a, Beside::Map),
            Ask::AreTasksHere => return (mt_TaskManager.get() == 0 && hidden() == 0).into(),
            Ask::UpdateTasks => unsafe { quests::update() },
            Ask::UpdateWorld => {
                unsafe {
                    self.objects().engine_frame(false);
                    overlay::frame();
                }
            }
            Ask::SetTimeOfDay => self.set_time_of_day(),
            Ask::AreCallsParallel => return (mt_ph_commander.get() != 0).into(),
            Ask::PlayCalls => self.play_calls(),
            Ask::AreSoundsParallel => return is_on(mtLevelSounds),
            Ask::UpdateSounds => self.do_beside(a, Beside::Sounds),
            Ask::IsCleaningParallel => return is_on(mtLUA_GC),
            Ask::CleanScripts => self.do_beside(a, Beside::Scripts),
            Ask::UpdateAttachments => unsafe { fastened::update(ptr::null_mut(), frame()) },
            Ask::UpdateLights => xr_rs_script_lights_update(now()),
            Ask::EndSimulation => latency_mark(latency::ENDS),

            // ---- between client and server ----
            Ask::IsConfigured => return self.configured.get().into(),
            Ask::SendStates => measure(|all| &mut all.net_sent, || self.send_states()),
            Ask::HasServer => return game_server::now().is_some().into(),
            Ask::UpdateServer => measure(|all| &mut all.net_server, || game_server::here().frame()),

            // ---- all objects go ----
            Ask::IsNear => return (psDeviceFlags.get() & flags::rsDisableObjectsAsCrows != 0).into(),
            Ask::SetNear => {
                let others = psDeviceFlags.get() & !flags::rsDisableObjectsAsCrows;
                psDeviceFlags.set(if a != 0 { others | flags::rsDisableObjectsAsCrows } else { others });
            }
            Ask::ClearServer => game_server::here().clear(),
            Ask::CountFrame => {
                level_heard::forget_all();
                // Objects ask whether they had their turn in this frame.
                unsafe { (*data()).frame = (*data()).frame.wrapping_add(1) };
            }
            Ask::UpdateObjects => unsafe { self.objects().engine_frame(false) },
            Ask::DestroyObjects => unsafe { self.objects().destroy_doomed() },
            Ask::CountObjects => return self.objects().count_all(),
            Ask::TellLeft => self.log(format!("Objects removal next loop. Active objects count={a}")),
            Ask::DestroyInOrder => self.objects().destroy_in_order(a != 0),
            Ask::ClearWorld => self.clear_world(),

            // ---- the end ----
            Ask::TellEnd => self.log("- Disconnect"),
            Ask::CloseWindows => {
                if let Some(windows) = game_windows::now() {
                    unsafe { windows.close_all() };
                }
            }
            Ask::StopTutorials => unsafe { xr_rs_tutorials_stop(false) },
            Ask::SetNotReady => self.is_ready.store(0, Relaxed),
            Ask::ForgetConfigured => self.configured.set(false),
            Ask::EndEngineLevel => unsafe { self.end_objects() },
            Ask::EndServer => unsafe { game_server::end() },
            Ask::ForgetScripts => {
                xr_rs_script_memory_from(None);
                unsafe { cleaning::all() };
            }

            // ---- the start ----
            Ask::IsSingle => return (!self.server_options.borrow().is_empty() && persistent::is_single_wanted()).into(),
            Ask::MakeServer => game_server::begin(),
            Ask::HasAlife => return persistent::has_alife().into(),
            Ask::BeginLoading => unsafe { loading_screen::begin() },
            Ask::ShowLoading => unsafe { persistent::show_loading() },
            Ask::LoadLevel => unsafe { self.load(a) },
            Ask::MakePhysics => {
                unsafe {
                    make_physics(self.space.get());
                    hear_exchange(true);
                }
            }
            Ask::LoadTextures => unsafe { picture::load_textures() },
            Ask::LoadWindows => unsafe { overlay::xr_rs_overlay_begin() },
            Ask::BeginPrecache => unsafe { engine_device::hide(60, true, true) },
            Ask::EndLoading => unsafe { loading_screen::end() },
            Ask::LoadBullets => unsafe { shots::load() },
            Ask::PlayCommandLine => Self::play_command_line(),
            Ask::TellWindows => {
                if let Some(windows) = game_windows::now() {
                    unsafe { xr_rs_game_windows_connected(windows) };
                }
            }
            Ask::TellOnlySingle => {
                let server = Self::bytes(&self.server_options);
                let options = if server.is_empty() { Self::bytes(&self.client_options) } else { server };
                self.log([b"! Only games of a single player can be started: [", &options[..], b"]"].concat());
            }
            Ask::NameLevel => {
                let options = Self::bytes(&self.server_options);
                self.version.replace(c_text(level_version(&options)));
                set_text(unsafe { &mut *self.name.get() }, c_text(level_name(&options)).as_ptr());
                self.show_title();
                return self.number().is_some().into();
            }
            Ask::TellNoLevel => self.log([b"Can't find level: ", self.name().text()].concat()),
            Ask::StartServer => {
                let options = Self::copy(&self.server_options);
                let Some(name) = (unsafe { game_server::start(&options) }) else { return 0 };
                set_text(unsafe { &mut *self.name.get() }, name.as_ptr());
                self.show_title();
                return 1;
            }
            Ask::TellNoServer => self.log("! Failed to start server."),
            Ask::MakeClientOptions => {
                let options = with_server(&Self::bytes(&self.client_options), &Self::bytes(&self.server_options));
                Self::set_options(&self.client_options, options, OPTIONS);
            }
            Ask::JoinServer => {
                game_server::join();
                return 1;
            }
            Ask::FindLevel => {
                self.version.replace(c_text(level_version(&Self::bytes(&self.server_options))));
                if let Some(number) = self.number() {
                    return number + 1;
                }
                let version = Self::bytes(&self.version);
                self.log([b"! Level (name:", self.name().text(), b"), (version:", &version, b"), not found"].concat());
            }
            Ask::AskForData => self.with_packet(|p| {
                self.ok(p.w_begin(sent::CONNECTION_DATA));
                self.send(p);
            }),
        }
        0
    }

    /// `OnRender`
    unsafe fn draw(&self) {
        level_picture::draw(|what| {
            use level_picture::Ask;
            match what {
                Ask::HasGame => return the_game::has_begun(),
                Ask::IsConsoleOpen => return console_window::is_open(),
                Ask::IsThroughScope => return unsafe { (*engine_device::device::device()).second.is_drawn_in((*data()).frame) },
                Ask::Names => {
                    crate::player_pick_up::draw_waiting_names();
                }
                Ask::World => {
                    picture::draw();
                }
                Ask::Bullets => {
                    shots::draw();
                }
                Ask::Bodies => {
                    self.show_bodies();
                }
            }
            false
        });
    }

    /// Every object and every attachment of the level shows its body, if somebody wants to see them.
    unsafe fn show_bodies(&self) {
        if !show::is_wanted() {
            return;
        }
        let mut all = vec![0; self.objects().count_all() as usize];
        let count = self.objects().copy_all(0, &mut all);
        for object in all[..count].iter().filter_map(|&object| known::Object::new(object as *mut c_void)) {
            if !object.is(known::Kind::PhysicsShellHolder) {
                continue;
            }
            if let Some(body) = object.body() {
                let model = object.visual();
                show::xr_rs_debug_shapes_body(body, if model.is_null() { ptr::null_mut() } else { hands::bones(model.cast()) }, &object.place());
            }
        }
        fastened::each(self.attachments.get(), |t| unsafe {
            if !(*t).body.is_null() {
                show::xr_rs_debug_shapes_body((*t).body, attached::bones::bones(t), &*(*t).at);
            }
        });
    }

    /// Those that `level.ltx` names
    fn start_scripts(&self) {
        let names = config().and_then(|config| config.section(b"level_scripts")?.line(b"script")).map_or(&b""[..], |line| line.second.text());
        // SAFETY: scripts are there as long as the program.
        let engine = unsafe { engine() };
        engine.remove_process(threads::OF_LEVEL);
        engine.add_process(threads::OF_LEVEL, threads::named(names));
    }

    // ---- what the engine did ----

    /// `IGame_Level::Load`: what is there before any object
    unsafe fn load(&self, number: u32) {
        if self.is_ready() {
            return;
        }
        object_pool::wait_for_reads();
        loading_screen::enter(number);
        self.config.set(open_config().cast());
        persistent::show_loading();
        persistent::show_loading();
        (*self.space.get()).load(|tris, count| name_materials(tris, count));
        level_heard::connect(true);
        overlay::make();
        picture::load();
        environment::xr_rs_environment_enter_level(weather());
        persistent::show_loading();
        relations::read_tables(&crate::weather_config::Config::over(things::settings()));

        self.is_ready.store(1, Relaxed);
        owner::capture(level_input::receiver());
        in_pictures(true);
        in_frames(true);
        let bus = shader_bus_ffi::game();
        shader_bus_ffi::xr_rs_sb_level_loaded(bus);
        shader_bus_ffi::xr_rs_sb_dump(bus, start::is_given("dbg"));
        xr_rs_script_memory_from(Some(cleaning::calls));
    }

    /// The server says which game it is.
    fn new_game(&self) {
        self.load_things(persistent::kind());
        // SAFETY: the main thread
        unsafe { environment::xr_rs_environment_rain_anew(weather()) };
        self.start_scripts();
        self.set_time_of_day();
        overlay::show(true);
    }

    fn set_time_of_day(&self) {
        let Some(time) = the_game::time(GameTime::Weather).map(|time| xr_rs_time_of_day_seconds(time)) else { return };
        // SAFETY: the main thread
        unsafe { environment::xr_rs_environment_set_time(weather(), time, the_game::factor(true)) };
    }

    /// `IGame_Level::net_Stop`. Objects may need some rounds until all that they own is destroyed as well.
    unsafe fn end_objects(&self) {
        for _ in 0..6 {
            self.objects().engine_frame(false);
            self.objects().destroy_doomed();
        }
        self.objects().leave();
        owner::release(level_input::receiver());
        self.is_ready.store(0, Relaxed);
    }

    fn ordered(&self, order: impl FnOnce(Asked<Ask>)) {
        let answer = |what, a, _| self.answer(what, a);
        order(Asked(&answer));
    }
}

fn weather() -> *mut Environment {
    persistent::weather().expect("there is a game")
}

/// Someone measures for the page of statistics.
fn measure(which: impl FnOnce(&'static mut Counted) -> &'static mut Timer, work: impl FnOnce()) {
    let timing = stats::begin(which);
    work();
    timing.end();
}

/// The materials in the triangles get their numbers in the library.
unsafe fn name_materials(tris: *mut Tri, count: u32) {
    let done = xr_rs_materials_translate(tris, count);
    if done < count {
        let wrong = (*tris.add(done as usize)).material();
        crash::failed("the triangles of the level", format!("Game material '{wrong}' not found"), &[]);
    }
}

/// The first thing in the server's options
pub(crate) fn level_name(options: &[u8]) -> &[u8] {
    let name = options.split(|&c| c == b'/').next().unwrap_or_default();
    ltx::trim(&name[..name.len().min(63)])
}

impl Takes for Level {
    fn spawn(&self, packet: &[u8]) {
        self.with_copy(packet, |p| self.spawn_from(p));
    }

    fn event(&self, to: u16, what: u16, packet: &[u8]) {
        self.with_copy(packet, |p| self.tell(to, what, p));
    }
}

/// How a step of the start ended
enum Outcome {
    GoesOn,
    Plays,
    /// The level has to go.
    GivenUp,
}

// ---- the only one ----

told!(FRAME, it().ordered(level_order::frame));
told!(PICTURE, it().draw());
told!(EXCHANGE, exchange());

/// The turn of the server
fn exchange() {
    if let Some(level) = now().filter(|_| !engine_device::is_paused()) {
        level.ordered(level_order::exchange);
    }
}
/// It has a turn in each frame, or on the other thread. False: no more
unsafe fn hear_exchange(on: bool) {
    let who = EXCHANGE.object() as *const c_void;
    engine_device::tell_no_more(List::FrameBeside, who);
    engine_device::tell_no_more(List::Frame, who);
    if !on {
        return;
    }
    if psDeviceFlags.get() & flags::mtNetwork != 0 {
        engine_device::tell_too(List::FrameBeside, who, HIGH + 2);
    } else {
        engine_device::tell_too(List::Frame, who, LOW - 2);
    }
}
unsafe fn in_list(list: List, who: &'static Hears, on: bool) {
    let who = who.object() as *const c_void;
    if on { engine_device::tell_too(list, who, NORMAL) } else { engine_device::tell_no_more(list, who) }
}
/// It has its frames. The menu can stop them.
pub(crate) unsafe fn in_frames(on: bool) {
    in_list(List::Frame, &FRAME, on);
}
/// It is drawn.
pub(crate) unsafe fn in_pictures(on: bool) {
    in_list(List::Render, &PICTURE, on);
}

/// Steps are left until it can be played. Any thread may ask.
static LOADS: AtomicBool = AtomicBool::new(false);
pub(crate) fn is_loading() -> bool {
    LOADS.load(Relaxed)
}

extern "C-unwind" fn log_line(line: *const c_char) {
    // SAFETY: a line for the log
    engine_cpp::say(unsafe { CStr::from_ptr(line) }.to_bytes());
}
unsafe extern "C-unwind" fn forget_denied(level: *mut c_void, object: usize) {
    (*level.cast::<Level>()).denied.allow(object as *mut c_void);
}

/// A level without anything in it
///
/// # Safety
/// The main thread, as for all of these
pub(crate) unsafe fn make() {
    let level = Box::into_raw(Box::new(Level::new()));
    g_pGameLevel.store(level, Relaxed);
    object_lists::listen(false, level.cast(), forget_denied);
    textures::xr_rs_textures_list(log_line);
    xr_rs_map_marks_start();
    quests::start();
    shots::begin();
    Hands::make();
    engine_cpp::say(the().params().to_bytes());
}

/// `net_Start`: it is loaded in the next frames.
///
/// # Safety
/// These are texts or null.
pub(crate) unsafe fn start(server: *const c_char, client: *const c_char) {
    loading_screen::begin();
    #[cfg(windows)]
    let player = crate::engine_core::program::name_of_player();
    #[cfg(not(windows))]
    let player = b"";
    it().begin(text(server), text(client), player);
    LOADS.store(true, Relaxed);
}

/// The next step of loading. The loading screen is drawn in between.
///
/// # Safety
/// See [`make`].
pub(crate) unsafe fn load_step() {
    match it().step() {
        Outcome::GoesOn => return,
        Outcome::Plays => {}
        Outcome::GivenUp => {
            engine_cpp::say("! Failed to start client. Check the connection or level existance.");
            delete();
            execute("main_menu on");
        }
    }
    LOADS.store(false, Relaxed);
}

/// `net_Stop`
///
/// # Safety
/// See [`make`].
pub(crate) unsafe fn stop() {
    it().ordered(level_order::stop);
}

/// # Safety
/// See [`make`]. It was stopped, if it has begun.
pub(crate) unsafe fn delete() {
    LOADS.store(false, Relaxed);
    let level = it();
    if let Some(hands) = Hands::now() {
        hands.delete();
    }
    fastened::clear(level.attachments.get());
    life::delete_going();
    level.log("- Destroying level");
    end_physics();
    level.things.take();
    level.sounds().clear();
    xr_rs_zones_clear(xr_rs_zones_here());
    xr_rs_crews_end();
    xr_rs_spawn_waits_clear();
    xr_rs_script_markers_forget();
    engine().remove_process(threads::OF_LEVEL);
    the_game::end_on_level();
    // The thread loads models. It must have left before the level and the pool of models are torn down.
    if !level.events.close() {
        level.log("! the model prefetch thread did not stop within a minute");
    }
    shots::end();
    xr_rs_calls_clear(calls::Which::Contacts);
    xr_rs_calls_clear(calls::Which::Scripts);
    xr_rs_ai_unload();
    xr_rs_map_marks_end();
    quests::end();
    xr_rs_traders_end(); // the next game has prices of its own
    set_text(&mut *level.name.get(), ptr::null());

    crate::frame_calls::wait();
    if start::is_given("nes_texture_storing") {
        xr_rs_textures_keep_necessary();
    }
    close_config(level.config.replace(ptr::null_mut()).cast());
    picture::unload();
    crate::work_lists::forget();
    Cameras::end(level.cameras);
    in_pictures(false);
    in_frames(false);
    hear_exchange(false);
    show_no_effect();
    level_heard::connect(false);
    textures::xr_rs_textures_list(log_line);
    level.log(format!("* [ D3D ]: textures[{} K]", xr_rs_textures_memory().all() / 1024));
    level_heard::forget_all();

    let level = g_pGameLevel.load(Relaxed);
    object_lists::listen_no_more(false, level.cast());
    (*(*level).space.get()).forget();
    ObjectLists::close((*level).objects);
    g_pGameLevel.store(ptr::null_mut(), Relaxed);
    drop(Box::from_raw(level));
}

/// Something comes into the world, as if the level had asked its server for it.
///
/// # Safety
/// `section` is a text that ends with 0.
pub(crate) unsafe fn spawn_item(section: *const c_char, at: crate::math::Vec3, cell: u32, parent: u16, give: bool) -> *mut AbstractFields {
    now().map_or(ptr::null_mut(), |level| unsafe { level.ask_for(CStr::from_ptr(section), &[at.x, at.y, at.z], cell, parent, give) })
}

/// Sends the server what was made with `give`, and takes it apart.
///
/// # Safety
/// It is from [`spawn_item`].
pub(crate) unsafe fn send_made(made: *mut AbstractFields) {
    let e = unsafe { Entity::new(made) };
    if let Some(level) = now() {
        level.with_packet(|p| unsafe {
            e.spawn_write(p, true);
            level.send(p);
        });
    }
    unsafe { game_server::delete(e) };
}
/// # Safety
/// As above
pub(crate) unsafe fn prefetch(name: *const c_char) {
    if is_there() {
        unsafe { xr_rs_level_prefetch(name) };
    }
}
/// The name of the level that is played
pub(crate) fn name_of_now() -> String {
    now().and_then(|level| level.name().c_str()).map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Before a game is saved: the server gets to know where everything is
pub(crate) fn tell_states() {
    if let Some(level) = now() {
        level.send_states();
    }
}
/// and what it has to save.
pub(crate) fn tell_saved_states() {
    if let Some(level) = now() {
        level.save_states(MOST_TO_SAVE);
    }
}
/// The level starts anew with these.
pub(crate) fn set_server_options(to: Vec<u8>) {
    if let Some(level) = now() {
        Level::set_options(&level.server_options, to, OPTIONS);
    }
}

/// The level that is played now
pub(crate) fn set_name(to: &CStr) {
    if let Some(level) = now() {
        // SAFETY: nobody reads it meanwhile.
        unsafe { set_text(&mut *level.name.get(), to.as_ptr()) };
    }
}
/// The loading screen goes on, with a tip for this level.
pub(crate) fn show_title() {
    if let Some(level) = now() {
        level.show_title();
    }
}

/// `Level().name()`, empty while there is none
pub(crate) fn title<'a>() -> &'a CStr {
    now().and_then(|level| level.name().c_str()).unwrap_or_default()
}

/// Its marks and tasks are read anew.
pub(crate) fn forget_lists() {
    if is_there() {
        // SAFETY: the main thread
        unsafe { xr_rs_level_forget_lists() };
    }
}

/// All its objects go.
pub(crate) fn remove_objects() {
    if let Some(level) = now() {
        level.ordered(level_order::remove_objects);
    }
}

/// If the program crashes from now on, the game is saved.
pub(crate) fn save_if_it_crashes() {
    // SAFETY: the main thread
    unsafe { crash::SAVE = Some(save_in_crash) };
}
unsafe extern "C-unwind" fn save_in_crash() {
    static HAS_SAVED: AtomicBool = AtomicBool::new(false);
    let most = crash_save_count.get();
    let (Some(level), true) = (now(), most > 0) else { return };
    if HAS_SAVED.swap(true, Relaxed) {
        return;
    }
    level.save_after_crash(&crash_saves(), most);
}
#[cfg(windows)]
fn crash_saves() -> Vec<CrashSave> {
    use crate::file_system::index::{LIST_FILES, ROOT_ONLY};
    let mut saves = vec![];
    if let Some(files) = crate::file_system::system::of_the_game() {
        files.list(b"$game_saves$", LIST_FILES | ROOT_ONLY, &[b"fatal_ctd_save_*.scop"], |file| {
            saves.push(CrashSave { file: file.name.to_vec(), written: file.modif });
        });
    }
    saves
}
#[cfg(not(windows))]
fn crash_saves() -> Vec<CrashSave> {
    vec![]
}

/// `SetControlEntity` and `SetEntity`: the player is this one from now on.
unsafe fn play(who: Object) {
    if let Some(before) = things::owner().and_then(crate::player::Player::of) {
        before.is_left();
    }
    things::xr_rs_level_belongs_to(Some(who)); // do not switch !!!
}
/// The record of a thing that an object is to get, where it is
pub(crate) unsafe fn a_thing_for(whom: Object, section: &CStr) -> *mut AbstractFields {
    let at = whom.position();
    it().ask_for(section, &[at.x, at.y, at.z], (*whom.stands_on()).cell, whom.id(), true)
}

// ---- for C++: src/xrEngine/IGame_Level.h and src/xrGame/Level.h ----

exports! {
    fn xr_rs_level_set_name(to: *const c_char) { set_text(&mut *it().name.get(), to) }
    fn xr_rs_level_prefetch(sound: *const c_char) {
        if let Some(things) = it().things.borrow_mut().as_mut() {
            things.prefetch(CStr::from_ptr(sound).to_bytes());
        }
    }

    /// The player does not feel this for so many milliseconds, so that nobody takes it twice.
    fn xr_rs_level_deny(object: *mut c_void, for_ms: u32) { it().denied.deny(object, (*data()).time.global_ms.wrapping_add(for_ms)) }
    fn xr_rs_level_is_denied(object: *mut c_void) -> bool { it().denied.is_denied(object) }

    /// Another game begins, with other tasks and marks.
    fn xr_rs_level_forget_lists() {
        xr_rs_map_marks_forget_list();
        quests::forget_list();
        xr_rs_script_markers_forget();
    }
    /// What stands still in it. A-Life does this on another thread while it is loaded itself, and waits for it.
    fn xr_rs_level_load(number: u32) { it().load(number) }
    /// A new object. What comes back belongs to the caller. Null unless `give`
    fn xr_rs_level_spawn_item(section: *const c_char, at: &[f32; 3], vertex: u32, parent: u16, give: bool) -> *mut AbstractFields {
        it().ask_for(CStr::from_ptr(section), at, vertex, parent, give)
    }
}
