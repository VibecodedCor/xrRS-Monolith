//! A whole game of the offline world: how it begins, is saved and loaded, and goes to another level. From `alife_simulator_base`,
//! `alife_storage_manager` and `alife_update_manager`. What the game itself has to do for that is asked for in the order of the C++.

use super::host::{Host, Need, Result};
use super::life::{Face, Life};
use super::orders;
use super::save_file::{self, Problem, Written};
use super::saving::{self, Clock, Failed};
use super::spawns;
use crate::configs::Config;
use crate::core_code::stream::Reader;
use crate::entities::calls::tell;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeCreatureActorFields, ALifeObjectFields, AbstractFields, Entity};
use crate::file_system::game::files;
use crate::game_commands::xr_rs_last_save_set;
use crate::game_logic::date_time::{generate_time, DateTime};
use crate::lzo1x_pack::pack;
use crate::math::Vec3;
use crate::navigation::here;
use crate::net_packet::{self, NetPacket};
use crate::save_game::{self as sg, Guid, ALIFE_VERSION};
use crate::scripts::bind::offer::Pointer;
use crate::{crash, game_server, loading_screen, lzo1x, num, the_level};
use core::ffi::{c_char, CStr};
#[cfg(windows)]
use std::ffi::CString;
use core::ptr;

/// `SAVE_EXTENSION`
const EXTENSION: &[u8] = b".scop";
const SAVES: &CStr = c"$game_saves$";
/// What the scripts keep of a save
const SCRIPTS_EXTENSION: &[u8] = b".scoc";
/// `string_path`
const PATH: usize = 520;
/// The section of the settings
const SECTION: &[u8] = b"alife";
const NOBODY: u16 = u16::MAX;
/// `M_CHANGE_LEVEL`
const CHANGE_LEVEL: u16 = 13;

/// What a game begins with, from the settings
#[derive(Default)]
struct Start {
    time: u64,
    factor: f32,
    normal_factor: f32,
    /// Microseconds for a round of the level
    process_time: i32,
    objects_per_update: u32,
}

/// The part of [`Life`] that is about the game as a whole
#[derive(Default)]
pub struct World {
    pub clock: Clock,
    /// Of the save that it comes from
    pub version: u32,
    /// Objects do not get to know that they are registered before everybody is there.
    pub is_loading: bool,
    start: Start,
    changes_level: bool,
    /// `m_last_save_ok`: the last save is on the disk.
    pub(crate) is_saved: bool,
    spawn_name: Vec<u8>,
    guid: Guid,
}

// ---- what goes to C++, all of it declared in xr_rs_life.h ----

/// `XrRsLifeCall`: a function of a script, and the text for it
#[repr(C)]
pub(super) struct Call {
    pub function: *const c_char,
    pub text: *const c_char,
}

/// `XrRsLifeSpawnFile`
#[repr(C)]
pub(super) struct SpawnFile {
    pub name: *const c_char,
    /// The number of the one that the save was made with, null for a new game
    pub saved: *const Guid,
    /// The number of this one, from who loads it
    pub guid: Guid,
}

/// `XrRsLifeLoaded`: an object of a save
#[repr(C)]
pub(super) struct Loaded {
    pub spawn: *const u8,
    /// Null if the save ends in the middle of it
    pub update: *const u8,
    pub spawn_size: u32,
    pub update_size: u32,
    /// From C++, null if there is no such thing any more
    pub made: Face,
}

/// `XrRsLifeBytes`
#[repr(C)]
pub(super) struct Bytes {
    pub data: *const u8,
    pub size: usize,
    pub to: *mut Vec<u8>,
    pub add: unsafe extern "C" fn(to: *mut Vec<u8>, data: *const u8, size: usize),
}

/// Where the player goes
struct Goal {
    position: Vec3,
    angle: Vec3,
    vertex: u32,
    place: u16,
}

