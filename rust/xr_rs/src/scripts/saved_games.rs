//! What scripts, the load menu and the console want to know of a saved game before it is loaded: whether it is one, when and where it
//! was, and the health of the player (`CSavedGameWrapper`). Was in `src/xrGame/saved_game_wrapper*.cpp`. How a save lies in its file
//! is in `save_game.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{free, known, offer_to_all, overload, New, Text};
use super::bind::whole::Whole;
use super::lua::State;
use super::times::Time;
use crate::alife::templates::file_named;
use crate::alife::world::first_time;
use crate::core_code::stream::{self, Reader};
use crate::engine_core::configs::settings;
use crate::file_system::game::{files, GameFiles};
use crate::lzo1x::{decompress_some, Error as LzoError};
use crate::navigation::game_graph::Vertex;
use crate::net_packet::NetPacket;
use crate::save_game::{read_container, read_summary, valid_saved_game, Guid, SaveError, SavedObject, SpawnInfo, SPAWN_FILE_VERSIONS};
use crate::server_entity as se;
use core::ffi::{c_char, CStr};

const SAVES: &CStr = c"$game_saves$";
const SPAWNS: &CStr = c"$game_spawn$";
/// The chunk of a spawn file with the places of all levels
const GAME_GRAPH_CHUNK: u32 = 4;
/// No level has it.
const NO_LEVEL: u8 = 0xff;
/// LZO makes no more than about this out of one byte.
const MOST_OF_ONE: usize = 256;

pub struct SavedGame {
    time: u64,
    level: u8,
    /// Empty if nobody knows it
    level_name: Vec<u8>,
    health: f32,
}
known!(SavedGame = "CSavedGameWrapper@");

/// What a save has of the player
#[derive(Default)]
struct Player {
    health: f32,
    /// In the graph of all levels
    place: Option<u16>,
}

impl SavedObject for Player {
    fn spawn_write(&mut self, _: &mut NetPacket) -> se::Result<()> {
        Err(se::SpawnError::BadData)
    }
    fn update_write(&mut self, _: &mut NetPacket) -> se::Result<()> {
        Err(se::SpawnError::BadData)
    }

    /// Goes on behind the name of the section, as far as the place, which is first in the state. All saves of this version have
    /// the layout of 112 or a later one. The rest is in `entities/packets.rs`.
    fn spawn_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        p.skip_string_z()?; // its own name
        p.r_u16()?; // the number of the game, and how it appears
        p.r_vec3()?;
        p.r_vec3()?;
        for _ in 0..4 {
            p.r_u16()?; // when it comes back, and three numbers of objects
        }
        if p.r_u16()? & se::M_SPAWN_VERSION == 0 || p.r_u16()? < 112 {
            return Ok(());
        }
        p.r_u32()?; // the kind of game, and the version of the scripts
        let own_data = p.r_u16()?;
        p.r_advance(own_data.into());
        p.r_u32()?; // the number in the spawn file, and the size of the state
        self.place = Some(p.r_u16()?);
        Ok(())
    }

    fn update_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        self.health = p.r_float()?;
        Ok(())
    }
}

/// `spawns_now` gives the spawn file of the running game if it has that name.
struct Around<'a> {
    files: &'a dyn GameFiles,
    spawns_now: &'a dyn Fn(&[u8]) -> Option<&'a [u8]>,
}

