//! The map of all levels (`CGameGraph`): which levels there are, the places on them and the ways between them, and for each
//! level a table with the place that is nearest to each of its cells. As it lies in `all.spawn`, or as mods have changed it.
//! Was in `src/xrGame/game_graph*.h`, `game_level_cross_table*.h` and `src/xrServerEntities/game_graph_space.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::game_graph::{self, CrossHeader, Edge, GameGraph, Vertex, DEATH_POINT_SIZE};
use super::ways_ffi::OwnedGame;
use crate::core_code::stream::{Error, Reader, Writer};
use crate::math::Vec3;
use core::cell::Cell;
use std::ffi::CString;

pub type Guid = [u64; 2];

/// The versions that can be read (`XRAI_CURRENT_VERSION`, `XRAI_LARGE_VERSION`), of a map as of a table
pub fn is_readable(version: u32) -> bool {
    matches!(version, 10 | 13)
}

/// `GameGraph::SLevel`
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub id: u8,
    pub name: CString,
    /// In `game.ltx`
    pub section: CString,
    /// Where it lies among the others
    pub offset: Vec3,
    /// Of its `level.ai`
    pub guid: Guid,
}

/// What a map says of itself before its places
#[derive(Clone, Debug)]
pub struct Header {
    pub version: u8,
    pub guid: Guid,
    /// In the order of their numbers
    pub levels: Vec<Level>,
}

/// Of places, ways and death points
pub type Counts = [u32; 3];

const SIZES: [usize; 3] = [size_of::<Vertex>(), size_of::<Edge>(), DEATH_POINT_SIZE];

/// How many bytes they take, one after the other
pub fn block_size(counts: Counts) -> u64 {
    counts.iter().zip(SIZES).map(|(&count, size)| u64::from(count) * size as u64).sum()
}

fn text(r: &mut Reader) -> Result<CString, Error> {
    Ok(CString::new(r.r_string_z()?).unwrap_or_default())
}

fn guid(r: &mut Reader) -> Result<Guid, Error> {
    Ok([r.r_u64()?, r.r_u64()?])
}

impl Header {
    fn read(r: &mut Reader) -> Result<(Self, Counts), Error> {
        let version = r.r_u8()?;
        let counts = [r.r_u16()?.into(), r.r_u32()?, r.r_u32()?];
        let own = guid(r)?;
        let mut levels: Vec<Level> = Vec::new();
        for _ in 0..r.r_u8()? {
            let name = text(r)?;
            let [x, y, z] = r.r_floats()?;
            let id = r.r_u8()?;
            let level = Level { id, name, section: text(r)?, offset: Vec3::new(x, y, z), guid: guid(r)? };
            if let Err(at) = levels.binary_search_by_key(&id, |l| l.id) {
                levels.insert(at, level);
            }
        }
        Ok((Header { version, guid: own, levels }, counts))
    }

    fn save(&self, [vertices, edges, death_points]: Counts, w: &mut Writer) -> Result<(), Error> {
        w.w_u8(self.version)?;
        w.w_u16(vertices as u16)?;
        w.w_u32(edges)?;
        w.w_u32(death_points)?;
        w.w(&bytes(self.guid))?;
        w.w_u8(self.levels.len() as u8)?;
        for level in &self.levels {
            w.w_string_z(level.name.to_bytes())?;
            for x in [level.offset.x, level.offset.y, level.offset.z] {
                w.w(&x.to_le_bytes())?;
            }
            w.w_u8(level.id)?;
            w.w_string_z(level.section.to_bytes())?;
            w.w(&bytes(level.guid))?;
        }
        Ok(())
    }

    /// The first of that name
    pub fn level(&self, name: &[u8]) -> Option<&Level> {
        self.levels.iter().find(|l| l.name.to_bytes() == name)
    }
}

fn bytes(guid: Guid) -> [u8; 16] {
    let mut to = [0; 16];
    to[..8].copy_from_slice(&guid[0].to_le_bytes());
    to[8..].copy_from_slice(&guid[1].to_le_bytes());
    to
}

/// All levels: what C++ had as `CGameGraph`. It stays where it is, because scripts have pointers into it.
pub struct Map {
    game: OwnedGame,
    /// The places and what follows them, as they lie in the file
    block: *const u8,
    /// Any place of the level that is played
    here: Cell<u16>,
    pub header: Header,
    counts: Counts,
    /// All tables, one after another and each led by its size, in the order of the levels
    tables: *const [u8],
    /// The memory, if nobody else keeps it
    _own: Option<Vec<u32>>,
}

/// Why a map cannot be used
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flaw {
    CutShort,
    Version(u8),
}

impl Map {
    /// # Safety
    /// The block and the tables stay as long as the map, unless they are in `own`.
    pub(crate) unsafe fn new(header: Header, counts: Counts, block: *const u8, tables: *const [u8], own: Option<Vec<u32>>) -> Option<Box<Self>> {
        let game = OwnedGame::open(block, &counts)?;
        Some(Box::new(Map { game, block, here: Cell::new(u16::MAX), header, counts, tables, _own: own }))
    }