impl Goal {
    fn read(p: &mut NetPacket) -> net_packet::Result<Self> {
        let (place, vertex) = (p.r_u16()?, p.r_u32()?);
        let [position, angle] = [p.r_vec3()?, p.r_vec3()?].map(|[x, y, z]| Vec3::new(x, y, z));
        Ok(Self { position, angle, vertex, place })
    }

    fn write(&self, p: &mut NetPacket) -> net_packet::Result<()> {
        p.w_begin(CHANGE_LEVEL)?;
        p.w_u16(self.place)?;
        p.w_u32(self.vertex)?;
        [self.position, self.angle].iter().try_for_each(|v| p.w_vec3([v.x, v.y, v.z]))
    }
}

/// `Core.UserName`
pub(crate) fn user() -> &'static [u8] {
    #[cfg(windows)]
    return crate::engine_core::program::user();
    #[cfg(not(windows))]
    b""
}

unsafe extern "C" fn add_bytes(to: *mut Vec<u8>, data: *const u8, size: usize) {
    if size != 0 {
        (*to).extend_from_slice(core::slice::from_raw_parts(data, size));
    }
}

fn c_text(parts: &[&[u8]]) -> Vec<u8> {
    let mut all = parts.concat();
    all.push(0);
    all
}

impl Host<'_> {
    /// With something that both know by its address
    fn with<T>(self, what: Need, it: &mut T) -> Result<()> {
        self.act(what, ptr::from_mut(it).cast())
    }

    fn with_text(self, what: Need, parts: &[&[u8]]) -> Result<()> {
        self.act(what, c_text(parts).as_mut_ptr().cast())
    }

    fn say(self, parts: &[&[u8]]) -> Result<()> {
        self.with_text(Need::Say, parts)
    }

    fn tell_scripts(self, function: &CStr, text: &[u8]) -> Result<()> {
        let text = c_text(&[text]);
        self.with(Need::CallScript, &mut Call { function: function.as_ptr(), text: text.as_ptr().cast() })
    }

    fn step(self, what: Need) -> Result<()> {
        self.act(what, ptr::null_mut())
    }

    fn now(self) -> Result<u32> {
        self.number(Need::Now, ptr::null_mut(), 0)
    }
}

/// When a new game begins
pub fn first_time(config: &Config) -> u64 {
    let three = |key: &[u8]| {
        let mut all = [0; 3];
        let text = config.section(SECTION).and_then(|s| s.line(key)).map(|line| line.second.text());
        for (to, part) in all.iter_mut().zip(text.unwrap_or_default().split(|&c| c == b':' || c == b'.')) {
            *to = num::atoi(part) as u32;
        }
        all
    };
    let ([hours, minutes, seconds], [days, months, years]) = (three(b"start_time"), three(b"start_date"));
    generate_time(&DateTime { years, months, days, hours, minutes, seconds, milliseconds: 0 })
}

impl World {
    /// Reads the settings. The others go to the lists.
    ///
    /// # Safety
    /// `life` is valid.
    pub unsafe fn configure(life: *mut Life, config: &Config) {
        let text = |key: &str| config.section(SECTION).and_then(|s| s.line(key.as_bytes())).map(|line| line.second.text());
        let float = |key: &str| text(key).map_or(0.0, |v| num::atof(v) as f32);
        let int = |key: &str| text(key).map_or(0, num::atoi);
        let life = &mut *life;
        life.world = World {
            start: Start {
                time: first_time(config),
                factor: float("time_factor"),
                normal_factor: float("normal_time_factor"),
                process_time: int("process_time"),
                objects_per_update: int("objects_per_update") as u32,
            },
            ..World::default()
        };
        life.settings.monster_factor = float("update_monster_factor");
        life.settings.scheduled_microseconds = int("scheduled_time_limit") as u32;
        life.settings.switch_factor = float("switch_factor");
        life.set_switch_distance(float("switch_distance"));
    }

    fn start_clock(&mut self, now: u32) {
        self.clock = Clock::new(self.start.time, self.start.factor, self.start.normal_factor, now);
    }
}

