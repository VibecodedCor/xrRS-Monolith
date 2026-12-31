//! A game begins on the server, begins anew with a saved one, and ends: `Connect`, `SLS_Default` and `Disconnect` of `xrServer`, and
//! `Create` and `restart_simulator` of `game_sv_Single`.

use super::*;
use crate::alife::game::ScriptsOf;
use crate::alife::simulator;
use crate::core_code::stream::Reader;
use crate::core_math::start::is_given;
use crate::engine_cpp::the;
use crate::text_and_console::console_ffi::execute;
use crate::engine_device;
use crate::entities::fields::{set_own_text, set_text};
use crate::entities::kinds::Kind;
use crate::file_system::game::files;
use crate::loading_screen;
use crate::math::Vec3;
use crate::navigation::here as map;
use crate::server_entity::M_SPAWN_OBJECT_ASPLAYER as AS_PLAYER;
use crate::the_game;
use crate::the_level;
use core::ffi::c_char;

const SPAWN: u16 = 1;

/// Before the level makes its first object
pub(crate) fn begin() {
    NOW.store(Box::into_raw(Box::new(Server::new())), Relaxed);
}

/// The level that is played then, or nothing if these are no options for a game of one player
///
/// # Safety
/// The main thread. That goes for all here.
pub(crate) unsafe fn start(options: &CStr) -> Option<CString> {
    let server = here();
    server.start_game(options).then(|| {
        server.bring_all();
        CString::new(server.level_name()).unwrap_or_default()
    })
}

/// With all its objects, A-Life and the scripts of the game
pub(crate) unsafe fn end() {
    let Some(server) = now() else { return };
    server.clear();
    if server.life().is_some() {
        simulator::end();
    }
    world::scripts(ScriptsOf::End);
    the_game::end_on_server();
    server.set_options(b"");
    NOW.store(null_mut(), Relaxed);
    drop(Box::from_raw(ptr::from_ref(server).cast_mut()));
}

/// The level begins to listen.
pub(crate) fn join() {
    here().client.is_here.store(true, Relaxed);
    configs::log(b"* client : connection accepted - <All Ok>");
}

/// `-svcfg name`: these commands are played when a game begins.
fn commands(given: &[u8]) -> Option<&[u8]> {
    const OPTION: &[u8] = b"-svcfg ";
    let at = given.windows(OPTION.len()).position(|part| part == OPTION)? + OPTION.len();
    given[at..].split(|&c| c == b' ').next().filter(|name| !name.is_empty())
}

impl Server {
    pub(crate) unsafe fn set_options(&self, to: &[u8]) {
        let to = CString::new(to).unwrap_or_default();
        set_text(&mut *self.options.get(), if to.is_empty() { ptr::null() } else { to.as_ptr() });
    }

    /// Another saved game is played: the first option. The others stay.
    pub(crate) unsafe fn name_game(&self, name: &[u8]) -> Vec<u8> {
        let options = (*self.options.get()).text();
        let Some(at) = options.iter().position(|&c| c == b'/') else { self.stop("Invalid server options!".into()) };
        let line = [name, &options[at..]].concat();
        self.set_options(&line);
        line
    }

    unsafe fn start_game(&self, options: &CStr) -> bool {
        self.set_options(options.to_bytes());
        let given = options.to_bytes();
        if given.split(|&c| c == b'/').nth(1) != Some(b"single") {
            return false;
        }
        the_game::begin_on_server();
        world::scripts(ScriptsOf::Begin);
        if let Some(name) = commands(the().params().to_bytes()) {
            execute([b"cfg_load ", name].concat());
        }
        if given.windows(6).any(|part| part == b"/alife") {
            simulator::begin();
        }
        self.must_export.store(true, Relaxed);
        true
    }

    /// All that is on the level when it begins
    unsafe fn bring_all(&self) {
        if self.life().is_some() {
            return world::xr_rs_world_update_level((*data()).hidden_left > 0);
        }
        // Is it the player?
        let take = |packet: &[u8]| {
            let mut p = NetPacket::new();
            self.ok(p.construct(packet));
            self.must(p.r_begin().0 == SPAWN, "level.spawn has something else than objects");
            self.spawn(&mut p, None).is_some_and(|e| Entity::new(e).is(Kind::ALifeCreatureActor))
        };
        let mut has_player = false;
        let files = files();
        let path = files.path_in(c"$level$", b"level.spawn");
        if let Some(file) = files.exists(None, &path).then(|| files.open(&path)).flatten() {
            let mut last = None;
            while let Some((_, chunk)) = Reader::new(&file).and_then(|mut file| file.open_chunk_iterator(last)).unwrap_or(None) {
                last = Some(chunk.end);
                has_player |= take(chunk.data());
            }
        }
        if is_given("designer") && !has_player {
            let e = self.make(c"actor");
            let all = e.of::<AbstractFields>();
            all.position = Vec3::new(0.0, 0.0, 0.0);
            set_own_text(&mut all.name_replace, c"designer".as_ptr());
            all.flags |= AS_PLAYER;
            let mut p = NetPacket::new();
            self.write(e, &mut p, true);
            delete(e);
            take(p.bytes());
        }
    }

    /// A-Life's level, or that of the options
    unsafe fn level_name(&self) -> Vec<u8> {
        if self.life().is_none() {
            return the_level::level_name((*self.options.get()).text()).to_vec();
        }
        let level = map::level(|_, id| id).and_then(|id| map::map()?.level_of_id(id));
        level.map_or(vec![], |level| level.name.to_bytes().to_vec())
    }

    /// `restart_simulator`: a game that was saved on this level goes on. The level stays.
    unsafe fn start_anew(&self, saved: &CStr) {
        simulator::end();
        self.all_numbers_free();
        simulator::choose_saved(saved.to_bytes());
        loading_screen::show_texts([b"", b"", b""]);
        loading_screen::begin();
        simulator::begin();
        crate::persistent::xr_rs_loading_shows(core::ptr::null());
        engine_device::hide(60, true, true);
        // Who is near comes to the level now, as when a level loads: the scheduler never runs while the clock of the game stands still.
        world::xr_rs_world_update_level((*data()).hidden_left > 0);
        loading_screen::end();
    }
}

// ---- for C++ ----

/// # Safety
/// `saved` is a C string. There is A-Life.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_server_restart(saved: *const c_char) {
    here().start_anew(CStr::from_ptr(saved))
}
