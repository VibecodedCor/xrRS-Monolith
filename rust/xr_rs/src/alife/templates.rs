//! The spawn file of the game that runs (`all.spawn`): the objects that a new game begins with, the map of all levels and the patrol
//! paths, with all that mods add to them ([`crate::spawned`]). Which of the objects a game gets is in [`super::spawns`].
//! Was in `src/xrGame/alife_spawn_registry.cpp` and `server_entity_wrapper.cpp`.
//!
//! Original code by Dmitriy Iassenev (GSC Game World), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::game::{life};
use super::life::List;
use super::spawns::{Edge, Spawns as Choice, Template};
use crate::configs::{log, stop};
use crate::core_code::stream::{Reader, Writer};
use crate::core_math::start::is_given;
use crate::entities::deeds::translate;
use crate::entities::fields::*;
use crate::entities::kinds::Kind;
use crate::entities::object::{fields_of, line};
use crate::file_system::game::{files, GameFile};
use crate::navigation::here::xr_rs_here_map;
use crate::navigation::paths::Paths;
use crate::navigation::paths_ffi::paths;
use crate::navigation::whole_map::{Flaw, Map};
use crate::net_packet::NetPacket;
use crate::save_game::{self, SaveError, SavedObject, SpawnFile, SpawnVertex};
use crate::server_entity as se;
use crate::spawned::course::Overlays;
use crate::spawned::host::{delete, make, Game, Guid, Spawns};
use core::ptr::{null_mut, NonNull};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::borrow::Cow;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock, PoisonError};

type E = *mut AbstractFields;

/// An object of the list. Its packets are written and read as those of any other, and scripts may run then.
struct Made(E);

impl Made {
    fn entity(&self) -> Entity<'_> {
        // SAFETY: the objects are here until they are deleted, and nobody else works on them.
        unsafe { Entity::new(self.0) }
    }
}

impl SavedObject for Made {
    fn spawn_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
        unsafe { self.entity().spawn_write(p, true) };
        Ok(())
    }
    fn update_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
        unsafe { self.entity().update_write(p) };
        Ok(())
    }
    fn spawn_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        unsafe { self.entity().spawn_read(p) };
        Ok(())
    }
    fn update_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
        unsafe { self.entity().update_read(p) };
        Ok(())
    }
}

/// `CALifeSpawnRegistry`
pub(crate) struct Registry {
    name: Vec<u8>,
    /// The number in it is that of the game with all that mods add.
    content: SpawnFile<Made>,
    /// Those that mods add have this number and all behind it.
    first_added: u16,
    /// Its tables may lie in `_map_data`, so it goes first.
    map: Box<Map>,
    /// May lie in `file`
    _map_data: Cow<'static, [u8]>,
    file: GameFile,
}

static REGISTRY: AtomicPtr<Registry> = AtomicPtr::new(null_mut());

/// None before a game is loaded. Not to be kept: it goes with the game.
fn registry<'a>() -> Option<&'a Registry> {
    // SAFETY: the server loads and leaves games while nobody asks.
    unsafe { REGISTRY.load(Ordering::Acquire).as_ref() }
}

// For the changes of mods
impl Registry {
    pub(crate) fn objects(&self) -> impl Iterator<Item = (u16, E)> + '_ {
        self.content.spawns.vertices.iter().map(|(&id, vertex)| (id, vertex.object.0))
    }
    pub(crate) fn add(&mut self, id: u16, object: E) {
        self.content.spawns.vertices.insert(id, SpawnVertex { object: Made(object), edges: Vec::new() });
    }
    /// With the ways that lead to it
    pub(crate) fn remove(&mut self, id: u16) -> Option<E> {
        let gone = self.content.spawns.vertices.remove(&id)?;
        self.content.spawns.vertices.values_mut().for_each(|vertex| vertex.edges.retain(|&(to, _)| to != id));
        Some(gone.object.0)
    }
}

fn flat(guid: Guid) -> save_game::Guid {
    let mut to = [0; 16];
    to.chunks_exact_mut(8).zip(guid).for_each(|(to, half)| to.copy_from_slice(&half.to_le_bytes()));
    to
}
fn halves(guid: save_game::Guid) -> Guid {
    let (all, _) = guid.as_chunks::<8>();
    [u64::from_le_bytes(all[0]), u64::from_le_bytes(all[1])]
}

const REBUILD: &[u8] = b"Spawn version mismatch - REBUILD SPAWN!";

