//! Memory of the graphics card, buffers, and the memory that the processor writes for it.

use super::gpu::{gpu, Batch, Result};
use super::line::State;
use ash::vk;
use core::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use vk::BufferUsageFlags as Use;

// ---- room in large blocks ----

/// Windows gives no more than about 4000 pieces of memory to a program, so each one holds many things.
const BLOCK: u64 = 64 << 20;

/// Who reads and writes it
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Who {
    /// Only the graphics card
    Card,
    /// The processor writes it, and the graphics card copies it once.
    Loads,
    /// The processor writes it anew all the time, and the graphics card reads it right there.
    Moving,
    /// The graphics card writes it for the processor.
    Back,
}
/// A place in a block
#[derive(Debug)]
pub struct Room {
    pub memory: vk::DeviceMemory,
    pub offset: u64,
    size: u64,
    block: usize,
    /// Where the processor writes, or null
    pub to: *mut u8,
}
struct Block {
    memory: vk::DeviceMemory,
    size: u64,
    /// The type of memory, and whether it is for pictures: these must not be too near to buffers.
    kind: (u32, bool),
    /// From where on, and how much
    free: BTreeMap<u64, u64>,
    to: *mut u8,
}
impl Block {
    fn take(&mut self, size: u64, align: u64) -> Option<u64> {
        let (&from, &room) = self.free.iter().find(|(from, room)| from.next_multiple_of(align) + size <= **from + **room)?;
        let at = from.next_multiple_of(align);
        self.free.remove(&from);
        if at > from {
            self.free.insert(from, at - from);
        }
        if at + size < from + room {
            self.free.insert(at + size, from + room - at - size);
        }
        Some(at)
    }
    fn give_back(&mut self, mut from: u64, mut size: u64) {
        if let Some((&before, &room)) = self.free.range(..from).next_back() {
            if before + room == from {
                self.free.remove(&before);
                (from, size) = (before, size + room);
            }
        }
        if let Some(room) = self.free.remove(&(from + size)) {
            size += room;
        }
        self.free.insert(from, size);
    }
    fn is_empty(&self) -> bool {
        self.free.get(&0) == Some(&self.size)
    }
}
pub struct Memory {
    types: Vec<vk::MemoryType>,
    /// The size of the heap of each type
    heaps: Vec<u64>,
    blocks: Mutex<Vec<Option<Block>>>,
}
// SAFETY: the pointers are of memory that stays mapped, and who has the room is the only one to write there.
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