/// `CALifeSimulatorBase::unload`: everybody goes.
///
/// # Safety
/// `life` and the objects in it are valid. That goes for all functions here.
pub unsafe fn unload(life: *mut Life, host: Host) -> Result<()> {
    each(life, |_, face| host.act(Need::TellUnregistered, face))?;
    each(life, |id, face| {
        host.act(Need::Delete, face)?;
        (*life).objects.deleted(id); // still there for the others, but as a null
        Ok(())
    })?;
    host.step(Need::Drop)?;
    (*life).clear();
    host.step(Need::Dropped)
}

unsafe fn each(life: *mut Life, mut f: impl FnMut(u16, Face) -> Result<()>) -> Result<()> {
    let mut next = 0;
    while let Some((id, face)) = (*life).objects.from(next) {
        f(id, face)?;
        next = id as u32 + 1;
    }
    Ok(())
}

/// `CALifeSimulatorBase::reload`: an empty world.
unsafe fn begin(life: *mut Life, host: Host) -> Result<()> {
    let now = host.now()?;
    let life = &mut *life;
    life.world.version = ALIFE_VERSION;
    life.world.start_clock(now);
    life.set_process_time(life.world.start.process_time, life.settings.monster_factor);
    life.settings.objects_per_update = life.world.start.objects_per_update;
    host.step(Need::Begin)
}

/// The templates and the map of all levels
unsafe fn load_spawns(life: *mut Life, name: &[u8], saved: Option<&Guid>, host: Host) -> Result<()> {
    host.say(&[b"* Loading spawn registry..."])?;
    let text = c_text(&[name]);
    let mut file = SpawnFile { name: text.as_ptr().cast(), saved: saved.map_or(ptr::null(), ptr::from_ref), guid: [0; 16] };
    host.with(Need::LoadSpawns, &mut file)?;
    let world = &mut (*life).world;
    world.guid = file.guid;
    world.spawn_name = name.to_vec();
    Ok(())
}

/// The name of a save as far as there is room for it in a path
fn cut_name(name: &[u8]) -> &[u8] {
    let room = (PATH - 5 - EXTENSION.len()).saturating_sub(files().path_in(SAVES, b"").len());
    &name[..name.len().min(room)]
}

/// `load_last_save` is about this one from now on.
unsafe fn remember(name: &[u8]) {
    xr_rs_last_save_set(c_text(&[name]).as_ptr().cast());
}

/// A path as the disk knows it
#[cfg(windows)]
use crate::engine_core::files::disk_path;
#[cfg(not(windows))]
fn disk_path(path: &[u8]) -> std::path::PathBuf {
    String::from_utf8_lossy(path).into_owned().into()
}

#[cfg(windows)]
use crate::engine_core::files::free_space;
#[cfg(not(windows))]
fn free_space(_: &[u8]) -> Option<u64> {
    None
}

/// `can_save`: whether the files of this save can be written. Tells the log why not.
fn can_save(name: &[u8], host: Host) -> Result<bool> {
    let folder = files().path_in(SAVES, b"");
    let paths = [EXTENSION, SCRIPTS_EXTENSION].map(|extension| files().path_in(SAVES, &[name, extension].concat()));
    let on_disk = [0, 1].map(|i| disk_path(&paths[i]));
    match save_file::check(&[&on_disk[0], &on_disk[1]], free_space(&folder)) {
        Ok(()) => return Ok(true),
        Err(Problem::CannotWrite(i)) => host.say(&[b"! Save failed: cannot write file '", &paths[i], b"'"])?,
        Err(Problem::NoRoom) => host.say(&[b"! Save failed: not enough disk space in '", &folder, b"'"])?,
    }
    Ok(false)
}

