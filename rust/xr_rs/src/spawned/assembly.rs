//! The map of all levels while packs and overlays change it. Was in `src/xrGame/game_graph_builder.cpp`; the places and ways
//! are in [`crate::navigation::graph_builder`].

use super::host::show;
use crate::configs::Sect;
use crate::math::Vec3;
use crate::navigation::game_graph::{cross_table, CrossCell, CrossHeader};
use crate::navigation::graph_builder::{foreign_cell, renumber_cells, Appended, Builder, LevelHere, Refused, Substituted, NOT_TAKEN};
use crate::navigation::level_links;
use crate::navigation::whole_map::{block_size, is_readable, table_header, Guid, Header, Level, Map};

pub(super) struct Assembly<'a> {
    base: &'a Map,
    header: Header,
    graph: Builder,
    /// The tables of levels that came from packs, each with the number of its level
    tables: Vec<(u8, Vec<u8>)>,
    pub(super) dirty: bool,
}

/// `CGameLevelCrossTable::CHeader` behind the size of a table: where its version and the number of its map are
const VERSION_AT: usize = 4;
const MAP_AT: usize = 4 + size_of::<CrossHeader>() - size_of::<Guid>();

fn refusal(why: Refused) -> String {
    match why {
        Refused::Full => "game graph vertex limit reached",
        Refused::Empty => "level has no graph vertices",
    }
    .into()
}

/// The cross table of a level of a pack, if it can be used
fn good_table<'a>(pack: &'a Map, level: &Level) -> Result<&'a [u8], String> {
    let table = pack.table(level.id).ok_or("no cross table in the pack")?;
    let header = table_header(table).ok_or("no cross table in the pack")?;
    if !is_readable(header.version) {
        return Err(format!("cross table version {} is not readable", header.version as i32));
    }
    let (_, cells) = cross_table(table, 0)
        .ok_or_else(|| format!("cross table of {} bytes is too short for {} AI nodes", table.len(), { header.level_vertex_count } as i32))?;
    if { header.level_guid } != level.guid {
        return Err("cross table does not match the level".into());
    }
    match foreign_cell(cells, &pack.graph(), level.id) {
        Some(cell) => Err(format!("cross table cell {cell} points outside the level")),
        None => Ok(table),
    }
}

fn nodes_of(table: Option<&[u8]>) -> u32 {
    table.and_then(table_header).map_or(0, |header| header.level_vertex_count)
}

/// How many cells a level of a pack has
pub(super) fn nodes(pack: &Map, level: u8) -> u32 {
    nodes_of(pack.table(level))
}

impl<'a> Assembly<'a> {
    pub(super) fn new(base: &'a Map) -> Self {
        Assembly { base, header: base.header.clone(), graph: Builder::new(&base.graph()), tables: Vec::new(), dirty: false }
    }

    pub(super) fn there(&self, name: &[u8]) -> Option<&Level> {
        self.header.level(name)
    }

    fn table(&self, level: u8) -> Option<&[u8]> {
        self.tables.iter().find(|t| t.0 == level).map(|t| &t.1[..]).or_else(|| self.base.table(level))
    }

    /// How many cells a level has
    pub(super) fn nodes(&self, level: u8) -> u32 {
        nodes_of(self.table(level))
    }

    pub(super) fn vertices(&self) -> u32 {
        self.graph.counts()[0]
    }

    /// Keeps the table of a level that has come from a pack. `ids`: where the vertices of the pack are here
    fn adopt(&mut self, level: u8, table: &[u8], ids: &[u32]) {
        let mut own = table.to_vec();
        own[VERSION_AT..VERSION_AT + 4].copy_from_slice(&u32::from(self.header.version).to_le_bytes());
        for (at, half) in self.header.guid.iter().enumerate() {
            own[MAP_AT + 8 * at..][..8].copy_from_slice(&half.to_le_bytes());
        }
        let count = nodes_of(Some(table)) as usize;
        let cells = &mut own[4 + size_of::<CrossHeader>()..][..count * size_of::<CrossCell>()];
        // SAFETY: plain numbers without alignment, and there is room for as many
        renumber_cells(unsafe { core::slice::from_raw_parts_mut(cells.as_mut_ptr().cast(), count) }, ids);
        self.tables.retain(|t| t.0 != level);
        self.tables.push((level, own));
        self.dirty = true;
    }