impl Memory {
    pub fn new(about: &vk::PhysicalDeviceMemoryProperties) -> Self {
        let types = about.memory_types_as_slice().to_vec();
        Self { heaps: types.iter().map(|t| about.memory_heaps[t.heap_index as usize].size).collect(), types, blocks: Mutex::default() }
    }
    /// Types of memory for it, the best one first
    fn fitting(&self, who: Who, allowed: u32) -> Vec<u32> {
        use vk::MemoryPropertyFlags as P;
        let worth = |i: usize| {
            let has = |flags| self.types[i].property_flags.contains(flags);
            let written = P::HOST_VISIBLE | P::HOST_COHERENT;
            Some(match who {
                Who::Card => 2 * has(P::DEVICE_LOCAL) as i32 - has(P::HOST_VISIBLE) as i32,
                _ if !has(written) => return None,
                Who::Loads => 4 - 2 * has(P::DEVICE_LOCAL) as i32 - has(P::HOST_CACHED) as i32,
                // If the processor reaches all of the card's own memory, and not just a small window into it
                Who::Moving => 2 * (has(P::DEVICE_LOCAL) && self.heaps[i] > 1 << 30) as i32 - has(P::HOST_CACHED) as i32,
                Who::Back => has(P::HOST_CACHED) as i32,
            })
        };
        let mut all: Vec<(i32, u32)> = (0..self.types.len()).filter(|i| allowed >> i & 1 != 0).filter_map(|i| Some((-worth(i)?, i as u32))).collect();
        all.sort();
        all.into_iter().map(|(_, i)| i).collect()
    }
    /// `alone`: this picture or buffer wants a block for itself
    pub unsafe fn take(&self, need: &vk::MemoryRequirements, who: Who, is_picture: bool, alone: Option<vk::MemoryDedicatedAllocateInfo>) -> Result<Room> {
        let mut blocks = self.blocks.lock().unwrap_or_else(PoisonError::into_inner);
        let is_large = alone.is_some() || need.size > BLOCK / 4;
        let mut failed = vk::Result::ERROR_OUT_OF_DEVICE_MEMORY;
        for kind in self.fitting(who, need.memory_type_bits) {
            let mut found = None;
            if !is_large {
                found = blocks.iter_mut().enumerate().filter_map(|(i, b)| Some((i, b.as_mut()?))).filter(|(_, b)| b.kind == (kind, is_picture) && b.size == BLOCK).find_map(|(i, b)| Some((i, b.take(need.size, need.alignment)?)));
            }
            if found.is_none() {
                let size = if is_large { need.size } else { BLOCK };
                let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(if is_picture { vk::MemoryAllocateFlags::empty() } else { vk::MemoryAllocateFlags::DEVICE_ADDRESS });
                let mut alone = alone;
                let mut info = vk::MemoryAllocateInfo::default().allocation_size(size).memory_type_index(kind).push_next(&mut flags);
                if let Some(alone) = &mut alone {
                    info = info.push_next(alone);
                }
                let memory = match gpu().device.allocate_memory(&info, None) {
                    Ok(memory) => memory,
                    Err(e) => {
                        failed = e;
                        continue;
                    }
                };
                // All that can be reached is, for anybody may get a place in it later.
                let is_reached = self.types[kind as usize].property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
                let to = if !is_reached { core::ptr::null_mut() } else { gpu().device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())?.cast() };
                let mut block = Block { memory, size, kind: (kind, is_picture), free: [(0, size)].into(), to };
                block.take(need.size, need.alignment);
                let i = blocks.iter().position(|b| b.is_none()).unwrap_or(blocks.len());
                if i == blocks.len() { blocks.push(Some(block)) } else { blocks[i] = Some(block) }
                found = Some((i, 0));
            }
            let (block, offset) = found.unwrap();
            let of = blocks[block].as_ref().unwrap();
            let to = if of.to.is_null() { of.to } else { of.to.add(offset as usize) };
            return Ok(Room { memory: of.memory, offset, size: need.size, block, to });
        }
        Err(failed.into())
    }
    /// Nothing is in it any more.
    pub unsafe fn give_back(&self, room: Room) {
        let mut blocks = self.blocks.lock().unwrap_or_else(PoisonError::into_inner);
        let of = blocks[room.block].as_mut().unwrap();
        of.give_back(room.offset, room.size);
        if !of.is_empty() {
            return;
        }
        // One empty block of each kind stays for what comes next.
        let (kind, size) = (of.kind, of.size);
        let others = blocks.iter().enumerate().any(|(i, b)| i != room.block && b.as_ref().is_some_and(|b| b.kind == kind && b.size == BLOCK && b.is_empty()));
        if size != BLOCK || others {
            gpu().device.free_memory(blocks[room.block].take().unwrap().memory, None);
        }
    }
}

/// A buffer, its room and its address
pub unsafe fn bytes(size: u64, who: Who, what: Use) -> Result<(vk::Buffer, Room, u64)> {
    let device = &gpu().device;
    let what = what | Use::TRANSFER_SRC | Use::TRANSFER_DST | Use::SHADER_DEVICE_ADDRESS;
    let buffer = device.create_buffer(&vk::BufferCreateInfo::default().size(size.max(4)).usage(what), None)?;
    let room = match gpu().memory.take(&device.get_buffer_memory_requirements(buffer), who, false, None) {
        Ok(room) => room,
        Err(e) => {
            device.destroy_buffer(buffer, None);
            return Err(e);
        }
    };
    device.bind_buffer_memory(buffer, room.memory, room.offset)?;
    let address = device.get_buffer_device_address(&vk::BufferDeviceAddressInfo::default().buffer(buffer));
    Ok((buffer, room, address))
}

// ---- memory that the processor writes ----