    /// As it lies in a spawn file.
    ///
    /// # Safety
    /// `data` stays as long as the map.
    pub unsafe fn read(data: &[u8]) -> Result<Box<Self>, Flaw> {
        let mut r = Reader::new(data).map_err(|_| Flaw::CutShort)?;
        let (header, counts) = Header::read(&mut r).map_err(|_| Flaw::CutShort)?;
        if !is_readable(header.version.into()) {
            return Err(Flaw::Version(header.version));
        }
        let rest = &data[r.tell() as usize..];
        let size = usize::try_from(block_size(counts)).map_err(|_| Flaw::CutShort)?;
        let tables = rest.get(size..).ok_or(Flaw::CutShort)?;
        Self::new(header, counts, rest.as_ptr(), tables, None).ok_or(Flaw::CutShort)
    }

    /// As it lies in a spawn file
    pub fn save(&self, w: &mut Writer) -> Result<(), Error> {
        self.header.save(self.counts, w)?;
        // SAFETY: there are so many of them, as `new` was told.
        w.w(unsafe { core::slice::from_raw_parts(self.block, block_size(self.counts) as usize) })?;
        for number in 0..self.header.levels.len() {
            w.w(self.table_at(number).unwrap_or(&[]))?;
        }
        Ok(())
    }

    pub fn graph(&self) -> GameGraph<'_> {
        self.game.graph()
    }

    /// Any place of the level that is played, 65535 without one
    pub fn here(&self) -> u16 {
        self.here.get()
    }

    pub fn game(&self) -> &OwnedGame {
        &self.game
    }

    pub(crate) fn tables(&self) -> *const [u8] {
        self.tables
    }

    pub fn levels(&self) -> &[Level] {
        &self.header.levels
    }

    pub fn level(&self, name: &[u8]) -> Option<&Level> {
        self.header.level(name)
    }

    pub fn level_of_id(&self, id: u32) -> Option<&Level> {
        self.levels().iter().find(|l| u32::from(l.id) == id)
    }

    /// The level of a vertex, if there is such a vertex
    pub fn level_of(&self, vertex: u32) -> Option<u32> {
        self.graph().vertices().get(vertex as usize).map(|v| v.level_id().into())
    }

    /// The place of a level that is nearest to a point: its number, its cell and how far it is
    pub fn nearest(&self, level: u32, point: Vec3) -> Option<(u32, u32, f32)> {
        let graph = self.graph();
        graph.nearest(u8::try_from(level).ok()?, point).map(|(id, distance)| (id, graph.vertex(id).level_vertex_id(), distance))
    }

    /// Led by its size
    fn table_at(&self, number: usize) -> Option<&[u8]> {
        // SAFETY: they stay as long as the map does.
        let mut rest = unsafe { &*self.tables };
        for _ in 0..number {
            rest = rest.get(size_at(rest)?..)?;
        }
        rest.get(..size_at(rest)?)
    }

    /// The table of a level, led by its size
    pub fn table(&self, level: u8) -> Option<&[u8]> {
        self.table_at(self.levels().iter().position(|l| l.id == level)?)
    }

    /// A level is played now.
    pub(super) fn play(&self, level: u8) {
        let table = self.table(level).and_then(|table| game_graph::cross_table(table, 0));
        self.game.set_table(table.map_or(&[], |(_, cells)| cells));
        self.here.set(self.graph().first_of_level(level.into()).map_or(u16::MAX, |id| id as u16));
    }
}

fn size_at(table: &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(table.get(..4)?.try_into().ok()?) as usize)
}

/// The header of a table that is led by its size
pub fn table_header(table: &[u8]) -> Option<CrossHeader> {
    let bytes = table.get(4..4 + size_of::<CrossHeader>())?;
    // SAFETY: numbers, and as many bytes as they take
    Some(unsafe { bytes.as_ptr().cast::<CrossHeader>().read_unaligned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two levels with a place each, and a table for each
    fn file() -> Vec<u8> {
        let level = |id: u8| Level { id, name: CString::new([b'a' + id]).unwrap(), section: c"s".into(), offset: Vec3::ZERO, guid: [id.into(), 0] };
        let header = Header { version: 10, guid: [7, 8], levels: vec![level(3), level(5)] };
        let mut w = Writer::new();
        header.save([2, 0, 0], &mut w).unwrap();
        for id in [3, 5] {
            let mut v = Vertex::default();
            v.set_level_id(id);
            w.w(v.as_bytes()).unwrap();
        }
        for vertex in [0u16, 1] {
            let mut table = vec![0u8; 4 + size_of::<CrossHeader>()];
            table[8..12].copy_from_slice(&1u32.to_le_bytes());
            table.extend(vertex.to_le_bytes());
            table.extend(2.5f32.to_le_bytes());
            let size = table.len() as u32;
            table[..4].copy_from_slice(&size.to_le_bytes());
            w.w(&table).unwrap();
        }
        w.into_data()
    }

    #[test]
    fn read_played_and_saved() {
        let data = file();
        let map = unsafe { Map::read(&data) }.ok().unwrap();
        assert_eq!(map.level(b"f").map(|l| l.id), Some(5));
        assert_eq!([map.level_of(0), map.level_of(1), map.level_of(2)], [Some(3), Some(5), None]);
        map.play(5);
        assert_eq!(map.here.get(), 1);
        assert_eq!(map.game.cross_table().iter().map(|c| { c.vertex_id }).collect::<Vec<_>>(), [1]);
        let mut w = Writer::new();
        map.save(&mut w).unwrap();
        assert_eq!(w.data(), data);
        assert_eq!(unsafe { Map::read(&data[..60]) }.err(), Some(Flaw::CutShort));
        let mut old = data.clone();
        old[0] = 9;
        assert_eq!(unsafe { Map::read(&old) }.err(), Some(Flaw::Version(9)));
    }
}