/// `CALifeStorageManager::save`. `packet` is where C++ puts the packet of an object.
pub unsafe fn save(life: *mut Life, packet: *const u8, name: &[u8], host: Host) -> Result<()> {
    let name = cut_name(name);
    (*life).world.is_saved = false;
    // The scripts write their part of the save when they are told.
    if !can_save(name, host)? {
        return Ok(());
    }
    let file = [name, EXTENSION].concat();
    host.tell_scripts(c"alife_storage_manager.CALifeStorageManager_before_save", &file)?;

    host.say(&[b"* Saving objects..."])?;
    let now = host.now()?;
    let world = &raw mut (*life).world;
    (*world).clock.stop_by(now);
    // Where the player is, or goes: the level that is played now is the old one while he changes it.
    let place = (*life).actor.map(|actor| (*life).object(actor).place());
    let level = place.and_then(|place| host.graph().vertices().get(usize::from(place)).map(|place| place.level_id()));
    let level = level.and_then(|id| here::map()?.level_of_id(id.into())).map(|level| (level.id, level.name.to_bytes().to_vec()));
    let info = sg::SpawnInfo { spawn_name: (*world).spawn_name.clone(), guid: (*world).guid, level };
    let (mut data, count) = match saving::write((*world).clock, &info, life, packet, host) {
        Ok((w, count)) => (w.data().to_vec(), count),
        Err(Failed(Some(thrown))) => return Err(thrown),
        Err(Failed(None)) => return host.with_text(Need::Broken, &[b"The objects cannot be saved"]),
    };
    host.say(&[b"* ", count.to_string().as_bytes(), b" objects are successfully saved"])?;
    host.with(Need::SaveRegistries, &mut Bytes { data: ptr::null(), size: 0, to: &mut data, add: add_bytes })?;

    let path = files().path_in(SAVES, &file).to_ascii_lowercase();
    let written = save_file::replace(&disk_path(&path), &[&sg::write_container(data.len() as u32)[..], &pack(&data)].concat());
    drop(data);
    // A save that a script made meanwhile does not count here.
    let is_saved = written == Written::Yes;
    (*life).world.is_saved = is_saved;
    if !is_saved {
        host.say(&[b"! Save failed: cannot write file '", &path, b"'"])?;
        if let Written::Beside(new) = written {
            host.say(&[b"! The new save is in '", new.to_string_lossy().as_bytes(), b"'"])?;
        }
        return Ok(());
    }
    #[cfg(windows)]
    crate::engine_core::files::list(CString::new(&path[..]).unwrap_or_default());
    remember(name);
    host.say(&[b"* Game ", &file, b" is successfully saved to file '", &path, b"'"])?;
    host.tell_scripts(c"alife_storage_manager.CALifeStorageManager_save", &file)?;
    (*life).world.is_saved = is_saved;
    Ok(())
}

/// `CALifeUpdateManager::load`: a save, or a new game. `may_be_missing`: then it is a new game too.
pub unsafe fn load(life: *mut Life, name: &[u8], may_be_missing: bool, is_new: bool, host: Host) -> Result<()> {
    host.step(Need::Title)?;
    remember(name);
    if is_new || !load_saved(life, name, host)? {
        if !is_new && (!may_be_missing || name.is_empty()) {
            host.with_text(Need::Broken, &[b"Cannot find the specified saved game ", name])?;
        }
        new_game(life, name, host)?;
    }
    Ok(())
}

/// `CALifeUpdateManager::new_game`
unsafe fn new_game(life: *mut Life, name: &[u8], host: Host) -> Result<()> {
    host.step(Need::Title)?;
    host.say(&[b"* Creating new game..."])?;
    unload(life, host)?;
    begin(life, host)?;
    load_spawns(life, name, None, host)?;
    host.step(Need::FreeNumbers)?;
    let now = host.now()?;
    (*life).world.start_clock(now);
    (*life).world.is_loading = true;
    spawns::spawn_new(life, host)?;
    (*life).world.is_loading = false;
    saving::tell_registered(life, host)?;
    host.say(&[b"* New game is successfully created!"])
}