impl Around<'_> {
    fn path(&self, name: &[u8]) -> Vec<u8> {
        self.files.path_in(SAVES, &[name, b".scop"].concat())
    }

    fn fits(&self, name: &[u8]) -> bool {
        self.files.open(&self.path(name)).is_some_and(|file| valid_saved_game(&file))
    }

    /// None if there is no such file. A new game stands for one that cannot be read, with this time.
    fn look_at(&self, name: &[u8], first_time: impl FnOnce() -> u64) -> Option<SavedGame> {
        let file = self.files.open(&self.path(name))?;
        Some(self.read(&file).unwrap_or_else(|_| SavedGame { time: first_time(), level: NO_LEVEL, level_name: Vec::new(), health: 1.0 }))
    }

    fn read(&self, file: &[u8]) -> Result<SavedGame, SaveError> {
        let (size, packed) = read_container(file)?;
        let size = size as usize;
        if size > packed.len().saturating_mul(MOST_OF_ONE) {
            return Err(SaveError::BadData);
        }
        let mut data = vec![0; size];
        // What lies behind the end never mattered.
        if !matches!(decompress_some(packed, &mut data).1, Ok(()) | Err(LzoError::InputNotConsumed)) {
            return Err(SaveError::BadData);
        }
        let save = read_summary(&data, |_| Some(Player::default()))?;
        let (level, level_name) = match save.spawn {
            Some(SpawnInfo { level: Some(level), .. }) => Some(level),
            Some(spawn) => save.actor.place.and_then(|place| self.level_of(&spawn, place)),
            None => None,
        }
        .unwrap_or((NO_LEVEL, Vec::new()));
        Ok(SavedGame { time: save.game_time, level, level_name, health: save.actor.health })
    }

    /// Saves from before level packs do not say it, but have the player's place. Its number belongs to the spawn file with the same
    /// guid, and a level pack brings its own one under another name (`spawn_overlays.h`).
    fn level_of(&self, spawn: &SpawnInfo, place: u16) -> Option<(u8, Vec<u8>)> {
        let is_it = |file: &[u8]| guid_of(file) == Some(spawn.guid);
        let name = [&spawn.spawn_name[..], b".spawn"].concat();
        if !self.files.exists(Some(SPAWNS), &name) {
            return None;
        }
        if let Some(file) = (self.spawns_now)(&spawn.spawn_name).filter(|file| is_it(file)) {
            return level_at(file, place);
        }
        let others = || self.files.list(SPAWNS.to_bytes(), b"*.spawn").into_iter().filter(|name| !name.contains(&b'\\'));
        let file = core::iter::once(name).chain(others()).filter_map(|name| self.files.open(&self.files.path_in(SPAWNS, &name))).find(|file| is_it(file))?;
        level_at(&file, place)
    }
}

fn guid_of(spawn_file: &[u8]) -> Option<Guid> {
    let chunk = Reader::new(spawn_file).ok()?.open_chunk(0).ok()??;
    let mut r = chunk.reader();
    r.r_u32().ok()?;
    r.r(16).ok()?.try_into().ok()
}

/// The level of a place in the graph of a spawn file: its number and its name
fn level_at(spawn_file: &[u8], place: u16) -> Option<(u8, Vec<u8>)> {
    let chunk = Reader::new(spawn_file).ok()?.open_chunk(GAME_GRAPH_CHUNK).ok()??;
    level_in(&mut chunk.reader(), place).ok()?
}

fn level_in(r: &mut Reader, place: u16) -> Result<Option<(u8, Vec<u8>)>, stream::Error> {
    let version = r.r_u32()?;
    let places = r.r_u32()?;
    if !SPAWN_FILE_VERSIONS.contains(&version) || u32::from(place) >= places {
        return Ok(None);
    }
    r.advance(4 + 4 + 16)?; // how many edges and death points, and the guid
    let mut levels = Vec::new();
    for _ in 0..r.r_u8()? {
        let name = r.r_string_z()?;
        r.advance(12)?; // where it lies on the map of all levels
        levels.push((r.r_u8()?, name));
        r.skip_string_z()?; // its section
        r.advance(16)?;
    }
    r.advance(i32::from(place) * size_of::<Vertex>() as i32)?;
    let vertex = r.r(size_of::<Vertex>() as i32)?;
    // SAFETY: plain numbers without alignment, and as long as one
    let level = unsafe { vertex.as_ptr().cast::<Vertex>().read_unaligned() }.level_id();
    Ok(levels.into_iter().find(|&(id, _)| id == level).map(|(id, name)| (id, name.to_vec())))
}

unsafe fn text<'a>(name: *const c_char) -> &'a [u8] {
    if name.is_null() {
        b""
    } else {
        CStr::from_ptr(name).to_bytes()
    }
}

/// The game that runs, with its files
fn with_game<T>(ask: impl FnOnce(&Around) -> T) -> T {
    ask(&Around { files: files(), spawns_now: &file_named })
}

fn look_at(name: &[u8]) -> Option<SavedGame> {
    with_game(|game| game.look_at(name, || first_time(settings())))
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_saved_games(l: *mut State) {
    type S = *const SavedGame;
    Whole::<SavedGame>::new(c"CSavedGameWrapper")
        .made_or_refused_by(|name: Text| {
            let name = text(name.0);
            look_at(name).ok_or_else(|| format!("There is no saved game {}", String::from_utf8_lossy(name)))
        })
        .functions(vec![
            (c"game_time", vec![overload(|s: S| New(Time((*s).time)))]),
            (c"level_id", vec![overload(|s: S| f64::from((*s).level))]),
            (c"level_name", vec![overload(|s: S| {
                let save = &*s;
                &save.level_name[..]
            })]),
            (c"actor_health", vec![overload(|s: S| (*s).health)]),
        ])
        .register(l, None);
    offer_to_all(l, &[(c"valid_saved_game", free(|name: Text| xr_rs_saved_game_fits(name.0)))]);
}

// ---- for C++, declared in src/xrGame/xr_rs_saved_games.h. The names are without ".scop". ----

/// # Safety
/// `name` is a text or null, here and in the next two.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_saved_game_exists(name: *const c_char) -> bool {
    with_game(|game| game.files.exists(None, &game.path(text(name))))
}