/// The smallest piece: what numbers for shaders have to begin at
const SMALLEST: u32 = 8;
/// Pieces up to this size are used again and again.
const LARGEST: u32 = 22;
const PAGE: u64 = 1 << LARGEST;

/// A buffer that many pieces are in
struct Page {
    of: vk::Buffer,
    room: Option<Room>,
    address: u64,
}
impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: with the last piece, which the graphics card is done with
        unsafe {
            gpu().device.destroy_buffer(self.of, None);
            gpu().memory.give_back(self.room.take().unwrap());
        }
    }
}
// SAFETY: as [`Piece`]
unsafe impl Send for Page {}
unsafe impl Sync for Page {}

/// A piece of it, as large as a power of two
#[derive(Clone)]
pub struct Piece {
    pub of: vk::Buffer,
    pub offset: u64,
    pub to: *mut u8,
    pub address: u64,
    page: Arc<Page>,
    who: Who,
    /// None: too large to be kept
    class: Option<usize>,
}
// SAFETY: memory that stays mapped. Who has the piece is the only one to write there.
unsafe impl Send for Piece {}

#[derive(Default)]
pub struct Pieces {
    /// For loads, and for what moves
    all: [Mutex<Free>; 2],
    /// How often Vulkan was asked for memory
    pub asked: AtomicUsize,
}
#[derive(Default)]
struct Free {
    free: [Vec<Piece>; (LARGEST - SMALLEST + 1) as usize],
    page: Option<(Piece, u64)>,
}
impl Pieces {
    /// For something that is copied from there
    pub fn take(&self, size: u64) -> Result<Piece> {
        self.take_for(Who::Loads, size)
    }
    pub fn take_for(&self, who: Who, size: u64) -> Result<Piece> {
        let power = size.max(1).next_power_of_two().trailing_zeros().max(SMALLEST);
        if power > LARGEST {
            return self.page(who, size);
        }
        let class = (power - SMALLEST) as usize;
        let mut all = self.of(who).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(piece) = all.free[class].pop() {
            return Ok(piece);
        }
        let size = 1u64 << power;
        // Each size begins at a multiple of itself.
        let at = all.page.as_ref().map(|(_, used)| used.next_multiple_of(size)).filter(|at| at + size <= PAGE);
        let at = match at {
            Some(at) => at,
            None => {
                all.page = Some((self.page(who, PAGE)?, 0));
                0
            }
        };
        let (page, used) = all.page.as_mut().unwrap();
        *used = at + size;
        Ok(Piece { offset: at, to: page.to.wrapping_add(at as usize), address: page.address + at, class: Some(class), ..page.clone() })
    }
    fn of(&self, who: Who) -> &Mutex<Free> {
        &self.all[(who == Who::Moving) as usize]
    }
    fn page(&self, who: Who, size: u64) -> Result<Piece> {
        self.asked.fetch_add(1, Relaxed);
        // SAFETY: plain calls; it stays mapped as long as it is there.
        unsafe {
            let (of, room, address) = bytes(size, who, Use::UNIFORM_BUFFER | Use::VERTEX_BUFFER | Use::INDEX_BUFFER | Use::STORAGE_BUFFER)?;
            let to = room.to;
            Ok(Piece { of, offset: 0, to, address, page: Arc::new(Page { of, room: Some(room), address }), who, class: None })
        }
    }
    /// The graphics card is done with it.
    pub fn give_back(&self, piece: Piece) {
        debug_assert_eq!(piece.page.address + piece.offset, piece.address);
        if let Some(class) = piece.class {
            self.of(piece.who).lock().unwrap_or_else(PoisonError::into_inner).free[class].push(piece);
        }
    }
}

// ---- buffers ----

