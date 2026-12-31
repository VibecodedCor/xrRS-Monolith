//! The C interface of what Rust has for itself, declared for C++ in `src/xrGame/xr_rs_ways.h`.
//!
//! C++ looks single cells up in the memory that these objects own, through the addresses they hand
//! out, and closes cells in the mask between searches.

use super::ffi::{CGame, CLevel, CNote};
use super::game_graph::{CrossCell, GameGraph};
use super::level_graph::{expand_old_vertices, Header, LevelGraph, Vertex, LINK_MASK, OLD_VERTEX_SIZE};
use super::Mask;
use crate::file_system::game::GameFile;
use core::ffi::CStr;
use core::ptr::null;
#[cfg(not(windows))] // only the rigs
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use std::cell::Cell;
use std::slice::from_raw_parts;

/// Versions of `level.ai` (`XRAI_CURRENT_VERSION`, `XRAI_LARGE_VERSION`).
const OLD_VERSION: u32 = 10;
const LARGE_VERSION: u32 = 13;

/// Which vertices may be walked on, at first all of them. C++ writes to the words through their address, so
/// there is no reference to them here.
struct Open(*mut [u32]);

impl Open {
    fn new(count: usize) -> Open {
        Open(Box::into_raw(vec![u32::MAX; count.div_ceil(32)].into_boxed_slice()))
    }

    fn words(&self) -> *mut u32 {
        self.0.cast()
    }

    /// # Safety
    /// No one else may use it meanwhile.
    unsafe fn set(&self, places: &[u32], open: bool) {
        let words = &mut *self.0;
        for &place in places {
            if let Some(word) = words.get_mut(place as usize / 32) {
                let bit = 1 << (place % 32);
                *word = if open { *word | bit } else { *word & !bit };
            }
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // Safety: it came from `Box::into_raw` and is dropped once.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

/// `CLevelGraph` in `src/xrGame/level_graph.h`: the cells of the level the game is on.
#[repr(C)]
pub struct OwnedLevel {
    pub(super) view: CLevel,
    count: u32,
    cell_size: f32,
    pub(super) id: AtomicU32,
    // C++ does not know the rest.
    _header: Box<Header>,
    /// The cells of a file of version 10 in the form of version 13, which is used where it lies.
    _expanded: Vec<Vertex>,
    mask: Open,
    _file: Option<GameFile>,
}
const _: () = assert!(size_of::<CLevel>() == 48);

impl OwnedLevel {
    /// `level.ai` in memory, or why it cannot be used
    pub(super) fn read(file: GameFile) -> Result<Self, &'static CStr> {
        // SAFETY: the level keeps the file.
        let level = unsafe { open(file.data().as_ptr(), file.len(), super::ffi::NOTE) };
        let level = level.map_err(|problem| match problem {
            Problem::UnknownVersion => c"Unsupported level.ai version",
            Problem::CutShort => c"Truncated level.ai node array",
            Problem::TooLarge => c"Too many level.ai nodes",
        })?;
        Ok(OwnedLevel { _file: Some(file), ..level })
    }

    pub(super) fn guid(&self) -> [u64; 2] {
        self._header.guid
    }

    pub(super) fn count(&self) -> u32 {
        self.count
    }

    /// What searches look at.
    pub fn view(&self) -> *const CLevel {
        &self.view
    }

    /// Lets searches into some cells, or keeps them out.
    ///
    /// # Safety
    /// No one else may use the mask meanwhile.
    pub(super) unsafe fn set_open(&self, cells: &[u32], open: bool) {
        self.mask.set(cells, open);
    }
}

/// `xr_rs_level_problem`
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u32)]
enum Problem {
    UnknownVersion = 1,
    CutShort = 2,
    TooLarge = 3,
}

unsafe fn open(file: *const u8, size: usize, note: CNote) -> Result<OwnedLevel, Problem> {
    if size < size_of::<Header>() {
        return Err(Problem::CutShort);
    }
    // An archive may have it at any address
    let header = Box::new(file.cast::<Header>().read_unaligned());
    let vertex_size = match header.version {
        OLD_VERSION => OLD_VERTEX_SIZE,
        LARGE_VERSION => size_of::<Vertex>(),
        _ => return Err(Problem::UnknownVersion),
    };
    let count = header.count as usize;
    if (count * vertex_size) as u64 > (size - size_of::<Header>()) as u64 {
        return Err(Problem::CutShort);
    }
    let cells = file.add(size_of::<Header>());
    let mut expanded = Vec::new();
    let vertices = if header.version == LARGE_VERSION {
        if header.count >= LINK_MASK {
            return Err(Problem::TooLarge);
        }
        cells.cast::<Vertex>()
    } else {
        expanded.resize(count, Vertex::default());
        expand_old_vertices(from_raw_parts(cells, count * OLD_VERTEX_SIZE), &mut expanded);
        expanded.as_ptr()
    };
    let mask = Open::new(count);
    let sizes = LevelGraph::new(&header, &[], Mask::new(&[]), &|_, _| {});
    let view = CLevel {
        header: &raw const *header,
        vertices,
        mask: mask.words(),
        row_length: sizes.row_length,
        column_length: sizes.column_length,
        max_x: sizes.max_x,
        max_z: sizes.max_z,
        note,
    };
    let (count, cell_size) = (header.count, header.cell_size);
    Ok(OwnedLevel { view, count, cell_size, id: AtomicU32::new(u32::MAX), _header: header, _expanded: expanded, mask, _file: None })
}

