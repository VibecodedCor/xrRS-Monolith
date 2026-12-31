//! Saved games (`.scop`) and the object part of spawn files (`.spawn`), ported from
//! `src/xrGame`:
//!
//! * `CALifeStorageManager::save` and `load` (`alife_storage_manager.cpp`): the 12 bytes in
//!   front of the packed data and the order of what is inside;
//! * `CALifeSimulatorHeader` (`alife_simulator_header.cpp`), `CALifeTimeManager`
//!   (`alife_time_manager.cpp`), the saved part of `CALifeSpawnRegistry`
//!   (`alife_spawn_registry.cpp`), `CALifeObjectRegistry` (`alife_object_registry.cpp`);
//! * `CALifeRegistryContainer` (`alife_registry_container.cpp`) with everything it keeps:
//!   known information, relations (`relation_registry.cpp`), news (`game_news.cpp`), used
//!   characters, map marks (`map_manager.cpp`, `map_location.cpp`), tasks (`GameTask.cpp`)
//!   and statistics (`actor_statistic_mgr.cpp`), by the rules of `object_broker.h`;
//! * `CSavedGameWrapper` (`saved_game_wrapper.cpp`): what the load menu shows of a save;
//! * for `.spawn` files `CALifeSpawnHeader`, `CServerEntityWrapper` and
//!   `CGraphAbstractSerialize` (`graph_abstract_inline.h`).
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt`
//! (keep the notice, no commercial use).
//!
//! A save is `0xffffffff`, the version, the size of the data and the data, packed with
//! LZO. The data is a row of chunks: header, time, spawns, objects, registries. The
//! packing itself is not here: unpacking is in [`crate::lzo1x`], and the engine still packs.
//!
//! Kept exactly as in the C++:
//! * the chunks are looked up with `find_chunk`, whose answer depends on the look-ups
//!   before it, and then read without regard to where the chunk ends;
//! * one packet buffer serves an object's spawn part and then its update part, so a short
//!   update part is followed by what the spawn part left there;
//! * when a list with keys holds a key twice, the first entry stays;
//! * a map mark whose hint is `disable_hint` comes back with no hint;
//! * marks that are not for saving are left out, but their object's empty list is written.
//!
//! Different from the C++, which would read or write outside its memory, use a null pointer
//! or stop the game: these functions return a [`SaveError`].

use std::collections::{BTreeMap, BTreeSet};

use crate::core_code::stream::{self, Chunk, Reader, Writer};
use crate::net_packet::{NetPacket, PacketError, NET_PACKET_SIZE_LIMIT};
use crate::server_entity::{self as se, SpawnError, M_SPAWN};

/// `ALIFE_VERSION`: the version written, and the oldest one that can be loaded.
pub const ALIFE_VERSION: u32 = 6;
pub const ALIFE_CHUNK_DATA: u32 = 0;
pub const SPAWN_CHUNK_DATA: u32 = 1;
pub const OBJECT_CHUNK_DATA: u32 = 2;
pub const GAME_TIME_CHUNK_DATA: u32 = 5;
pub const REGISTRY_CHUNK_DATA: u32 = 9;
/// The bytes in front of the packed data.
pub const SAVE_HEADER_SIZE: usize = 12;
/// `M_UPDATE` from `xrMessages.h`
pub const M_UPDATE: u16 = 0;
/// `sizeof(string_path)`
const STRING_PATH: u32 = 520;
/// `CMapLocation::eSerailizable`
pub const MAP_MARK_IS_SAVED: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveError {
    /// The data ends too early or a chunk is damaged.
    Stream(stream::Error),
    /// Not a saved game, or one of a version that is too old.
    NotSave,
    /// A chunk that has to be there is missing or empty.
    NoChunk(u32),
    /// The packet is not of the expected kind (`M_SPAWN`, then `M_UPDATE`).
    WrongPacket,
    /// A name does not fit the engine's buffer.
    NameTooLong,
    /// The contents make no sense.
    BadData,
    /// An object could not be read or written.
    Object(SpawnError),
}

impl From<stream::Error> for SaveError {
    fn from(e: stream::Error) -> Self {
        SaveError::Stream(e)
    }
}

impl From<SpawnError> for SaveError {
    fn from(e: SpawnError) -> Self {
        SaveError::Object(e)
    }
}

impl From<PacketError> for SaveError {
    fn from(e: PacketError) -> Self {
        SaveError::Object(SpawnError::Packet(e))
    }
}

impl core::fmt::Display for SaveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SaveError::Stream(e) => write!(f, "{e:?}"),
            SaveError::NotSave => f.write_str("not a saved game of this version"),
            SaveError::NoChunk(id) => write!(f, "chunk {id} is missing"),
            SaveError::WrongPacket => f.write_str("wrong kind of object packet"),
            SaveError::NameTooLong => f.write_str("name is too long"),
            SaveError::BadData => f.write_str("saved game does not make sense"),
            SaveError::Object(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveError {}

pub type Result<T> = core::result::Result<T, SaveError>;

/// Text as the game's bytes (Windows-1251), without a zero byte.
pub type Text<'a> = &'a [u8];
/// `xrGUID`
pub type Guid = [u8; 16];

fn guid(r: &mut Reader) -> Result<Guid> {
    let mut g = [0; 16];
    g.copy_from_slice(r.r(16)?);
    Ok(g)
}

/// `R_ASSERT2(find_chunk(id), ...)`: an empty chunk counts as missing.
pub(crate) fn need_chunk(r: &mut Reader, id: u32) -> Result<()> {
    match r.find_chunk(id) {
        Some(found) if found.size != 0 => Ok(()),
        _ => Err(SaveError::NoChunk(id)),
    }
}

// ---- the file --------------------------------------------------------------------------

/// `CSavedGameWrapper::valid_saved_game`
pub fn valid_saved_game(file: &[u8]) -> bool {
    let word = |at: usize| file.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    word(0) == Some(u32::MAX) && word(4).is_some_and(|version| version >= ALIFE_VERSION)
}

/// The size of the unpacked data and the packed data of a save.
pub fn read_container(file: &[u8]) -> Result<(u32, &[u8])> {
    if !valid_saved_game(file) {
        return Err(SaveError::NotSave);
    }
    let size = file.get(8..12).ok_or(SaveError::Stream(stream::Error::OutOfBounds))?;
    Ok((u32::from_le_bytes([size[0], size[1], size[2], size[3]]), &file[SAVE_HEADER_SIZE..]))
}

/// What the engine writes in front of the packed data.
pub fn write_container(source_count: u32) -> [u8; SAVE_HEADER_SIZE] {
    let mut head = [0xff; SAVE_HEADER_SIZE];
    head[4..8].copy_from_slice(&ALIFE_VERSION.to_le_bytes());
    head[8..].copy_from_slice(&source_count.to_le_bytes());
    head
}

// ---- header, time, spawns --------------------------------------------------------------

/// `CALifeSimulatorHeader::save`
pub fn write_header(w: &mut Writer) -> Result<()> {
    w.open_chunk(ALIFE_CHUNK_DATA)?;
    w.w_u32(ALIFE_VERSION)?;
    Ok(w.close_chunk()?)
}

/// `CALifeSimulatorHeader::load`: the version.
pub fn read_header(r: &mut Reader) -> Result<u32> {
    need_chunk(r, ALIFE_CHUNK_DATA)?;
    let version = r.r_u32()?;
    if version < ALIFE_VERSION {
        return Err(SaveError::NotSave);
    }
    Ok(version)
}

/// `CALifeSimulatorHeader::valid`
pub fn valid_header(r: &mut Reader) -> Result<bool> {
    match r.find_chunk(ALIFE_CHUNK_DATA) {
        Some(found) if found.size != 0 => Ok(r.r_u32()? >= ALIFE_VERSION),
        _ => Ok(false),
    }
}

/// `CALifeTimeManager`: `game_time` is the game's clock in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GameTime {
    pub game_time: u64,
    pub time_factor: f32,
    pub normal_time_factor: f32,
}

impl GameTime {
    /// `CALifeTimeManager::game_time`: the clock `elapsed` real milliseconds later. The
    /// result is defined by the C++ for `time_factor * elapsed` from 0 up to 2^64.
    pub fn after(&self, elapsed: u32) -> u64 {
        self.game_time.wrapping_add((self.time_factor * elapsed as f32) as u64)
    }

    /// `CALifeTimeManager::save`, which first moves the clock on by the time since the last
    /// call (`Device.dwTimeGlobal - m_start_time`).
    pub fn save(&mut self, w: &mut Writer, elapsed: u32) -> Result<()> {
        self.game_time = self.after(elapsed);
        w.open_chunk(GAME_TIME_CHUNK_DATA)?;
        w.w_u64(self.game_time)?;
        w.w_float(self.time_factor)?;
        w.w_float(self.normal_time_factor)?;
        Ok(w.close_chunk()?)
    }

    pub fn load(r: &mut Reader) -> Result<GameTime> {
        need_chunk(r, GAME_TIME_CHUNK_DATA)?;
        Ok(GameTime { game_time: r.r_u64()?, time_factor: r.r_float()?, normal_time_factor: r.r_float()? })
    }
}

/// Which spawn file a save belongs to, and the level the player was on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpawnInfo {
    pub spawn_name: Vec<u8>,
    pub guid: Guid,
    /// Level id and name. Saves made before level packs do not have it.
    pub level: Option<(u8, Vec<u8>)>,
}

impl SpawnInfo {
    /// `CALifeSpawnRegistry::save`. The second part, "updates", has an empty chunk for
    /// every object of the spawn file: `vertices` are their numbers in rising order.
    pub fn save(&self, w: &mut Writer, vertices: impl IntoIterator<Item = u16>) -> Result<()> {
        w.open_chunk(SPAWN_CHUNK_DATA)?;
        w.open_chunk(0)?;
        w.w_string_z(&self.spawn_name)?;
        w.w(&self.guid)?;
        if let Some((id, name)) = &self.level {
            w.w_u8(*id)?;
            w.w_string_z(name)?;
        }
        w.close_chunk()?;
        w.open_chunk(1)?;
        for vertex in vertices {
            w.open_chunk(vertex.into())?;
            w.close_chunk()?;
        }
        w.close_chunk()?;
        Ok(w.close_chunk()?)
    }

    /// `CALifeSpawnRegistry::load(IReader&, LPCSTR)`: the spawn file's name and guid. The
    /// level is not looked at when a game is loaded.
    pub fn load(r: &mut Reader) -> Result<SpawnInfo> {
        need_chunk(r, SPAWN_CHUNK_DATA)?;
        let chunk = r.open_chunk(SPAWN_CHUNK_DATA)?.ok_or(SaveError::NoChunk(SPAWN_CHUNK_DATA))?;
        let part = chunk.reader().open_chunk(0)?.ok_or(SaveError::NoChunk(0))?;
        let mut r = part.reader();
        let spawn_name = r.r_string_z()?.to_vec();
        if spawn_name.len() >= STRING_PATH as usize {
            return Err(SaveError::NameTooLong); // the C++ puts it into a path of that size
        }
        Ok(SpawnInfo { spawn_name, guid: guid(&mut r)?, level: None })
    }

    /// The same as `CSavedGameWrapper` reads it for the load menu. `None` when the chunk
    /// has no first part.
    pub fn load_for_menu(r: &mut Reader) -> Result<Option<SpawnInfo>> {
        let chunk = r.open_chunk(SPAWN_CHUNK_DATA)?.ok_or(SaveError::NoChunk(SPAWN_CHUNK_DATA))?;
        let Some(part) = chunk.reader().open_chunk(0)? else {
            return Ok(None);
        };
        let mut r = part.reader();
        let mut info = SpawnInfo { spawn_name: r.r_string_z_buf(STRING_PATH)?.to_vec(), guid: guid(&mut r)?, level: None };
        if r.elapsed() > 0 {
            info.level = Some((r.r_u8()?, r.r_string_z()?.to_vec()));
        }
        Ok(Some(info))
    }
}

// ---- objects ---------------------------------------------------------------------------

/// What the object list needs from an object: `Spawn_Write(packet, TRUE)`, `UPDATE_Write`,
/// `Spawn_Read` and `UPDATE_Read`.
pub trait SavedObject {
    fn spawn_write(&mut self, p: &mut NetPacket) -> se::Result<()>;
    fn update_write(&mut self, p: &mut NetPacket) -> se::Result<()>;
    fn spawn_read(&mut self, p: &mut NetPacket) -> se::Result<()>;
    fn update_read(&mut self, p: &mut NetPacket) -> se::Result<()>;
}

/// An object in the list, with what decides whether and where it is saved.
#[derive(Debug, Clone)]
pub struct ListedObject<T> {
    pub object: T,
    /// `ID_Parent`, 0xffff for none: who carries it.
    pub parent: u16,
    /// `children`: what it carries.
    pub children: Vec<u16>,
    /// `can_save()`
    pub can_save: bool,
    /// `redundant()`: an empty squad, for example.
    pub redundant: bool,
}

/// `CALifeObjectRegistry::save` for one packet: its size in two bytes, then the packet.
fn write_packet(w: &mut Writer, p: &NetPacket) -> Result<()> {
    w.w_u16(p.count as u16)?;
    Ok(w.w(p.bytes())?)
}

fn write_object<T: SavedObject>(w: &mut Writer, object: &mut T) -> Result<()> {
    let mut p = NetPacket::new();
    object.spawn_write(&mut p)?;
    write_packet(w, &p)?;
    p.w_begin(M_UPDATE)?;
    object.update_write(&mut p)?;
    write_packet(w, &p)
}

fn write_family<T: SavedObject>(w: &mut Writer, objects: &mut BTreeMap<u16, ListedObject<T>>, id: u16, depth: usize) -> Result<u32> {
    // the C++ follows a circle of carriers until the stack is full
    if depth > objects.len() {
        return Err(SaveError::BadData);
    }
    let Some(entry) = objects.get_mut(&id) else {
        return Ok(0);
    };
    write_object(w, &mut entry.object)?;
    let mut count = 1;
    for child in entry.children.clone() {
        if objects.get(&child).is_some_and(|c| c.can_save) {
            count += write_family(w, objects, child, depth + 1)?;
        }
    }
    Ok(count)
}

/// `CALifeObjectRegistry::save`: every object nobody carries, in the order of the ids, each
/// followed by what it carries. Returns the number of objects written.
pub fn write_objects<T: SavedObject>(w: &mut Writer, objects: &mut BTreeMap<u16, ListedObject<T>>) -> Result<u32> {
    w.open_chunk(OBJECT_CHUNK_DATA)?;
    let position = w.tell();
    w.w_u32(u32::MAX)?;
    let mut count = 0;
    let ids: Vec<u16> = objects.iter().filter(|(_, o)| o.can_save && !o.redundant && o.parent == 0xffff).map(|(id, _)| *id).collect();
    for id in ids {
        count += write_family(w, objects, id, 0)?;
    }
    let end = w.tell();
    w.seek(position);
    w.w_u32(count)?;
    w.seek(end);
    w.close_chunk()?;
    Ok(count)
}

/// Loads the next packet of a stream into the buffer, over what is there.
fn read_packet(r: &mut Reader, p: &mut NetPacket) -> Result<()> {
    let count = r.r_u16()?;
    if usize::from(count) > NET_PACKET_SIZE_LIMIT {
        return Err(SaveError::BadData);
    }
    set_packet(p, r.r(count.into())?);
    Ok(())
}

fn set_packet(p: &mut NetPacket, bytes: &[u8]) {
    p.count = bytes.len() as u32;
    p.data[..bytes.len()].copy_from_slice(bytes);
}

/// The object a spawn packet describes, still without its data: `create` gets the section
/// name and answers `None` if the game does not know it.
fn read_spawn<T: SavedObject>(p: &mut NetPacket, create: &mut impl FnMut(&[u8]) -> Option<T>) -> Result<Option<T>> {
    if p.r_begin().0 != M_SPAWN {
        return Err(SaveError::WrongPacket);
    }
    let name = p.r_string_z_s(64).map_err(|e| if e == PacketError::StringTooLong { SaveError::NameTooLong } else { e.into() })?;
    let Some(mut object) = create(&name) else {
        return Ok(None);
    };
    object.spawn_read(p)?;
    Ok(Some(object))
}

fn read_update<T: SavedObject>(p: &mut NetPacket, object: &mut T) -> Result<()> {
    if p.r_begin().0 != M_UPDATE {
        return Err(SaveError::WrongPacket);
    }
    Ok(object.update_read(p)?)
}

/// `CALifeObjectRegistry::get_object`. `None` for an object the game does not know, which
/// is skipped.
pub fn read_object<T: SavedObject>(r: &mut Reader, create: &mut impl FnMut(&[u8]) -> Option<T>) -> Result<Option<T>> {
    let mut p = NetPacket::new();
    read_packet(r, &mut p)?;
    let Some(mut object) = read_spawn(&mut p, create)? else {
        let count = r.r_u16()?;
        r.advance(count.into())?;
        return Ok(None);
    };
    read_packet(r, &mut p)?;
    read_update(&mut p, &mut object)?;
    Ok(Some(object))
}

/// `CALifeObjectRegistry::load`: the known objects in the order of the save.
pub fn read_objects<T: SavedObject>(r: &mut Reader, mut create: impl FnMut(&[u8]) -> Option<T>) -> Result<Vec<T>> {
    need_chunk(r, OBJECT_CHUNK_DATA)?;
    let mut objects = Vec::new();
    for _ in 0..r.r_u32()? {
        objects.extend(read_object(r, &mut create)?);
    }
    Ok(objects)
}

// ---- registries ------------------------------------------------------------------------

/// `save_data` and `load_data`: how a value lies in the save. `version` is the save's.
pub trait Saved<'a>: Sized {
    fn save(&self, w: &mut Writer) -> Result<()>;
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self>;
}

macro_rules! saved_numbers {
    ($($ty:ty: $w:ident $r:ident),*) => {$(
        impl<'a> Saved<'a> for $ty {
            fn save(&self, w: &mut Writer) -> Result<()> {
                Ok(w.$w(*self)?)
            }
            fn load(r: &mut Reader<'a>, _: u32) -> Result<Self> {
                Ok(r.$r()?)
            }
        }
    )*};
}
saved_numbers!(u16: w_u16 r_u16, u32: w_u32 r_u32, i32: w_s32 r_s32, u64: w_u64 r_u64, f32: w_float r_float);

impl<'a> Saved<'a> for Text<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        Ok(w.w_string_z(self)?)
    }
    fn load(r: &mut Reader<'a>, _: u32) -> Result<Self> {
        Ok(r.r_string_z()?)
    }
}

impl<'a, K: Saved<'a>, V: Saved<'a>> Saved<'a> for (K, V) {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.0.save(w)?;
        self.1.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok((K::load(r, version)?, V::load(r, version)?))
    }
}

impl<'a, T: Saved<'a>> Saved<'a> for Vec<T> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        w.w_u32(self.len() as u32)?;
        self.iter().try_for_each(|x| x.save(w))
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        let mut list = Vec::new(); // not reserved: a damaged count can be anything
        for _ in 0..r.r_u32()? {
            list.push(T::load(r, version)?);
        }
        Ok(list)
    }
}

impl<'a, K: Saved<'a> + Ord, V: Saved<'a>> Saved<'a> for BTreeMap<K, V> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        w.w_u32(self.len() as u32)?;
        self.iter().try_for_each(|(k, v)| {
            k.save(w)?;
            v.save(w)
        })
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        let mut map = BTreeMap::new();
        for _ in 0..r.r_u32()? {
            let (key, value) = <(K, V)>::load(r, version)?;
            map.entry(key).or_insert(value);
        }
        Ok(map)
    }
}

/// A map from text to a number. The C++ keeps it in the order of the texts' memory
/// addresses, so any order may be found in a save; here it stays in the order given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextMap<'a>(pub Vec<(Text<'a>, i32)>);

impl<'a> Saved<'a> for TextMap<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.0.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        let mut seen = std::collections::HashSet::new();
        let mut list = <Vec<(Text<'a>, i32)>>::load(r, version)?;
        list.retain(|(name, _)| seen.insert(*name));
        Ok(TextMap(list))
    }
}

/// `RELATION_DATA`: how much somebody likes others.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Relations {
    /// by object id
    pub personal: BTreeMap<u16, i32>,
    /// by number of the community
    pub communities: BTreeMap<i32, i32>,
}

impl<'a> Saved<'a> for Relations {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.personal.save(w)?;
        self.communities.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok(Relations { personal: Saved::load(r, version)?, communities: Saved::load(r, version)? })
    }
}

/// `GAME_NEWS_DATA`. `show_time` is not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameNews<'a> {
    /// 0 = news, 1 = talk
    pub kind: u32,
    pub caption: Text<'a>,
    pub text: Text<'a>,
    pub receive_time: u64,
    pub texture_name: Text<'a>,
}

impl<'a> Saved<'a> for GameNews<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.kind.save(w)?;
        self.caption.save(w)?;
        self.text.save(w)?;
        self.receive_time.save(w)?;
        self.texture_name.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok(GameNews {
            kind: Saved::load(r, version)?,
            caption: Saved::load(r, version)?,
            text: Saved::load(r, version)?,
            receive_time: Saved::load(r, version)?,
            texture_name: Saved::load(r, version)?,
        })
    }
}

/// `SLocationKey` with the saved part of its `CMapLocation`: a mark on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MapMark<'a> {
    pub object_id: u16,
    pub spot_type: Text<'a>,
    pub hint: Text<'a>,
    pub flags: u32,
    pub owner_task_id: Text<'a>,
}

impl<'a> Saved<'a> for MapMark<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.object_id.save(w)?;
        self.spot_type.save(w)?;
        w.w_u8(0)?;
        self.hint.save(w)?;
        self.flags.save(w)?;
        self.owner_task_id.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        let object_id = Saved::load(r, version)?;
        let spot_type = Saved::load(r, version)?;
        r.r_u8()?;
        let hint: Text = Saved::load(r, version)?;
        Ok(MapMark {
            object_id,
            spot_type,
            // CMapLocation::SetHint; the flag it clears is overwritten by the next line
            hint: if hint == b"disable_hint" { b"" } else { hint },
            flags: Saved::load(r, version)?,
            owner_task_id: Saved::load(r, version)?,
        })
    }
}

/// `CMapLocationRegistry::save`: only the marks meant for saving.
fn save_marks(marks: &BTreeMap<u16, Vec<MapMark>>, w: &mut Writer) -> Result<()> {
    w.w_u32(marks.len() as u32)?;
    for (id, marks) in marks {
        id.save(w)?;
        marks.iter().copied().filter(|m| m.flags & MAP_MARK_IS_SAVED != 0).collect::<Vec<_>>().save(w)?;
    }
    Ok(())
}

/// `SGameTaskKey` with its `CGameTask`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameTask<'a> {
    pub id: Text<'a>,
    /// 0 = failed, 1 = in progress, 2 = completed, 65535 = none
    pub state: u32,
    /// 0 = storyline, 1 = additional, 65535 = none
    pub kind: u32,
    pub receive_time: u64,
    pub finish_time: u64,
    pub time_to_complete: u64,
    pub timer_finish: u64,
    pub title: Text<'a>,
    pub description: Text<'a>,
    /// `SScriptTaskHelper`: names of the script functions that decide "complete", decide
    /// "fail", run on completion, run on failure.
    pub functions: [Vec<Text<'a>>; 4],
    pub icon_texture_name: Text<'a>,
    pub map_hint: Text<'a>,
    pub map_location: Text<'a>,
    pub map_object_id: u16,
    pub priority: u32,
}

impl<'a> Saved<'a> for GameTask<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.id.save(w)?;
        self.state.save(w)?;
        self.kind.save(w)?;
        self.receive_time.save(w)?;
        self.finish_time.save(w)?;
        self.time_to_complete.save(w)?;
        self.timer_finish.save(w)?;
        self.title.save(w)?;
        self.description.save(w)?;
        self.functions.iter().try_for_each(|list| list.save(w))?;
        self.icon_texture_name.save(w)?;
        self.map_hint.save(w)?;
        self.map_location.save(w)?;
        self.map_object_id.save(w)?;
        self.priority.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok(GameTask {
            id: Saved::load(r, version)?,
            state: Saved::load(r, version)?,
            kind: Saved::load(r, version)?,
            receive_time: Saved::load(r, version)?,
            finish_time: Saved::load(r, version)?,
            time_to_complete: Saved::load(r, version)?,
            timer_finish: Saved::load(r, version)?,
            title: Saved::load(r, version)?,
            description: Saved::load(r, version)?,
            functions: [Saved::load(r, version)?, Saved::load(r, version)?, Saved::load(r, version)?, Saved::load(r, version)?],
            icon_texture_name: Saved::load(r, version)?,
            map_hint: Saved::load(r, version)?,
            map_location: Saved::load(r, version)?,
            map_object_id: Saved::load(r, version)?,
            priority: Saved::load(r, version)?,
        })
    }
}

/// `SStatDetailBData`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatDetail<'a> {
    pub key: Text<'a>,
    pub int_count: i32,
    pub int_points: i32,
    pub str_value: Text<'a>,
}

impl<'a> Saved<'a> for StatDetail<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.key.save(w)?;
        self.int_count.save(w)?;
        self.int_points.save(w)?;
        self.str_value.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok(StatDetail {
            key: Saved::load(r, version)?,
            int_count: Saved::load(r, version)?,
            int_points: Saved::load(r, version)?,
            str_value: if version > 2 { Saved::load(r, version)? } else { b"" },
        })
    }
}

/// `SStatSectionData`
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatSection<'a> {
    pub key: Text<'a>,
    pub data: Vec<StatDetail<'a>>,
}

impl<'a> Saved<'a> for StatSection<'a> {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.data.save(w)?;
        self.key.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        let data = Saved::load(r, version)?;
        Ok(StatSection { data, key: load_section_key(r, version)? })
    }
}

/// The end of `SStatSectionData::load`: version 2 has a number for the section, and a total
/// that is no longer used.
fn load_section_key<'a>(r: &mut Reader<'a>, version: u32) -> Result<Text<'a>> {
    if version != 2 {
        return Saved::load(r, version);
    }
    // with the zero byte the C++ gets to see behind every text
    let key: Text = match r.r_s32()? {
        100 => b"total\0",
        1 => b"stalkerkills\0",
        2 => b"monsterkills\0",
        3 => b"quests\0",
        4 => b"artefacts\0",
        5 => b"reputation\0",
        0 => b"foo\0",
        _ => b"\0",
    };
    r.r_s32()?;
    Ok(&key[..key.len() - 1])
}

/// `CALifeRegistryContainer`. The numbers are ids of the objects the entries belong to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Registries<'a> {
    pub info_portions: BTreeMap<u16, Vec<Text<'a>>>,
    pub character_relations: BTreeMap<u16, Relations>,
    pub game_news: BTreeMap<u16, Vec<GameNews<'a>>>,
    pub specific_characters: TextMap<'a>,
    pub map_locations: BTreeMap<u16, Vec<MapMark<'a>>>,
    pub game_tasks: BTreeMap<u16, Vec<GameTask<'a>>>,
    /// `g_active_task_id`
    pub active_task_id: Text<'a>,
    pub actor_statistics: BTreeMap<u16, Vec<StatSection<'a>>>,
}

impl<'a> Registries<'a> {
    pub fn save(&self, w: &mut Writer) -> Result<()> {
        w.open_chunk(REGISTRY_CHUNK_DATA)?;
        self.info_portions.save(w)?;
        self.character_relations.save(w)?;
        self.game_news.save(w)?;
        self.specific_characters.save(w)?;
        save_marks(&self.map_locations, w)?;
        self.game_tasks.save(w)?;
        self.active_task_id.save(w)?;
        self.actor_statistics.save(w)?;
        Ok(w.close_chunk()?)
    }

    pub fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        need_chunk(r, REGISTRY_CHUNK_DATA)?;
        Ok(Registries {
            info_portions: Saved::load(r, version)?,
            character_relations: Saved::load(r, version)?,
            game_news: Saved::load(r, version)?,
            specific_characters: Saved::load(r, version)?,
            map_locations: Saved::load(r, version)?,
            game_tasks: Saved::load(r, version)?,
            active_task_id: Saved::load(r, version)?,
            actor_statistics: Saved::load(r, version)?,
        })
    }
}

// ---- whole saves -----------------------------------------------------------------------

/// Everything in a save, unpacked.
#[derive(Debug, Clone)]
pub struct SaveGame<'a, T> {
    pub version: u32,
    pub time: GameTime,
    pub spawn: SpawnInfo,
    pub objects: Vec<T>,
    pub registries: Registries<'a>,
}

/// `CALifeStorageManager::load(void*, ...)`: the data after unpacking.
pub fn read_save<'a, T: SavedObject>(data: &'a [u8], create: impl FnMut(&[u8]) -> Option<T>) -> Result<SaveGame<'a, T>> {
    let mut r = Reader::new(data)?;
    let version = read_header(&mut r)?;
    Ok(SaveGame {
        version,
        time: GameTime::load(&mut r)?,
        spawn: SpawnInfo::load(&mut r)?,
        objects: read_objects(&mut r, create)?,
        registries: Registries::load(&mut r, version)?,
    })
}

/// `CALifeStorageManager::save`: the data before packing. `elapsed` as for
/// [`GameTime::save`], `vertices` as for [`SpawnInfo::save`].
pub fn write_save<T: SavedObject>(
    time: &mut GameTime,
    elapsed: u32,
    spawn: &SpawnInfo,
    vertices: impl IntoIterator<Item = u16>,
    objects: &mut BTreeMap<u16, ListedObject<T>>,
    registries: &Registries,
) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    write_header(&mut w)?;
    time.save(&mut w, elapsed)?;
    spawn.save(&mut w, vertices)?;
    write_objects(&mut w, objects)?;
    registries.save(&mut w)?;
    Ok(w.into_data())
}

/// What `CSavedGameWrapper` gets out of a save for the load menu.
#[derive(Debug, Clone)]
pub struct SaveSummary<T> {
    pub game_time: u64,
    /// The first object, the player: the menu shows the health.
    pub actor: T,
    /// `None`: no level can be shown. With `level` empty the caller has to look the level up
    /// in the spawn file, by the player's place in the game graph.
    pub spawn: Option<SpawnInfo>,
}

/// `CSavedGameWrapper::CSavedGameWrapper` after unpacking. For a file that is not a valid
/// save ([`valid_saved_game`]) the C++ shows a new game's time, full health and no level.
pub fn read_summary<T: SavedObject>(data: &[u8], mut create: impl FnMut(&[u8]) -> Option<T>) -> Result<SaveSummary<T>> {
    let mut r = Reader::new(data)?;
    let game_time = GameTime::load(&mut r)?.game_time;
    need_chunk(&mut r, OBJECT_CHUNK_DATA)?;
    r.r_u32()?;
    let actor = read_object(&mut r, &mut create)?.ok_or(SaveError::BadData)?;
    Ok(SaveSummary { game_time, actor, spawn: SpawnInfo::load_for_menu(&mut r)? })
}

// ---- spawn files -----------------------------------------------------------------------

/// `XRAI_CURRENT_VERSION` and `XRAI_LARGE_VERSION`
pub const SPAWN_FILE_VERSIONS: [u32; 2] = [10, 13];

/// `CALifeSpawnHeader`: the first chunk of a spawn file.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpawnFileHeader {
    pub version: u32,
    pub guid: Guid,
    pub graph_guid: Guid,
    pub count: u32,
    pub level_count: u32,
}

impl SpawnFileHeader {
    pub fn load(r: &mut Reader) -> Result<Self> {
        let version = r.r_u32()?;
        if !SPAWN_FILE_VERSIONS.contains(&version) {
            return Err(SaveError::BadData);
        }
        Ok(SpawnFileHeader { version, guid: guid(r)?, graph_guid: guid(r)?, count: r.r_u32()?, level_count: r.r_u32()? })
    }

    /// The first chunk as `CALifeSpawnRegistry::save_spawn` writes it.
    pub fn save(&self, w: &mut Writer) -> Result<()> {
        w.w_u32(self.version)?;
        w.w(&self.guid)?;
        w.w(&self.graph_guid)?;
        w.w_u32(self.count)?;
        Ok(w.w_u32(self.level_count)?)
    }
}

/// `CServerEntityWrapper::save`: an object as spawn files keep it.
pub fn write_spawn_object<T: SavedObject>(w: &mut Writer, object: &mut T) -> Result<()> {
    let mut p = NetPacket::new();
    w.open_chunk(0)?;
    object.spawn_write(&mut p)?;
    write_packet(w, &p)?;
    w.close_chunk()?;
    w.open_chunk(1)?;
    p.w_begin(M_UPDATE)?;
    object.update_write(&mut p)?;
    write_packet(w, &p)?;
    Ok(w.close_chunk()?)
}

/// Opens a chunk whose contents stay where they are.
fn open_plain<'a>(r: &mut Reader<'a>, id: u32) -> Result<Option<Reader<'a>>> {
    Ok(r.open_chunk(id)?.map(Chunk::into_reader_for_good))
}

fn packet_bytes<'a>(r: &mut Reader<'a>) -> Result<Text<'a>> {
    let count = r.r_u16()?;
    if usize::from(count) > NET_PACKET_SIZE_LIMIT {
        return Err(SaveError::BadData);
    }
    Ok(r.r(count.into())?)
}

/// The spawn packet and the update packet of the next object of a save, for the game to make it. No update if that is
/// damaged: `get_object` does not notice if it skips an unknown object.
pub(crate) fn next_packets<'a>(r: &mut Reader<'a>) -> Result<(Text<'a>, Option<Text<'a>>)> {
    let spawn = packet_bytes(r)?;
    let before = r.tell();
    if let Ok(update) = packet_bytes(r) {
        return Ok((spawn, Some(update)));
    }
    r.seek(before);
    let size = r.r_u16()?;
    r.advance(size.into())?;
    Ok((spawn, None))
}

/// The start of an unpacked save as loading a game reads it: version, clock, spawns and how many objects there are.
/// They come next then.
pub(crate) fn read_start(r: &mut Reader) -> Result<(u32, GameTime, SpawnInfo, u32)> {
    let version = read_header(r)?;
    let time = GameTime::load(r)?;
    let spawn = SpawnInfo::load(r)?;
    need_chunk(r, OBJECT_CHUNK_DATA)?;
    let (count, objects) = (r.r_u32()?, r.tell());
    need_chunk(r, REGISTRY_CHUNK_DATA)?;
    r.seek(objects);
    Ok((version, time, spawn, count))
}

/// The spawn packet and the update packet of an object as spawn files keep it.
fn spawn_object_packets<'a>(r: &mut Reader<'a>) -> Result<[Text<'a>; 2]> {
    let spawn = packet_bytes(&mut open_plain(r, 0)?.ok_or(SaveError::NoChunk(0))?)?;
    let update = packet_bytes(&mut open_plain(r, 1)?.ok_or(SaveError::NoChunk(1))?)?;
    Ok([spawn, update])
}

/// `CServerEntityWrapper::load`. The game has to know every object of a spawn file.
fn make_spawn_object<T: SavedObject>(packets: [Text; 2], create: &mut impl FnMut(&[u8]) -> Option<T>) -> Result<T> {
    let mut p = NetPacket::new();
    set_packet(&mut p, packets[0]);
    let mut object = read_spawn(&mut p, create)?.ok_or(SaveError::BadData)?;
    set_packet(&mut p, packets[1]);
    read_update(&mut p, &mut object)?;
    Ok(object)
}

/// `SPAWN_GRAPH`: the objects of a spawn file and which can lead to which, with a weight.
#[derive(Debug, Clone)]
pub struct SpawnGraph<T> {
    pub vertices: BTreeMap<u16, SpawnVertex<T>>,
}

#[derive(Debug, Clone)]
pub struct SpawnVertex<T> {
    pub object: T,
    pub edges: Vec<(u16, f32)>,
}

impl<T: SavedObject> SpawnGraph<T> {
    /// `CGraphAbstractSerialize::save`
    pub fn save(&mut self, w: &mut Writer) -> Result<()> {
        w.open_chunk(0)?;
        w.w_u32(self.vertices.len() as u32)?;
        w.close_chunk()?;
        w.open_chunk(1)?;
        for (i, (id, vertex)) in self.vertices.iter_mut().enumerate() {
            w.open_chunk(i as u32)?;
            w.open_chunk(0)?;
            w.w_u16(*id)?;
            w.close_chunk()?;
            w.open_chunk(1)?;
            write_spawn_object(w, &mut vertex.object)?;
            w.close_chunk()?;
            w.close_chunk()?;
        }
        w.close_chunk()?;
        w.open_chunk(2)?;
        for (id, vertex) in self.vertices.iter().filter(|(_, v)| !v.edges.is_empty()) {
            w.w_u16(*id)?;
            vertex.edges.save(w)?;
        }
        Ok(w.close_chunk()?)
    }

    pub fn load(r: &mut Reader, mut create: impl FnMut(&[u8]) -> Option<T>) -> Result<Self> {
        let parts = SpawnGraphParts::load(r)?;
        let mut vertices = BTreeMap::new();
        for (id, packets) in parts.vertices {
            let object = make_spawn_object(packets, &mut create)?;
            vertices.entry(id).or_insert(SpawnVertex { object, edges: Vec::new() });
        }
        for (from, to, weight) in parts.edges {
            vertices.get_mut(&from).ok_or(SaveError::BadData)?.edges.push((to, weight));
        }
        Ok(SpawnGraph { vertices })
    }
}

/// The same graph with the packets of its objects still packets. Of two objects with one id
/// the first counts.
pub struct SpawnGraphParts<'a> {
    pub vertices: Vec<(u16, [Text<'a>; 2])>,
    pub edges: Vec<(u16, u16, f32)>,
}

impl<'a> SpawnGraphParts<'a> {
    /// `CGraphAbstractSerialize::load`. The stored number of objects is not used.
    pub fn load(r: &mut Reader<'a>) -> Result<Self> {
        open_plain(r, 0)?.ok_or(SaveError::NoChunk(0))?.r_u32()?;
        let mut vertices = Vec::new();
        let mut known = BTreeSet::new();
        let mut list = open_plain(r, 1)?.ok_or(SaveError::NoChunk(1))?;
        let mut end = None;
        while let Some((_, chunk)) = list.open_chunk_iterator(end)? {
            end = Some(chunk.end);
            let mut r = chunk.into_reader_for_good();
            let id = open_plain(&mut r, 0)?.ok_or(SaveError::NoChunk(0))?.r_u16()?;
            let mut object = open_plain(&mut r, 1)?.ok_or(SaveError::NoChunk(1))?;
            vertices.push((id, spawn_object_packets(&mut object)?));
            known.insert(id);
        }
        let mut edges = Vec::new();
        let Some(mut r) = open_plain(r, 2)? else {
            return Ok(SpawnGraphParts { vertices, edges });
        };
        while !r.eof() {
            let from = r.r_u16()?;
            for (to, weight) in <Vec<(u16, f32)>>::load(&mut r, 0)? {
                if !known.contains(&from) || !known.contains(&to) {
                    return Err(SaveError::BadData);
                }
                edges.push((from, to, weight));
            }
        }
        Ok(SpawnGraphParts { vertices, edges })
    }
}

/// `CLevelPoint`: a place where an artefact can appear.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LevelPoint {
    pub point: [f32; 3],
    pub level_vertex_id: u32,
    pub distance: f32,
}

impl<'a> Saved<'a> for LevelPoint {
    fn save(&self, w: &mut Writer) -> Result<()> {
        self.point.iter().try_for_each(|x| x.save(w))?;
        self.level_vertex_id.save(w)?;
        self.distance.save(w)
    }
    fn load(r: &mut Reader<'a>, version: u32) -> Result<Self> {
        Ok(LevelPoint { point: r.r_floats()?, level_vertex_id: Saved::load(r, version)?, distance: Saved::load(r, version)? })
    }
}

/// A spawn file. The patrol paths (chunk 3) and the game graph (chunk 4) are not taken
/// apart here.
#[derive(Debug, Clone)]
pub struct SpawnFile<T> {
    pub header: SpawnFileHeader,
    pub spawns: SpawnGraph<T>,
    pub artefact_positions: Vec<LevelPoint>,
}

impl<T: SavedObject> SpawnFile<T> {
    /// `CALifeSpawnRegistry::save_spawn`. The header's `count` is not used: the number of
    /// objects is written.
    pub fn save(&mut self, w: &mut Writer, patrol_paths: &[u8], game_graph: &[u8]) -> Result<()> {
        w.open_chunk(0)?;
        SpawnFileHeader { count: self.spawns.vertices.len() as u32, ..self.header }.save(w)?;
        w.close_chunk()?;
        w.open_chunk(1)?;
        self.spawns.save(w)?;
        w.close_chunk()?;
        w.open_chunk(2)?;
        self.artefact_positions.save(w)?;
        w.close_chunk()?;
        w.w_chunk(3, patrol_paths)?;
        Ok(w.w_chunk(4, game_graph)?)
    }

    /// The first three chunks, as `CALifeSpawnRegistry::load(IReader&, xrGUID*)` reads them.
    pub fn load(r: &mut Reader, create: impl FnMut(&[u8]) -> Option<T>) -> Result<Self> {
        let header = SpawnFileHeader::load(&mut r.open_chunk(0)?.ok_or(SaveError::NoChunk(0))?.reader())?;
        let spawns = SpawnGraph::load(&mut r.open_chunk(1)?.ok_or(SaveError::NoChunk(1))?.reader(), create)?;
        let artefact_positions = Saved::load(&mut r.open_chunk(2)?.ok_or(SaveError::NoChunk(2))?.reader(), 0)?;
        Ok(SpawnFile { header, spawns, artefact_positions })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An object that saves who it is.
    #[derive(Default)]
    struct Thing {
        section: Vec<u8>,
        id: u16,
        parent: u16,
        updated: u32,
    }

    impl SavedObject for Thing {
        fn spawn_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
            p.w_begin(M_SPAWN)?;
            p.w_string_z(&self.section)?;
            p.w_u16(self.id)?;
            Ok(p.w_u16(self.parent)?)
        }
        fn update_write(&mut self, p: &mut NetPacket) -> se::Result<()> {
            Ok(p.w_u32(5000 + u32::from(self.id))?)
        }
        fn spawn_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
            p.r_begin();
            self.section = p.r_string_z()?;
            self.id = p.r_u16()?;
            self.parent = p.r_u16()?;
            Ok(())
        }
        fn update_read(&mut self, p: &mut NetPacket) -> se::Result<()> {
            self.updated = p.r_u32()?;
            Ok(())
        }
    }

    fn listed(section: &[u8], id: u16, parent: u16, children: Vec<u16>) -> (u16, ListedObject<Thing>) {
        let object = Thing { section: section.to_vec(), id, parent, updated: 0 };
        (id, ListedObject { object, parent, children, can_save: true, redundant: false })
    }

    #[test]
    fn a_save_comes_back() {
        let mut objects =
            BTreeMap::from([listed(b"wpn_ak74", 3, 7, vec![]), listed(b"actor", 0, 0xffff, vec![]), listed(b"stalker", 7, 0xffff, vec![3])]);
        let task = GameTask { id: b"zat_b38", state: 1, functions: [vec![b"f.done"], vec![], vec![b"a", b"b"], vec![]], ..GameTask::default() };
        let mark = MapMark { object_id: 7, spot_type: b"primary_object", hint: b"st_hint", flags: 1, owner_task_id: b"zat_b38" };
        let registries = Registries {
            info_portions: BTreeMap::from([(0, vec![&b"zat_b38_started"[..]])]),
            character_relations: BTreeMap::from([(7, Relations { personal: BTreeMap::from([(0, -500)]), communities: BTreeMap::from([(2, 1000)]) })]),
            specific_characters: TextMap(vec![(b"sim_default_stalker", 7)]),
            map_locations: BTreeMap::from([(0, vec![mark, MapMark { flags: 0, ..mark }])]),
            game_tasks: BTreeMap::from([(0, vec![task])]),
            active_task_id: b"zat_b38",
            ..Registries::default()
        };
        let spawn = SpawnInfo { spawn_name: b"all".to_vec(), guid: [9; 16], level: Some((4, b"zaton".to_vec())) };
        let mut time = GameTime { game_time: 1000, time_factor: 10.0, normal_time_factor: 10.0 };
        let data = write_save(&mut time, 50, &spawn, [0, 1, 2], &mut objects, &registries).unwrap();

        let save = read_save(&data, |_| Some(Thing::default())).unwrap();
        assert_eq!((save.version, save.time.game_time), (ALIFE_VERSION, 1500));
        assert_eq!((&save.spawn.spawn_name, save.spawn.guid), (&spawn.spawn_name, spawn.guid));
        let read: Vec<_> = save.objects.iter().map(|o| (&o.section[..], o.id, o.parent, o.updated)).collect();
        assert_eq!(read, [(&b"actor"[..], 0, 0xffff, 5000), (b"stalker", 7, 0xffff, 5007), (b"wpn_ak74", 3, 7, 5003)]);
        let mut expected = registries.clone();
        expected.map_locations.insert(0, vec![mark]); // the other is not for saving
        assert_eq!(save.registries, expected);

        let summary = read_summary(&data, |_| Some(Thing::default())).unwrap();
        assert_eq!((summary.game_time, summary.actor.id, summary.spawn), (1500, 0, Some(spawn)));
    }

    #[test]
    fn damaged_saves_are_errors_not_panics() {
        let mut objects = BTreeMap::from([listed(b"actor", 0, 0xffff, vec![0x77])]);
        let spawn = SpawnInfo { spawn_name: b"all".to_vec(), ..SpawnInfo::default() };
        let data = write_save(&mut GameTime::default(), 0, &spawn, [], &mut objects, &Registries::default()).unwrap();
        for end in 0..data.len() {
            assert!(read_save(&data[..end], |_| Some(Thing::default())).is_err(), "cut at {end}");
        }
        for at in 0..data.len() {
            let mut data = data.clone();
            data[at] ^= 0xff;
            let _ = read_save(&data, |_| Some(Thing::default()));
            let _ = read_summary(&data, |_| Some(Thing::default()));
        }
    }

    #[test]
    fn carrying_in_a_circle_is_an_error() {
        let mut objects = BTreeMap::from([listed(b"a", 1, 0xffff, vec![2]), listed(b"b", 2, 1, vec![1])]);
        assert_eq!(write_objects(&mut Writer::new(), &mut objects), Err(SaveError::BadData));
    }
}