pub enum Place {
    /// In the memory of the graphics card, and who used it last
    Own(Own),
    /// Written by the processor again and again, each time to another piece
    Moving(Cell<Option<Piece>>),
    /// The same, but small: numbers for shaders. They stay with the processor, and [`line`](super::line) copies them into a page of
    /// its own right before a draw, without a lock. Only one thread at a time has such a buffer.
    Small(Small),
    /// For the processor to read: its memory, and the batch of orders that writes it
    Back(Own, Cell<u64>),
}
pub struct Small {
    data: Box<[core::cell::UnsafeCell<u128>]>,
    /// Another one each time that the processor wants to write
    version: Cell<u64>,
    /// Where it was copied to last: by which list, which version, and the place in the page
    pub put: Cell<Put>,
}
#[derive(Clone, Copy, Default)]
pub struct Put {
    pub list: u64,
    pub version: u64,
    pub of: vk::Buffer,
    pub offset: u64,
}
/// Of this size a shader sees at most of a buffer of numbers.
const MOST_NUMBERS: u32 = 65536;
impl Small {
    pub fn version(&self) -> u64 {
        self.version.get()
    }
    pub fn data(&self) -> *const u8 {
        self.data.as_ptr().cast()
    }
}
pub struct Own {
    pub buffer: vk::Buffer,
    room: Cell<Option<Room>>,
    /// Where the processor reads it, or null
    pub data: *const u8,
    address: u64,
    pub state: Cell<State>,
    /// The last list that said it reads this, so that it says so once
    pub read_by: AtomicU64,
}
impl Own {
    unsafe fn new(size: u64, who: Who, what: Use) -> Result<Self> {
        let (buffer, room, address) = bytes(size, who, what)?;
        Ok(Self { buffer, data: room.to, room: Cell::new(Some(room)), address, state: Cell::new(State::READ), read_by: AtomicU64::new(0) })
    }
}
impl Drop for Own {
    fn drop(&mut self) {
        gpu().retire(Gone::Buffer(self.buffer, self.room.take().unwrap()));
    }
}
pub struct Buffer {
    pub size: u32,
    /// Bytes of a row of a copied picture. 0 for others
    pub stride: u32,
    pub place: Place,
}
impl Buffer {
    /// `data`: of `size` bytes. Without, it is all zeros.
    pub unsafe fn own(size: u32, data: Option<*const u8>, is_rows: bool) -> Result<Self> {
        let what = if is_rows { Use::UNIFORM_TEXEL_BUFFER | Use::STORAGE_TEXEL_BUFFER | Use::INDIRECT_BUFFER } else { Use::VERTEX_BUFFER | Use::INDEX_BUFFER };
        let own = Own::new(size.next_multiple_of(4).into(), Who::Card, what)?;
        let to = own.buffer;
        if let Some(data) = data {
            let piece = gpu().pieces.take(size.into())?;
            core::ptr::copy_nonoverlapping(data, piece.to, size as usize);
            let (of, at) = (piece.of, piece.offset);
            if size != 0 {
                gpu().upload(size.into(), Some(piece), |device, list| device.cmd_copy_buffer(list, of, to, &[vk::BufferCopy { src_offset: at, dst_offset: 0, size: size.into() }]))?;
            }
        } else {
            gpu().upload(0, None, |device, list| device.cmd_fill_buffer(list, to, 0, vk::WHOLE_SIZE, 0))?;
        }
        Ok(Self { size, stride: 0, place: Place::Own(own) })
    }
    pub fn moving(size: u32, _each: u32) -> Result<Self> {
        let new = Self { size, stride: 0, place: Place::Moving(Cell::new(None)) };
        new.write(true)?;
        Ok(new)
    }
    /// Numbers for shaders
    pub fn small(size: u32) -> Result<Self> {
        if size > MOST_NUMBERS {
            return Self::moving(size, 0);
        }
        let data = (0..size.div_ceil(16)).map(|_| core::cell::UnsafeCell::new(0)).collect();
        Ok(Self { size, stride: 0, place: Place::Small(Small { data, version: Cell::new(1), put: Cell::default() }) })
    }
    pub unsafe fn back(size: u32) -> Result<Self> {
        Ok(Self { size, stride: 0, place: Place::Back(Own::new(size.into(), Who::Back, Use::empty())?, Cell::new(0)) })
    }
    fn with_piece<T>(now: &Cell<Option<Piece>>, what: impl FnOnce(&Piece) -> T) -> Option<T> {
        // SAFETY: only who has the buffer writes it, and nobody else meanwhile.
        unsafe { (*now.as_ptr()).as_ref() }.map(what)
    }
    /// What it lies in, and where
    pub fn resource(&self) -> (vk::Buffer, u64) {
        match &self.place {
            Place::Own(of) | Place::Back(of, _) => (of.buffer, 0),
            Place::Moving(now) => Self::with_piece(now, |p| (p.of, p.offset)).expect("a moving buffer has a piece"),
            Place::Small(s) => (s.put.get().of, s.put.get().offset),
        }
    }
    pub fn address(&self) -> u64 {
        match &self.place {
            Place::Own(of) | Place::Back(of, _) => of.address,
            Place::Moving(now) => Self::with_piece(now, |p| p.address).unwrap_or(0),
            Place::Small(_) => 0,
        }
    }
    /// Where the processor writes. `anew`: nobody needs what is there, and it may still be read.
    pub fn write(&self, anew: bool) -> Result<*mut u8> {
        let now = match &self.place {
            Place::Moving(now) => now,
            Place::Small(s) => {
                s.version.set(s.version.get() + 1);
                return Ok(s.data.as_ptr().cast::<u8>().cast_mut());
            }
            _ => return Err(vk::Result::ERROR_MEMORY_MAP_FAILED.into()),
        };
        if anew {
            let new = gpu().pieces.take_for(Who::Moving, self.size.into())?;
            if let Some(old) = now.replace(Some(new)) {
                gpu().retire(old);
            }
        }
        Ok(Self::with_piece(now, |p| p.to).unwrap_or(core::ptr::null_mut()))
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        if let Place::Moving(now) = &self.place {
            if let Some(piece) = now.take() {
                gpu().retire(piece);
            }
        }
    }
}