fn chunk(file: &GameFile, id: u32) -> Option<Cow<'static, [u8]>> {
    // SAFETY: what lies in the file goes before it, see `Registry`.
    let data = unsafe { file.data() };
    Some(Reader::new(data).ok()?.open_chunk(id).ok()??.into_data())
}

fn read_content(file: &GameFile) -> Result<SpawnFile<Made>, SaveError> {
    let mut r = Reader::new(file)?;
    SpawnFile::load(&mut r, |section| {
        let object = make(section);
        if object.is_none() {
            stop(line!(b"Can't create entity. ", section));
        }
        object.map(Made)
    })
}

/// Loads the spawn file of a game, and gives its number. `saved`: that of the one that the save was made with, none for a new game. What
/// cannot be read ends the game.
///
/// # Safety
/// Scripts run. There is a world without objects, and nothing of it is borrowed.
pub(super) unsafe fn load(name: &[u8], saved: Option<&save_game::Guid>) -> save_game::Guid {
    close();
    let file_name = [name, b".spawn"].concat();
    let file = files().exists(Some(c"$game_spawn$"), &file_name).then(|| files().open(&files().path_in(c"$game_spawn$", &file_name))).flatten();
    let Some(file) = file else {
        stop(line!(b"Can't find spawn file: ", name));
        return [0; 16];
    };
    let content = match read_content(&file) {
        Ok(content) => content,
        Err(why) => {
            stop(line!(b"The spawn file cannot be read: ", name, b" ", format!("{why:?}")));
            return [0; 16];
        }
    };
    let Some(map_data) = chunk(&file, 4) else {
        stop(REBUILD);
        return [0; 16];
    };
    let map = match Map::read(&map_data) {
        Ok(map) => map,
        Err(why) => {
            stop(if matches!(why, Flaw::Version(_)) { b"Graph version mismatch!" } else { b"The graph of the spawn cannot be read" });
            return [0; 16];
        }
    };

    let game = Game::new(crate::engine_core::configs::of_game(), crate::engine_core::configs::settings(), true);
    let mut overlays = Overlays::new(&game, name);
    let saved = saved.map(|&guid| halves(guid));
    if let Some(saved) = saved {
        overlays.saved_with(&game, saved);
    }
    // The new one needs what the old one lies in, but not the old one.
    let map = overlays.apply_graph(&game, &map).unwrap_or(map);
    let is_any_fine = is_given("ignore_save_incompatibility");

    let r = Box::into_raw(Box::new(Registry { name: name.to_vec(), content, first_added: u16::MAX, map, _map_data: map_data, file }));
    let map: *mut Map = &raw mut *(*r).map;
    xr_rs_here_map(map);
    if flat((*map).header.guid) != (*r).content.header.graph_guid && !is_any_fine {
        stop(b"Spawn doesn't correspond to the graph : REBUILD SPAWN!");
    }

    (*r).first_added = overlays.apply_objects(&game, &*map, Spawns(r));

    // Those of patrol_paths.ltx look for their places on the map.
    let Some(ways) = chunk(&(*r).file, 3) else {
        stop(REBUILD);
        return [0; 16];
    };
    match Paths::read(&ways) {
        Ok(mut new) => {
            new.read_config(&files().path_in(c"$game_config$", b"patrol_paths.ltx"), &*map);
            *paths() = new;
        }
        Err(_) => stop(b"The patrol paths of the spawn cannot be read"),
    }
    overlays.add_paths(&game, &*map, &mut paths());

    let mut number = halves((*r).content.header.guid);
    overlays.number(&game, &mut number);
    (*r).content.header.guid = flat(number);
    if saved.is_some_and(|saved| saved != number) {
        let legacy = overlays.saved_tables(&game);
        if legacy.is_none() && !is_any_fine {
            stop(b"Saved game doesn't correspond to the spawn : DELETE SAVED GAME!");
        }
        *LEGACY.lock().unwrap_or_else(PoisonError::into_inner) = legacy.map(|(places, spawns)| [places.to_vec(), spawns.to_vec()]);
    }

    REGISTRY.store(r, Ordering::Release);
    offer_choice(&*r);
    let levels: Vec<u8> = (*map).graph().vertices().iter().map(|vertex| vertex.level_id()).collect();
    (*life()).set_places(&levels);
    log(line!(b"* ", (*r).content.spawns.vertices.len().to_string(), b" spawn points are successfully loaded"));
    flat(number)
}