// ---- for the rigs in `oracle`, which make their own levels ----

/// Null and the reason in `problem` if the file cannot be used.
///
/// # Safety
/// `file` must point to `size` bytes that stay there until the level is closed;
/// `problem` must be writable.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_open(file: *const u8, size: usize, note: CNote, problem: *mut u32) -> *mut OwnedLevel {
    match open(file, size, note) {
        Ok(level) => {
            *problem = 0;
            Box::into_raw(Box::new(level))
        }
        Err(reason) => {
            *problem = reason as u32;
            null_mut()
        }
    }
}

/// # Safety
/// `level` must come from `xr_rs_level_open` and not be used again, nor what it handed out.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_close(level: *mut OwnedLevel) {
    if !level.is_null() {
        drop(Box::from_raw(level));
    }
}

/// # Safety
/// `level` must come from `xr_rs_level_open`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_view(level: *const OwnedLevel) -> *const CLevel {
    &raw const (*level).view
}

/// # Safety
/// `level` must come from `xr_rs_level_open`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_level_mask(level: *const OwnedLevel) -> *mut u32 {
    (*level).mask.words()
}

/// `CGameGraph`: the places of all levels and the ways between them, of the game or of a pack of spawns.
pub struct OwnedGame {
    view: CGame,
    mask: Open,
    /// The cells of the cross table of the level that is played, and how many there are.
    table: Cell<(*const CrossCell, usize)>,
}

impl OwnedGame {
    /// `counts` are those of vertices, edges and death points. None if they are too many.
    ///
    /// # Safety
    /// `block` has them all, and they stay there as long as this.
    pub(super) unsafe fn open(block: *const u8, counts: &[u32; 3]) -> Option<Self> {
        let block_size = u32::try_from(super::whole_map::block_size(*counts)).ok()?;
        let mask = Open::new(counts[0] as usize);
        let view = CGame { block, mask: mask.words(), block_size, vertex_count: counts[0] };
        Some(OwnedGame { view, mask, table: Cell::new((null(), 0)) })
    }

    /// What searches look at.
    pub(super) fn view(&self) -> *const CGame {
        &self.view
    }
    pub(super) fn table(&self) -> &[CrossCell] {
        let (cells, count) = self.table.get();
        // SAFETY: what `set_table` was told
        if count == 0 { &[] } else { unsafe { from_raw_parts(cells, count) } }
    }

    /// The cross table of the level that is played now. It has to stay as long as this, or until there is another one.
    pub(super) fn set_table(&self, cells: &[CrossCell]) {
        self.table.set((cells.as_ptr(), cells.len()));
    }

    /// The places and ways, for other parts of Rust. Do not keep it while C++ may close vertices, which it
    /// does between searches.
    pub fn graph(&self) -> GameGraph<'_> {
        // Safety: whoever opened the graph promised that the block stays, and the mask is ours.
        unsafe { super::ffi::game(&self.view) }.expect("a block has room for its vertices")
    }

    /// Lets searches go through a place, or keeps them out.
    ///
    /// # Safety
    /// No one else may use the graph meanwhile.
    pub unsafe fn set_open(&self, vertex: u32, open: bool) {
        self.mask.set(&[vertex], open);
    }

    /// `CGameGraph::cross_table`: for each cell of the level that is played, the nearest vertex and the way to
    /// it. Empty as long as there is no such level.
    pub fn cross_table(&self) -> &[CrossCell] {
        let (cells, count) = self.table.get();
        // Safety: `xr_rs_game_set_table` was promised that they stay.
        unsafe { super::ffi::list(cells, count as u32) }
    }
}

// ---- for the rigs in `oracle`, which make graphs without levels ----

/// # Safety
/// `block` must point to the vertices, edges and death points, which stay there until the graph is closed.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_game_open(block: *const u8, counts: &[u32; 3]) -> *mut OwnedGame {
    OwnedGame::open(block, counts).map_or(null_mut(), |game| Box::into_raw(Box::new(game)))
}