/// `CALifeStorageManager::load`. No if there is no such file.
unsafe fn load_saved(life: *mut Life, name: &[u8], host: Host) -> Result<bool> {
    let name = cut_name(name);
    let timer = host.start_timer();
    let file_name = [name, EXTENSION].concat();
    let path = files().path_in(SAVES, &file_name);
    let Some(file) = files().open(&path) else {
        host.say(&[b"* Cannot find saved game ", &path])?;
        return Ok(false);
    };
    let Ok((size, packed)) = sg::read_container(&file) else {
        crash::leave(&[&path[..], b"\nSaved game version mismatch or saved game is corrupted"].concat());
    };
    host.step(Need::Title)?;
    unload(life, host)?;
    begin(life, host)?;
    let mut data = vec![0; size as usize];
    // Whatever is wrong with it is found below.
    let _ = lzo1x::decompress_some(packed, &mut data);
    drop(file);
    read(life, &data, &path, host)?;
    drop(data);

    let mut squads = Vec::new();
    let mut next = 0;
    while let Some((id, _)) = (*life).from(super::life::List::Squads, 0, next) {
        squads.push(id);
        next = id as u32 + 1;
    }
    for id in squads {
        host.act(Need::SquadLoaded, (*life).objects.face(id))?;
    }
    let seconds = format!("' ({:.3}s)", timer.seconds());
    host.say(&[b"* Game ", name, b" is successfully loaded from file '", &path, seconds.as_bytes()])?;
    Ok(true)
}

/// The unpacked data of a save
unsafe fn read(life: *mut Life, data: &[u8], path: &[u8], host: Host) -> Result<()> {
    let damaged = |part: &str| host.with_text(Need::Broken, &[b"This saved game is damaged: ", part.as_bytes()]);
    host.tell_scripts(c"alife_storage_manager.CALifeStorageManager_load", path)?;
    let Ok(mut from) = Reader::new(data) else { return damaged("its start") };
    let Ok((version, time, spawn, count)) = sg::read_start(&mut from) else { return damaged("its start") };
    let now = host.now()?;
    let world = &mut (*life).world;
    world.version = version;
    world.clock =
        Clock { start: world.clock.start, time: time.game_time, since: now, factor: time.time_factor, normal_factor: time.normal_time_factor };
    load_spawns(life, &spawn.spawn_name, Some(&spawn.guid), host)?;

    host.say(&[b"* Loading objects..."])?;
    for _ in 0..count {
        let Ok((spawn, update)) = sg::next_packets(&mut from) else { return damaged("an object") };
        let mut object = Loaded {
            spawn: spawn.as_ptr(),
            update: update.map_or(ptr::null(), |update| update.as_ptr()),
            spawn_size: spawn.len() as u32,
            update_size: update.map_or(0, |update| update.len() as u32),
            made: ptr::null_mut(),
        };
        host.with(Need::MakeLoaded, &mut object)?;
        if !object.made.is_null() {
            let id = (*life).object(object.made).id();
            if !(*life).objects.add(id, object.made) {
                host.act(Need::NumberTaken, object.made)?;
            }
        }
    }
    let count = (*life).size(super::life::List::Objects, 0);
    host.say(&[b"* ", count.to_string().as_bytes(), b" objects are successfully loaded"])?;
    host.step(Need::TranslateOld)?;

    (*life).world.is_loading = true;
    saving::register_loaded(life, host)?;
    host.with(Need::LoadRegistries, &mut Bytes { data: data.as_ptr(), size: data.len(), to: ptr::null_mut(), add: add_bytes })?;
    (*life).world.is_loading = false;
    saving::tell_registered(life, host)
}

/// Where somebody is and how he stands
struct Standing {
    place: u16,
    vertex: u32,
    position: Vec3,
    angle: Vec3,
}

impl Standing {
    fn of(e: Entity) -> Standing {
        let (all, object) = (e.of::<AbstractFields>(), e.of::<ALifeObjectFields>());
        Standing { place: object.graph_id, vertex: object.node_id, position: all.position, angle: all.angle }
    }

    fn give(&self, e: Entity) {
        let (all, object) = (e.of::<AbstractFields>(), e.of::<ALifeObjectFields>());
        (object.graph_id, object.node_id, all.position, all.angle) = (self.place, self.vertex, self.position, self.angle);
    }
}