/// What the choice needs to know of the objects
unsafe fn offer_choice(r: &Registry) {
    let (mut templates, mut edges) = (Vec::new(), Vec::new());
    for (&id, vertex) in &r.content.spawns.vertices {
        let e = vertex.object.entity();
        let all = e.of::<AbstractFields>();
        templates.push(Template { flags: all.spawn_flags, story: e.of::<ALifeObjectFields>().spawn_story_id, id, spawn: all.spawn_id });
        edges.extend(vertex.edges.iter().map(|&(to, weight)| Edge { from: id, to, weight }));
    }
    (*life()).spawns = Choice::new(&templates, &edges, crate::engine_cpp::now() as i32);
}

/// What the places of the map and the objects of a pack's own `all.spawn` are now, for the save that was made with that
static LEGACY: Mutex<Option<[Vec<u16>; 2]>> = Mutex::new(None);

/// The objects of a save get the numbers of today, if it was made with the spawn file of a pack. Before they are registered.
pub(super) unsafe fn translate_saved() {
    let legacy = LEGACY.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some([places, spawns]) = legacy.filter(|[places, _]| !places.is_empty()) else { return };
    let (mut count, mut next) = (0u32, 0);
    while let Some((id, face)) = (*life()).from(List::Objects, 0, next) {
        let e = Entity::new(fields_of(face));
        if translate(e, &places, &spawns).is_none() {
            stop(line!(b"Saved object has no vertex in the assembled graph ", e.label()));
        }
        (count, next) = (count + 1, u32::from(id) + 1);
    }
    log(line!(b"* [spawn_overlays] ", count.to_string(), b" saved objects translated to the assembled spawn"));
}

/// The game ends, and nobody uses the map any more.
pub(super) unsafe fn close() {
    LEGACY.lock().unwrap_or_else(PoisonError::into_inner).take();
    let r = REGISTRY.swap(null_mut(), Ordering::AcqRel);
    if r.is_null() {
        return;
    }
    xr_rs_here_map(null_mut());
    let r = Box::from_raw(r);
    r.objects().for_each(|(_, object)| delete(object));
}

/// Did a mod add it?
pub(super) fn is_added(id: u16) -> bool {
    registry().is_some_and(|r| id >= r.first_added)
}

/// The object with this number, or null
pub(super) fn template(id: u16) -> E {
    registry().and_then(|r| r.content.spawns.vertices.get(&id)).map_or(null_mut(), |vertex| vertex.object.0)
}

/// The spawn file of the game that runs, if this is its name. It goes with the game.
pub(crate) fn file_named<'a>(name: &[u8]) -> Option<&'a [u8]> {
    registry().filter(|r| r.name == name).map(|r| &r.file[..])
}

/// All of it as a spawn file, with what mods have changed
fn save() -> Result<Vec<u8>, SaveError> {
    let Some(r) = NonNull::new(REGISTRY.load(Ordering::Acquire)) else { return Err(SaveError::BadData) };
    // SAFETY: the console asks between two frames, and nobody else has the list then.
    let r = unsafe { &mut *r.as_ptr() };
    let (mut ways, mut map, mut w) = (Writer::new(), Writer::new(), Writer::new());
    paths().save(&mut ways)?;
    r.map.save(&mut map)?;
    r.content.header.level_count = r.map.levels().len() as u32;
    r.content.save(&mut w, ways.data(), map.data())?;
    Ok(w.data().to_vec())
}

/// The spawn file of the game with what mods have changed
pub(crate) fn to_file() -> Vec<u8> {
    save().unwrap_or_else(|why| {
        stop(line!(b"The spawn file cannot be written: ", format!("{why:?}")));
        vec![]
    })
}

// ---- C interface, declared in src/xrGame/xr_rs_world.h ----

/// What an object of the world may be made from, null if there is nothing of this number
pub(crate) unsafe fn xr_rs_world_template(id: u16) -> E {
    let object = template(id);
    // SAFETY: it stays as long as the game.
    if object.is_null() || !unsafe { Entity::new(object) }.is(Kind::ALifeDynamicObject) {
        null_mut()
    } else {
        object
    }
}

/// The names of the levels in play, which are those of `game.ltx` without those that `spawn_overlays.ltx` cuts, sorted. They are read
/// once, and need no game that runs.
pub(crate) fn level_names() -> &'static [CString] {
    static NAMES: OnceLock<Vec<CString>> = OnceLock::new();
    NAMES.get_or_init(|| {
        // SAFETY: it stays.
        let game = crate::engine_core::configs::of_game();
        Game::new(game, game, false).levels_in_play().into_iter().map(|name| CString::new(name).unwrap_or_default()).collect()
    })
}