/// # Safety
/// `game` must come from `xr_rs_game_open` and not be used again, nor what it handed out.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_game_close(game: *mut OwnedGame) {
    if !game.is_null() {
        drop(Box::from_raw(game));
    }
}

/// # Safety
/// `game` must come from `xr_rs_game_open`.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_game_view(game: *const OwnedGame) -> *const CGame {
    (*game).view()
}

/// `table` is the size and the header of the cross table of the level that is played and then its cells, or null.
///
/// # Safety
/// The table must be as long as its size says and stay there until the graph is closed or gets another one.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_game_set_table(game: *const OwnedGame, table: *const u8) {
    let cells = if table.is_null() {
        &[][..]
    } else {
        let size = table.cast::<u32>().read_unaligned() as usize;
        super::game_graph::cross_table(from_raw_parts(table, size), 0).map_or(&[][..], |(_, cells)| cells)
    };
    (*game).set_table(cells);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::game_graph;
    use crate::cdb::Vec3;

    extern "C" fn quiet(_: u32, _: *const Vec3) {}

    /// Four bytes at a time, so that it is aligned as a file in the game.
    fn file(version: u32, count: u32, cells: usize) -> Vec<u32> {
        let mut words = vec![version, count, 0.7f32.to_bits(), 10f32.to_bits()];
        words.extend([0f32, 0., 0., 7., 10., 7.].map(f32::to_bits));
        words.extend([0; 4]);
        assert_eq!(words.len() * 4, size_of::<Header>());
        words.resize(words.len() + cells.div_ceil(4), 0);
        words
    }
    fn problem(words: &[u32], size: usize) -> Option<Problem> {
        unsafe { open(words.as_ptr().cast(), size, quiet) }.err()
    }

    #[test]
    fn files_that_cannot_be_used() {
        let words = file(13, 40, 1000);
        let size = size_of::<Header>() + 1000;
        assert_eq!(problem(&words, size), None);
        assert_eq!(problem(&words, size - 1), Some(Problem::CutShort));
        assert_eq!(problem(&words, 10), Some(Problem::CutShort));
        assert_eq!(problem(&file(11, 40, 1000), size), Some(Problem::UnknownVersion));
        assert_eq!(problem(&file(10, 40, 920), size_of::<Header>() + 920), None);
        assert_eq!(problem(&file(10, 40, 920), size_of::<Header>() + 919), Some(Problem::CutShort));
        assert_eq!(problem(&file(13, u32::MAX, 1000), size), Some(Problem::CutShort));
    }

    #[test]
    fn every_cell_is_open_at_first() {
        let words = file(10, 40, 920);
        let level = unsafe { open(words.as_ptr().cast(), size_of::<Header>() + 920, quiet) }.ok().unwrap();
        assert_eq!(unsafe { &*level.mask.0 }, [u32::MAX; 2]);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_block_that_no_u32_can_measure() {
        let block = [0u8; 0];
        assert!(unsafe { xr_rs_game_open(block.as_ptr(), &[3, u32::MAX, 0]) }.is_null());
        let game = unsafe { xr_rs_game_open(block.as_ptr(), &[33, 2, 1]) };
        let view = unsafe { &*xr_rs_game_view(game) };
        assert_eq!((view.block_size, view.vertex_count), (33 * 42 + 2 * 6 + 20, 33));
        assert_eq!(unsafe { &*(*game).mask.0 }, [u32::MAX; 2]);
        unsafe { xr_rs_game_close(game) };
    }

    #[cfg(not(windows))]
    #[test]
    fn graph_and_cross_table_for_the_rest_of_rust() {
        let block = [0u8; 2 * size_of::<game_graph::Vertex>()];
        let game = unsafe { xr_rs_game_open(block.as_ptr(), &[2, 0, 0]) };
        let owned = unsafe { &*game };
        assert_eq!(owned.graph().vertices().len(), 2);
        assert!(owned.cross_table().is_empty());

        // The size, the header and two cells
        let mut table = vec![0u8; 4 + size_of::<game_graph::CrossHeader>()];
        table[8..12].copy_from_slice(&2u32.to_le_bytes());
        for (vertex, distance) in [(1u16, 2.5f32), (0, 7.0)] {
            table.extend(vertex.to_le_bytes());
            table.extend(distance.to_le_bytes());
        }
        let size = table.len() as u32;
        table[..4].copy_from_slice(&size.to_le_bytes());
        unsafe { xr_rs_game_set_table(game, table.as_ptr()) };
        let cells = owned.cross_table().iter().map(|c| (c.vertex_id, { c.distance })).collect::<Vec<_>>();
        assert_eq!(cells, [(1, 2.5), (0, 7.0)]);
        unsafe { xr_rs_game_set_table(game, null()) };
        assert!(owned.cross_table().is_empty());
        unsafe { xr_rs_game_close(game) };
    }
}