/// `CALifeUpdateManager::change_level`: saves the game as if the player was there already, and he is back here until that is
/// loaded. No if he is on his way already.
pub unsafe fn change_level(life: *mut Life, data: *const u8, packet: *mut NetPacket, host: Host) -> Result<bool> {
    if (*life).world.changes_level {
        return Ok(false);
    }
    let name = [user(), b" - autosave"].concat();
    (*life).world.is_saved = false;
    // The scripts prepare the world for the next level when they are told.
    if !can_save(cut_name(&name), host)? {
        tell_save_failed();
        return Ok(false);
    }
    tell(b"_G.CALifeUpdateManager__on_before_change_level", Pointer(packet));
    // The server gets to know how things are here, then the player's object is changed for the save, which the client writes once more
    the_level::tell_states();
    let Ok(goal) = Goal::read(&mut *packet) else {
        host.with_text(Need::Broken, &[b"The packet does not say to which level the player goes"])?;
        return Ok(false);
    };
    (*life).world.changes_level = true;
    let Some(face) = (*life).actor else { return Ok(true) };
    let Some(actor) = (*life).entity((*life).object(face).id()) else { return Ok(true) };
    let creature = || actor.of::<ALifeCreatureAbstractFields>();
    let (before, torso) = (Standing::of(actor), creature().torso);
    Standing { place: goal.place, vertex: goal.vertex, position: goal.position, angle: goal.angle }.give(actor);
    if let Some(place) = host.graph().vertices().get(goal.place as usize) {
        if let Some(level) = here::map().and_then(|map| map.level_of_id(place.level_id().into())) {
            loading_screen::choose(level.name.to_bytes());
        }
    }
    host.step(Need::SaveClient)?;
    let there = Standing::of(actor);
    creature().torso = [there.angle.y, there.angle.x, 0.0];

    // What he sits in comes with him.
    let holder = actor.of::<ALifeCreatureActorFields>().holder_id;
    let holder = if holder == NOBODY { None } else { (*life).entity(holder) };
    let holder = holder.map(|holder| (holder, Standing::of(holder)));
    if let Some((holder, _)) = &holder {
        there.give(*holder);
    }
    save(life, data, &name, host)?;

    before.give(actor);
    creature().torso = torso;
    if let Some((holder, before)) = holder {
        before.give(holder);
    }
    // The next level loads this save, so without it the player stays here.
    if !(*life).world.is_saved {
        (*life).world.changes_level = false;
        tell_save_failed();
        return Ok(false);
    }
    host.with_text(Need::NameGame, &[&name])?;
    Ok(true)
}

fn tell_save_failed() {
    #[cfg(windows)]
    crate::game_commands::show_saved(crate::text_and_console::string_table::translated(c"st_save_failed").to_bytes());
}

/// `CALifeUpdateManager::load_game`: the game that starts next is this save. No if there is none.
pub unsafe fn choose_saved(name: &[u8], may_be_missing: bool, host: Host) -> Result<bool> {
    let file = [name, EXTENSION].concat();
    if !files().exists(Some(SAVES), &file) {
        if !may_be_missing {
            host.with_text(Need::Broken, &[b"There is no saved game ", &files().path_in(SAVES, &file)])?;
        }
        return Ok(false);
    }
    host.with_text(Need::NameGame, &[name])?;
    Ok(true)
}

/// `CALifeUpdateManager::jump_to_level`
pub unsafe fn jump(life: *const Life, level: u8, name: &[u8], host: Host) -> Result<()> {
    let Some(actor) = (*life).actor else { return Ok(()) };
    let graph = host.graph();
    let Some(id) = orders::place_on_level(&graph, (*life).object(actor).place().into(), level).0 else {
        return host.say(&[b"! There is no game vertices on the level ", name, b", cannot jump to the specified level"]);
    };
    let place = graph.vertex(id);
    let goal = Goal { position: place.level_point, angle: Vec3::new(0.0, 0.0, 0.0), vertex: place.level_vertex_id(), place: id as u16 };
    let mut packet = NetPacket::new();
    if goal.write(&mut packet).is_ok() {
        game_server::here().message(&mut packet);
    }
    Ok(())
}