    /// Adds a level of a pack under the number `id`. `ids` gets the numbers here of its vertices.
    pub(super) fn append(&mut self, pack: &Map, level: &Level, id: u8, offset: Vec3, ids: &mut [u32]) -> Result<(), String> {
        let Err(at) = self.header.levels.binary_search_by_key(&id, |l| l.id) else {
            let other = self.header.levels.iter().find(|l| l.id == id).map_or(String::new(), |l| show(l.name.to_bytes()));
            return Err(format!("level id {id} is already used by '{other}'"));
        };
        let table = good_table(pack, level)?;
        self.graph.append(&pack.graph(), level.id, id, offset, ids).map_err(refusal)?;
        self.header.levels.insert(at, Level { id, offset, ..level.clone() });
        self.adopt(id, table, ids);
        Ok(())
    }

    /// Puts a level of a pack in the place of the one of that name: places, ways on it, death points and the table. The ways
    /// to other levels stay, with new lengths. The number of the level, and what became of the vertices
    pub(super) fn rebuild(&mut self, pack: &Map, level: &Level, ids: &mut [u32]) -> Result<(u8, Substituted), String> {
        let at = self.header.levels.iter().position(|l| l.name == level.name).ok_or("level is not in the graph")?;
        let Level { id, offset, .. } = self.header.levels[at];
        let table = good_table(pack, level)?;
        let done = self.graph.substitute(&pack.graph(), level.id, id, offset, ids).map_err(refusal)?;
        self.header.levels[at].guid = level.guid;
        self.adopt(id, table, ids);
        Ok((id, done))
    }

    /// Adds the ways of a pack that touch a vertex that came from it, so there is a new level if there are any.
    pub(super) fn edges(&mut self, pack: &Map, ids: &[u32], tolerance: f32) -> Appended {
        let header = &self.header;
        let here = |id: u8| match pack.level_of_id(id.into()) {
            Some(level) => header.level(level.name.to_bytes()).map_or(LevelHere::NotInstalled, |l| LevelHere::Is(l.id)),
            None => LevelHere::Unknown,
        };
        self.graph.append_edges(&pack.graph(), ids, &here, tolerance)
    }

    /// `[graph_links]` or, to `cut` them, `[graph_unlinks]`. How many ways were added or cut
    pub(super) fn links(&mut self, section: &Sect, cut: bool, tolerance: f32, say: &dyn Fn(&[u8])) -> u32 {
        let header = &self.header;
        let (count, changed) = level_links::change(&mut self.graph, section, cut, tolerance, &|name| header.level(name).map(|l| l.id), say);
        self.dirty |= changed;
        count
    }

    /// Cuts all ways between a level and the others. How many
    pub(super) fn isolate(&mut self, level: u8) -> u32 {
        let removed = self.graph.isolate_level(level);
        self.dirty |= removed != 0;
        removed
    }

    /// Moves a level. How many ways have another length then
    pub(super) fn set_offset(&mut self, level: u8, offset: Vec3) -> u32 {
        let Some(own) = self.header.levels.iter_mut().find(|l| l.id == level) else { return 0 };
        let by = offset.sub(own.offset);
        own.offset = offset;
        self.dirty = true;
        self.graph.move_level(level, by)
    }

    /// The new map. If no level came from a pack it uses the tables of the one it was made from, which has to stay as long.
    pub(super) fn build(self) -> Option<Box<Map>> {
        let counts = self.graph.counts();
        let block = usize::try_from(block_size(counts)).ok()?;
        let tables: Vec<&[u8]> =
            if self.tables.is_empty() { Vec::new() } else { self.header.levels.iter().filter_map(|l| self.table(l.id)).collect() };
        let size = block + tables.iter().map(|t| t.len()).sum::<usize>();
        let mut own = vec![0u32; size.div_ceil(4)];
        // SAFETY: the bytes of the numbers
        let bytes = unsafe { core::slice::from_raw_parts_mut(own.as_mut_ptr().cast::<u8>(), size) };
        let (places, rest) = bytes.split_at_mut(block);
        self.graph.write(places);
        let mut at = 0;
        for table in &tables {
            rest[at..at + table.len()].copy_from_slice(table);
            at += table.len();
        }
        let tables = if tables.is_empty() { self.base.tables() } else { core::ptr::from_ref::<[u8]>(rest) };
        let block = own.as_ptr().cast();
        // SAFETY: the map keeps `own`, and the promise above
        unsafe { Map::new(self.header, counts, block, tables, Some(own)) }
    }
}

/// For [`Assembly::append`] and [`Assembly::rebuild`]: none of the vertices of a pack is here yet.
pub(super) fn no_ids(pack: &Map) -> Vec<u32> {
    vec![NOT_TAKEN; pack.graph().vertices().len()]
}