/// Whether it is a save that this version of the game can load
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_saved_game_fits(name: *const c_char) -> bool {
    with_game(|game| game.fits(text(name)))
}

/// 255 if nobody knows
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_saved_game_level(name: *const c_char) -> u8 {
    look_at(text(name)).map_or(NO_LEVEL, |save| save.level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_code::stream::Writer;
    use crate::file_system::game::GameFile;
    use crate::save_game::{write_container, write_save, GameTime, ListedObject, Registries};
    use std::collections::BTreeMap;

    const OURS: [u8; 16] = [7; 16];
    const THEIRS: [u8; 16] = [8; 16];

    /// The files by their whole paths
    #[derive(Default)]
    struct Files(BTreeMap<Vec<u8>, Vec<u8>>);

    impl GameFiles for Files {
        fn exists(&self, folder: Option<&CStr>, name: &[u8]) -> bool {
            self.0.contains_key(&folder.map_or(name.to_vec(), |folder| self.path_in(folder, name)))
        }
        fn path_in(&self, folder: &CStr, name: &[u8]) -> Vec<u8> {
            [folder.to_bytes(), b"\\", name].concat()
        }
        fn open(&self, path: &[u8]) -> Option<GameFile> {
            self.0.get(path).map(|file| file.clone().into())
        }
        fn list(&self, folder: &[u8], _: &[u8]) -> Vec<Vec<u8>> {
            let folder = [folder, b"\\"].concat();
            self.0.keys().filter_map(|path| path.strip_prefix(&folder[..])).map(<[u8]>::to_vec).collect()
        }
    }

    /// Written as `entities/packets.rs` does it
    struct Written {
        place: u16,
        health: f32,
    }
    impl SavedObject for Written {
        fn spawn_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
            p.w_begin(se::M_SPAWN)?;
            p.w_string_z(b"actor")?;
            p.w_string_z(b"single_player")?;
            p.w_u8(0)?;
            p.w_u8(0xfe)?;
            p.w_vec3([1.0; 3])?;
            p.w_vec3([2.0; 3])?;
            for number in [0, 0, 0xffff, 0xffff, se::M_SPAWN_VERSION | 1, se::SPAWN_VERSION, 0xffff, 12, 3] {
                p.w_u16(number)?;
            }
            p.w(&[1, 2, 3])?;
            p.w_u16(0xffff)?;
            p.w_u16(400)?;
            p.w_u16(self.place)?;
            Ok(p.w_float(77.0)?)
        }
        fn update_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
            p.w_float(self.health)?;
            Ok(p.w_float(55.0)?)
        }
        fn spawn_read(&mut self, _: &mut NetPacket) -> se::Result<()> {
            unreachable!()
        }
        fn update_read(&mut self, _: &mut NetPacket) -> se::Result<()> {
            unreachable!()
        }
    }

    /// Packed without making it shorter
    fn save(level: Option<(u8, &str)>, guid: [u8; 16], place: u16) -> Vec<u8> {
        let mut time = GameTime { game_time: 63_000_000_000_123, time_factor: 10.0, normal_time_factor: 10.0 };
        let spawn = SpawnInfo { spawn_name: b"all".to_vec(), guid, level: level.map(|(id, name)| (id, name.into())) };
        let object = Written { place, health: 0.25 };
        let mut objects = BTreeMap::from([(0, ListedObject { object, parent: 0xffff, children: Vec::new(), can_save: true, redundant: false })]);
        let data = write_save(&mut time, 0, &spawn, [], &mut objects, &Registries::default()).unwrap();
        let more = data.len() - 3 - 15 - 1;
        let mut file = write_container(data.len() as u32).to_vec();
        file.extend(vec![0; 1 + more / 255]);
        file.push((more % 255 + 1) as u8);
        file.extend(data);
        file.extend([0x11, 0, 0]);
        file
    }

    /// With places on the levels 3 and 9, of which the last has no name
    fn spawns(guid: [u8; 16], name: &str) -> Vec<u8> {
        let mut w = Writer::new();
        w.open_chunk(0).unwrap();
        w.w_u32(10).unwrap();
        w.w(&guid).unwrap();
        w.close_chunk().unwrap();
        w.open_chunk(4).unwrap();
        for number in [10, 3, 0, 0] {
            w.w_u32(number).unwrap();
        }
        w.w(&[0; 16]).unwrap();
        w.w_u8(2).unwrap();
        for (level, name) in [(1, "first"), (3, name)] {
            w.w_string_z(name.as_bytes()).unwrap();
            w.w(&[0; 12]).unwrap();
            w.w_u8(level).unwrap();
            w.w_string_z(b"section").unwrap();
            w.w(&[0; 16]).unwrap();
        }
        for level in [1, 3, 9] {
            let mut vertex = [0xff; size_of::<Vertex>()];
            vertex[24] = level; // behind the two points
            w.w(&vertex).unwrap();
        }
        w.close_chunk().unwrap();
        w.into_data()
    }

    fn game(all: &[(&str, Vec<u8>)]) -> Files {
        Files(all.iter().map(|(path, file)| (path.as_bytes().to_vec(), file.clone())).collect())
    }

    fn seen(files: &Files, now: Option<&[u8]>) -> Option<(u64, u8, String, f32)> {
        let spawns_now = |name: &[u8]| now.filter(|_| name == b"all");
        let save = Around { files, spawns_now: &spawns_now }.look_at(b"one", || 5)?;
        Some((save.time, save.level, String::from_utf8(save.level_name).unwrap(), save.health))
    }

    const TIME: u64 = 63_000_000_000_123;
    const SAVE: &str = r"$game_saves$\one.scop";
    const ALL: &str = r"$game_spawn$\all.spawn";

    #[test]
    fn a_save_says_its_level() {
        let files = game(&[(SAVE, save(Some((4, "marsh")), OURS, 1))]);
        assert_eq!(seen(&files, None), Some((TIME, 4, "marsh".into(), 0.25)));
        assert!(Around { files: &files, spawns_now: &|_| None }.fits(b"one"));
        assert!(!Around { files: &files, spawns_now: &|_| None }.fits(b"two"));
    }

    #[test]
    fn an_old_save_is_looked_up_in_its_spawn_file() {
        let old = |place| (SAVE, save(None, OURS, place));
        let known = |level, name: &str| Some((TIME, level, name.to_owned(), 0.25));
        let nowhere = known(NO_LEVEL, "");
        assert_eq!(seen(&game(&[old(1)]), None), nowhere);
        assert_eq!(seen(&game(&[old(1), (ALL, spawns(OURS, "swamp"))]), None), known(3, "swamp"));
        assert_eq!(seen(&game(&[old(0), (ALL, spawns(OURS, "swamp"))]), None), known(1, "first"));
        for place in [2, 3, 0xffff] {
            assert_eq!(seen(&game(&[old(place), (ALL, spawns(OURS, "swamp"))]), None), nowhere);
        }
        // the one that is played, whatever the file says now
        assert_eq!(seen(&game(&[old(1), (ALL, spawns(THEIRS, "x"))]), Some(&spawns(OURS, "played"))), known(3, "played"));
        // of a level pack, but not of a folder
        let pack = r"$game_spawn$\pack.spawn";
        let deep = r"$game_spawn$\a\pack.spawn";
        let theirs = (ALL, spawns(THEIRS, "x"));
        assert_eq!(seen(&game(&[old(1), theirs.clone(), (pack, spawns(OURS, "pack"))]), Some(&spawns(THEIRS, "y"))), known(3, "pack"));
        assert_eq!(seen(&game(&[old(1), theirs.clone(), (deep, spawns(OURS, "pack"))]), None), nowhere);
        assert_eq!(seen(&game(&[old(1), (pack, spawns(OURS, "pack"))]), None), nowhere);
    }

    #[test]
    fn what_cannot_be_read_is_like_a_new_game() {
        let whole = save(Some((4, "marsh")), OURS, 1);
        let new = Some((5, NO_LEVEL, String::new(), 1.0));
        assert_eq!(seen(&Files::default(), None), None);
        for file in [vec![], b"rubbish".to_vec(), whole[..12].to_vec(), whole[..whole.len() / 2].to_vec()] {
            assert_eq!(seen(&game(&[(SAVE, file)]), None), new);
        }
        let mut huge = whole.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(seen(&game(&[(SAVE, huge)]), None), new);
        let mut old = whole;
        old[4] = 5;
        assert!(!Around { files: &game(&[(SAVE, old.clone())]), spawns_now: &|_| None }.fits(b"one"));
        assert_eq!(seen(&game(&[(SAVE, old)]), None), new);
    }
}
