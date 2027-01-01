//! Buffers, and the memory that the processor writes for the graphics card.

use super::gpu::{gpu, Batch};
use core::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use windows::core::Result;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub unsafe fn committed(device: &ID3D12Device, heap: D3D12_HEAP_TYPE, desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES, clear: Option<&D3D12_CLEAR_VALUE>) -> Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, CreationNodeMask: 1, VisibleNodeMask: 1, ..Default::default() };
    let mut to = None;
    device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, clear.map(|c| c as *const _), &mut to)?;
    Ok(to.unwrap())
}
pub fn bytes(size: u64, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    }
}

// ---- memory that the processor writes ----

/// The smallest piece: what numbers for shaders have to begin at
const SMALLEST: u32 = 8;
/// Pieces up to this size are used again and again.
const LARGEST: u32 = 22;
const PAGE: u64 = 1 << LARGEST;

/// A piece of it, as large as a power of two
#[derive(Clone)]
pub struct Piece {
    pub of: ID3D12Resource,
    pub offset: u64,
    pub to: *mut u8,
    pub address: u64,
    /// None: too large to be kept
    class: Option<usize>,
}
// SAFETY: memory that stays mapped. Who has the piece is the only one to write there.
unsafe impl Send for Piece {}

#[derive(Default)]
pub struct Pieces {
    all: Mutex<Free>,
    /// How often Windows was asked for memory
    pub asked: AtomicUsize,
}
#[derive(Default)]
struct Free {
    free: [Vec<Piece>; (LARGEST - SMALLEST + 1) as usize],
    page: Option<(Piece, u64)>,
}
impl Pieces {
    pub fn take(&self, size: u64) -> Result<Piece> {
        let power = size.max(1).next_power_of_two().trailing_zeros().max(SMALLEST);
        if power > LARGEST {
            return self.page(size);
        }
        let class = (power - SMALLEST) as usize;
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(piece) = all.free[class].pop() {
            return Ok(piece);
        }
        let size = 1u64 << power;
        // Each size begins at a multiple of itself.
        let at = all.page.as_ref().map(|(_, used)| used.next_multiple_of(size)).filter(|at| at + size <= PAGE);
        let at = match at {
            Some(at) => at,
            None => {
                all.page = Some((self.page(PAGE)?, 0));
                0
            }
        };
        let (page, used) = all.page.as_mut().unwrap();
        *used = at + size;
        Ok(Piece { of: page.of.clone(), offset: at, to: page.to.wrapping_add(at as usize), address: page.address + at, class: Some(class) })
    }
    fn page(&self, size: u64) -> Result<Piece> {
        self.asked.fetch_add(1, Relaxed);
        // SAFETY: plain calls of Direct3D; it stays mapped as long as it is there.
        unsafe {
            let of = committed(&gpu().device, D3D12_HEAP_TYPE_UPLOAD, &bytes(size, D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_GENERIC_READ, None)?;
            let mut to = core::ptr::null_mut();
            of.Map(0, Some(&D3D12_RANGE::default()), Some(&mut to))?;
            let address = of.GetGPUVirtualAddress();
            Ok(Piece { of, offset: 0, to: to.cast(), address, class: None })
        }
    }
    /// The graphics card is done with it.
    pub fn give_back(&self, piece: Piece) {
        if let Some(class) = piece.class {
            self.all.lock().unwrap_or_else(PoisonError::into_inner).free[class].push(piece);
        }
    }
}

// ---- buffers ----

pub enum Place {
    /// In the memory of the graphics card, and the state it is in within the orders of now
    Own(ID3D12Resource, Cell<D3D12_RESOURCE_STATES>, Cell<u64>),
    /// Written by the processor again and again, each time to another piece
    Moving(Cell<Option<Piece>>),
    /// Numbers for shaders, which change with nearly every draw. They lie in the usual memory, and the line that draws with them copies
    /// them to a page of its own: the mark of the line, and where they are there
    Small(UnsafeCell<Box<[u128]>>, Cell<(u64, u64)>),
    /// For the processor to read: its memory, and the batch of orders that writes it
    Back(ID3D12Resource, *const u8, Cell<u64>),
}
pub struct Buffer {
    pub size: u32,
    /// Bytes of each thing, for shaders that read things. 0 for others
    pub stride: u32,
    pub place: Place,
    /// It was filled when it was made, and nobody writes to it: no line has to look after it. Until somebody does
    pub stays: AtomicBool,
    /// Where the graphics card finds it, but for small ones
    at: Cell<u64>,
}
impl Buffer {
    /// `data`: of `size` bytes
    pub unsafe fn own(size: u32, data: Option<*const u8>, flags: D3D12_RESOURCE_FLAGS) -> Result<Self> {
        let resource = committed(&gpu().device, D3D12_HEAP_TYPE_DEFAULT, &bytes(size.next_multiple_of(4).into(), flags), D3D12_RESOURCE_STATE_COMMON, None)?;
        if let Some(data) = data {
            let piece = gpu().pieces.take(size.into())?;
            core::ptr::copy_nonoverlapping(data, piece.to, size as usize);
            let (of, at) = (piece.of.clone(), piece.offset);
            gpu().upload(size.into(), piece, |list| {
                list.CopyBufferRegion(&resource, 0, &of, at, size.into());
                // Shaders and the rest read it from the next batch on. In this one it stays as it is.
            })?;
        }
        let at = Cell::new(resource.GetGPUVirtualAddress());
        let stays = AtomicBool::new(data.is_some() && flags == D3D12_RESOURCE_FLAG_NONE);
        Ok(Self { size, stride: 0, place: Place::Own(resource, Cell::new(D3D12_RESOURCE_STATE_COMMON), Cell::new(0)), stays, at })
    }
    pub fn moving(size: u32, stride: u32) -> Result<Self> {
        let new = Self { size, stride, place: Place::Moving(Cell::new(None)), stays: false.into(), at: Cell::new(0) };
        new.write(true)?;
        Ok(new)
    }
    pub fn small(size: u32) -> Self {
        let room = vec![0; size.div_ceil(16).max(1) as usize].into_boxed_slice();
        Self { size, stride: 0, place: Place::Small(UnsafeCell::new(room), Cell::new((0, 0))), stays: false.into(), at: Cell::new(0) }
    }
    pub unsafe fn back(size: u32) -> Result<Self> {
        let resource = committed(&gpu().device, D3D12_HEAP_TYPE_READBACK, &bytes(size.into(), D3D12_RESOURCE_FLAG_NONE), D3D12_RESOURCE_STATE_COPY_DEST, None)?;
        let mut at = core::ptr::null_mut();
        resource.Map(0, None, Some(&mut at))?;
        let address = resource.GetGPUVirtualAddress();
        Ok(Self { size, stride: 0, place: Place::Back(resource, at.cast(), Cell::new(0)), stays: false.into(), at: Cell::new(address) })
    }
    /// Shaders count things from the begin of the memory, so that the first one has to be at a multiple of its size.
    fn shift(&self, piece: &Piece) -> u64 {
        if self.stride == 0 { 0 } else { piece.offset.next_multiple_of(self.stride.into()) - piece.offset }
    }
    fn piece(&self) -> Option<Piece> {
        let Place::Moving(now) = &self.place else { return None };
        let piece = now.take();
        now.set(piece.clone());
        piece
    }
    /// What it lies in, and where
    pub fn resource(&self) -> (ID3D12Resource, u64) {
        match &self.place {
            Place::Own(of, ..) | Place::Back(of, ..) => (of.clone(), 0),
            Place::Moving(_) => self.piece().map(|p| (self.shift(&p) + p.offset, p.of)).map(|(at, of)| (of, at)).expect("a moving buffer has a piece"),
            Place::Small(..) => unreachable!("nobody copies numbers for shaders"),
        }
    }
    /// Not of a small one: see [`Pages::address`]
    pub fn address(&self) -> u64 {
        self.at.get()
    }
    /// Where the processor writes. `anew`: nobody needs what is there, and it may still be read.
    pub fn write(&self, anew: bool) -> Result<*mut u8> {
        if let Place::Small(room, copied) = &self.place {
            copied.set((0, 0));
            // SAFETY: only the line that it is for writes and reads there
            return Ok(unsafe { (*room.get()).as_mut_ptr().cast() });
        }
        let Place::Moving(now) = &self.place else { return Err(windows::Win32::Foundation::E_INVALIDARG.into()) };
        if anew {
            let new = gpu().pieces.take(self.size as u64 + u64::from(self.stride))?;
            self.at.set(new.address + self.shift(&new));
            if let Some(old) = now.replace(Some(new)) {
                gpu().retire(old);
            }
        }
        let piece = now.take();
        let to = piece.as_ref().map_or(core::ptr::null_mut(), |p| p.to.wrapping_add(self.shift(p) as usize));
        now.set(piece);
        Ok(to)
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        match &self.place {
            Place::Small(..) => {}
            Place::Own(of, ..) | Place::Back(of, ..) => gpu().retire(of.clone()),
            Place::Moving(now) => {
                if let Some(piece) = now.take() {
                    gpu().retire(piece);
                }
            }
        }
    }
}

/// Memory of one line for small buffers, filled from front to back. It goes back as a whole.
#[derive(Default)]
pub struct Pages {
    pub all: Vec<Piece>,
    used: u64,
}
impl Pages {
    const SIZE: u64 = 1 << 20;
    /// Where the graphics card finds what is in a buffer now. `mark`: of the line with these pages, another one each time they are new
    pub fn address(&mut self, b: &Buffer, mark: u64) -> u64 {
        let Place::Small(room, copied) = &b.place else { return b.address() };
        let (by, at) = copied.get();
        if by == mark {
            return at;
        }
        let size = u64::from(b.size).max(1);
        if self.all.is_empty() || self.used + size > Self::SIZE {
            match gpu().pieces.take(Self::SIZE.max(size)) {
                Ok(piece) => self.all.push(piece),
                Err(e) => super::events::stop(&format!("DirectX 12 has no memory for numbers of shaders: {e} {}", gpu().lost().unwrap_or_default())),
            }
            self.used = 0;
        }
        let page = self.all.last().unwrap();
        let at = page.address + self.used;
        // SAFETY: the page has room, and the buffer has so many bytes
        unsafe { core::ptr::copy_nonoverlapping((*room.get()).as_ptr().cast::<u8>(), page.to.add(self.used as usize), b.size as usize) };
        self.used = (self.used + size).next_multiple_of(256);
        copied.set((mark, at));
        at
    }
}

/// What goes when the graphics card is done with the orders that may use it
pub enum Gone {
    Resource(#[allow(dead_code)] ID3D12Resource),
    Piece(Piece),
    Questions(#[allow(dead_code)] ID3D12QueryHeap),
    /// Of the heap that shaders see
    Chunk(u32),
    /// A list, and the memory for it
    Listed(ID3D12GraphicsCommandList, ID3D12CommandAllocator),
    Heap(#[allow(dead_code)] ID3D12DescriptorHeap),
}
impl From<ID3D12Resource> for Gone {
    fn from(it: ID3D12Resource) -> Self {
        Gone::Resource(it)
    }
}
impl From<Piece> for Gone {
    fn from(it: Piece) -> Self {
        Gone::Piece(it)
    }
}
/// What waits for that, by the batches of the one that draws and of uploads
#[derive(Default)]
pub struct Waiting(Mutex<std::collections::VecDeque<(Batch, Gone)>>);
impl Waiting {
    pub fn add(&self, after: Batch, gone: Gone) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_back((after, gone));
    }
    /// What is free now
    pub fn clean(&self, done: Batch, mut free: impl FnMut(Gone)) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        while all.front().is_some_and(|(after, _)| after.draws <= done.draws && after.uploads <= done.uploads) {
            free(all.pop_front().unwrap().1);
        }
    }
}
