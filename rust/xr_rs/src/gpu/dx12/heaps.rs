//! Places for descriptors. Each view and sampler has one that only the processor sees; what a draw needs is copied from there into
//! the heaps that shaders see.

use super::gpu::gpu;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Graphics::Direct3D12::*;

pub const KINDS: usize = 4;
const EACH: u32 = 1024;

/// A place. It is free again when this goes.
pub struct Slot {
    pub at: D3D12_CPU_DESCRIPTOR_HANDLE,
    kind: D3D12_DESCRIPTOR_HEAP_TYPE,
}
impl Drop for Slot {
    fn drop(&mut self) {
        // What was drawn with it has a copy.
        gpu().slots.all[self.kind.0 as usize].lock().unwrap_or_else(PoisonError::into_inner).free.push(self.at.ptr);
    }
}
#[derive(Default)]
struct OfKind {
    heaps: Vec<ID3D12DescriptorHeap>,
    free: Vec<usize>,
}
#[derive(Default)]
pub struct Slots {
    all: [Mutex<OfKind>; KINDS],
}
impl Slots {
    pub fn new_slot(&self, device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE) -> Slot {
        let mut of = self.all[kind.0 as usize].lock().unwrap_or_else(PoisonError::into_inner);
        if of.free.is_empty() {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: EACH, ..Default::default() };
            // SAFETY: plain calls of Direct3D
            unsafe {
                let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).expect("room for descriptors");
                let (first, step) = (heap.GetCPUDescriptorHandleForHeapStart().ptr, device.GetDescriptorHandleIncrementSize(kind) as usize);
                of.free.extend((0..EACH as usize).rev().map(|i| first + i * step));
                of.heaps.push(heap);
            }
        }
        Slot { at: D3D12_CPU_DESCRIPTOR_HANDLE { ptr: of.free.pop().unwrap() }, kind }
    }
}
/// For views of shaders
pub fn view() -> Slot {
    gpu().slots.new_slot(&gpu().device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
}
pub fn sampler() -> Slot {
    gpu().slots.new_slot(&gpu().device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER)
}
pub fn target() -> Slot {
    gpu().slots.new_slot(&gpu().device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV)
}
pub fn depth() -> Slot {
    gpu().slots.new_slot(&gpu().device, D3D12_DESCRIPTOR_HEAP_TYPE_DSV)
}

/// Places in a row that shaders see
#[derive(Clone, Copy)]
pub struct Row {
    pub cpu: D3D12_CPU_DESCRIPTOR_HANDLE,
    pub gpu: D3D12_GPU_DESCRIPTOR_HANDLE,
    step: usize,
}
impl Row {
    /// For orders that are never sent
    pub const NONE: Self = Self { cpu: D3D12_CPU_DESCRIPTOR_HANDLE { ptr: 0 }, gpu: D3D12_GPU_DESCRIPTOR_HANDLE { ptr: 0 }, step: 0 };
    pub fn at(&self, i: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu.ptr + i * self.step }
    }
}
/// So many places go to a line at once.
const CHUNK: u32 = 1024;
/// A heap that shaders see. Each line takes chunks of it, which come back when the graphics card is done with what reads them.
pub struct Seen {
    pub heap: ID3D12DescriptorHeap,
    kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    cpu: usize,
    gpu: u64,
    step: usize,
    free: Mutex<Vec<u32>>,
}
// SAFETY: who has a chunk is the only one to write there.
unsafe impl Send for Seen {}
unsafe impl Sync for Seen {}
impl Seen {
    pub unsafe fn new(device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE, size: u32) -> windows::core::Result<Self> {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: size, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default() };
        let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc)?;
        let (cpu, gpu) = (heap.GetCPUDescriptorHandleForHeapStart().ptr, heap.GetGPUDescriptorHandleForHeapStart().ptr);
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        Ok(Self { heap, kind, cpu, gpu, step, free: Mutex::new((0..size / CHUNK).rev().collect()) })
    }
    fn row(&self, at: u32) -> Row {
        let at = at as usize * self.step;
        Row { cpu: D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + at }, gpu: D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + at as u64 }, step: self.step }
    }
    pub fn give_back(&self, chunk: u32) {
        self.free.lock().unwrap_or_else(PoisonError::into_inner).push(chunk);
    }
    /// Copies descriptors from places of the processor into a row.
    pub unsafe fn fill(&self, device: &ID3D12Device, to: &Row, from: &[D3D12_CPU_DESCRIPTOR_HANDLE]) {
        if !from.is_empty() {
            device.CopyDescriptors(1, &to.cpu, Some(&(from.len() as u32)), from.len() as u32, from.as_ptr(), None, self.kind);
        }
    }
}
/// The chunks of one line
#[derive(Default)]
pub struct Chunks {
    pub all: Vec<u32>,
    used: u32,
}
impl Chunks {
    /// None: all chunks are in use
    pub fn take(&mut self, of: &Seen, count: usize) -> Option<Row> {
        let count = count as u32;
        if self.all.is_empty() || self.used + count > CHUNK {
            self.all.push(of.free.lock().unwrap_or_else(PoisonError::into_inner).pop()?);
            self.used = 0;
        }
        let row = of.row(self.all.last().unwrap() * CHUNK + self.used);
        self.used += count;
        Some(row)
    }
}

/// Rows of samplers. They are few, and stay as they are until the heap is full, which happens when filters are changed often.
pub struct Samplers {
    pub seen: Seen,
    next: u32,
    known: HashMap<u128, Row>,
    /// Another one with each heap
    pub number: u64,
}
const MOST_SAMPLERS: u32 = 2048;
impl Samplers {
    pub unsafe fn new(device: &ID3D12Device, number: u64) -> windows::core::Result<Self> {
        Ok(Self { seen: Seen::new(device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, MOST_SAMPLERS)?, next: 0, known: HashMap::new(), number })
    }
    /// None: the heap is full
    pub unsafe fn row(&mut self, device: &ID3D12Device, key: u128, from: &[D3D12_CPU_DESCRIPTOR_HANDLE]) -> Option<Row> {
        if let Some(row) = self.known.get(&key) {
            return Some(*row);
        }
        if self.next + from.len() as u32 > MOST_SAMPLERS {
            return None;
        }
        let row = self.seen.row(self.next);
        self.next += from.len() as u32;
        self.seen.fill(device, &row, from);
        self.known.insert(key, row);
        Some(row)
    }
}

/// For keys that are numbers of things: much quicker than what Rust takes by itself
#[derive(Default, Clone, Copy)]
pub struct Quick(u64);
impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(word));
        }
    }
    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    fn write_u32(&mut self, word: u32) {
        self.write_u64(word.into());
    }
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}
pub type QuickMap<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;
/// One number for a list of them. That two lists get the same one will not happen.
pub fn key_of(of: &[u64]) -> u128 {
    let (mut a, mut b) = (of.len() as u64, 0x243F_6A88_85A3_08D3);
    for word in of {
        a = (a ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        a ^= a >> 32;
        b = (b ^ word).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        b ^= b >> 29;
    }
    u128::from(a) << 64 | u128::from(b)
}