/// What goes when the graphics card is done with the orders that may use it
pub enum Gone {
    Picture(vk::Image, Room),
    Look(vk::ImageView),
    Rows(vk::BufferView),
    Buffer(vk::Buffer, Room),
    Piece(Piece),
    Questions(vk::QueryPool),
    /// The row, and the number in it
    Slot(u32, u32),
}
// SAFETY: as [`Piece`]
unsafe impl Send for Gone {}
impl From<Piece> for Gone {
    fn from(it: Piece) -> Self {
        Gone::Piece(it)
    }
}
impl Gone {
    unsafe fn go(self) {
        let (gpu, device) = (gpu(), &gpu().device);
        match self {
            Gone::Picture(image, room) => {
                device.destroy_image(image, None);
                gpu.memory.give_back(room);
            }
            Gone::Look(view) => device.destroy_image_view(view, None),
            Gone::Rows(view) => device.destroy_buffer_view(view, None),
            Gone::Buffer(buffer, room) => {
                device.destroy_buffer(buffer, None);
                gpu.memory.give_back(room);
            }
            Gone::Piece(piece) => gpu.pieces.give_back(piece),
            Gone::Questions(pool) => device.destroy_query_pool(pool, None),
            Gone::Slot(row, number) => gpu.slots.give_back(row, number),
        }
    }
}
/// What waits for that, by the batches of the one that draws and of uploads
#[derive(Default)]
pub struct Waiting(Mutex<std::collections::VecDeque<(Batch, Gone)>>);
impl Waiting {
    pub fn add(&self, after: Batch, gone: Gone) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_back((after, gone));
    }
    pub unsafe fn clean(&self, done: Batch) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while all.front().is_some_and(|(after, _)| after.draws <= done.draws && after.uploads <= done.uploads) {
            all.pop_front().unwrap().1.go();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_in_a_block() {
        let mut b = Block { memory: vk::DeviceMemory::null(), size: 1000, kind: (0, false), free: [(0, 1000)].into(), to: core::ptr::null_mut() };
        assert_eq!([b.take(10, 1), b.take(100, 64), b.take(40, 1), b.take(900, 1)], [Some(0), Some(64), Some(10), None]);
        b.give_back(64, 100);
        b.give_back(0, 10);
        assert!(!b.is_empty());
        b.give_back(10, 40);
        assert!(b.is_empty() && b.take(1000, 256) == Some(0));
    }
}
