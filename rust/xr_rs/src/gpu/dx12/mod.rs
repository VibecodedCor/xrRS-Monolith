//! Direct3D 12, and what Direct3D 11 needs to share pictures with it: the functions that Rust calls, with their number in the
//! object's table, and the structs. `rust/rt_probe/check` compares them with the headers of Microsoft and mingw-w64.
#![allow(non_snake_case, clippy::missing_safety_doc, clippy::too_many_arguments)]

use core::ffi::c_void;

pub type Raw = *mut c_void;
pub type Answer = i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Id(pub u32, pub u16, pub u16, pub [u8; 8]);

/// # Safety
/// `object` must be a living COM object with that many functions.
pub unsafe fn function(object: Raw, number: usize) -> *const c_void {
    *(*object.cast::<*const *const c_void>()).add(number)
}

/// Kind of object: number and name of each function, with its arguments and answer as in the header.
/// The names of the tables in the headers stand first, for `check/make.py`.
macro_rules! objects {
    ($($object:ident $table:literal { $($number:literal $name:ident($($arg:ident: $kind:ty),*) $(-> $answer:ty)?;)* })*) => {$(
        #[repr(transparent)]
        #[derive(Clone, Copy)]
        pub struct $object(pub Raw);
        #[allow(dead_code)]
        impl $object {
            pub const NONE: Self = Self(core::ptr::null_mut());
            pub unsafe fn QueryInterface(self, id: &Id, to: *mut Raw) -> Answer {
                let call: unsafe extern "system" fn(Raw, *const Id, *mut Raw) -> Answer = core::mem::transmute(function(self.0, 0));
                call(self.0, id, to)
            }
            pub unsafe fn Release(self) {
                if !self.0.is_null() {
                    let call: unsafe extern "system" fn(Raw) -> u32 = core::mem::transmute(function(self.0, 2));
                    call(self.0);
                }
            }
            $(pub unsafe fn $name(self, $($arg: $kind),*) $(-> $answer)? {
                let call: unsafe extern "system" fn(Raw, $($kind),*) $(-> $answer)? = core::mem::transmute(function(self.0, $number));
                call(self.0, $($arg),*)
            })*
        }
    )*};
}

#[rustfmt::skip]
objects! {
    SharedPicture "IDXGIResource1" {
        13 CreateSharedHandle(security: *const c_void, access: u32, name: *const u16, to: *mut Raw) -> Answer;
    }
    Device11 "ID3D11Device5" {
        5 CreateTexture2D(desc: *const TextureDesc11, data: *const Data11, to: *mut Raw) -> Answer;
        67 OpenSharedFence(handle: Raw, id: *const Id, to: *mut Raw) -> Answer;
    }
    Context11 "ID3D11DeviceContext4" {
        47 CopyResource(to: Raw, from: Raw);
        111 Flush();
        147 Signal(fence: Raw, value: u64) -> Answer;
        148 Wait(fence: Raw, value: u64) -> Answer;
    }
    Device12 "ID3D12Device5" {
        8 CreateCommandQueue(desc: *const QueueDesc12, id: *const Id, to: *mut Raw) -> Answer;
        9 CreateCommandAllocator(kind: u32, id: *const Id, to: *mut Raw) -> Answer;
        11 CreateComputePipelineState(desc: *const ComputeDesc12, id: *const Id, to: *mut Raw) -> Answer;
        12 CreateCommandList(mask: u32, kind: u32, memory: Raw, pipeline: Raw, id: *const Id, to: *mut Raw) -> Answer;
        13 CheckFeatureSupport(feature: u32, data: *mut c_void, size: u32) -> Answer;
        14 CreateDescriptorHeap(desc: *const HeapDesc12, id: *const Id, to: *mut Raw) -> Answer;
        15 GetDescriptorHandleIncrementSize(kind: u32) -> u32;
        16 CreateRootSignature(mask: u32, code: *const c_void, size: usize, id: *const Id, to: *mut Raw) -> Answer;
        18 CreateShaderResourceView(of: Raw, desc: *const c_void, to: usize);
        19 CreateUnorderedAccessView(of: Raw, counter: Raw, desc: *const c_void, to: usize);
        25 GetResourceAllocationInfo(to: *mut Room12, mask: u32, count: u32, of: *const ResourceDesc12) -> *mut Room12;
        27 CreateCommittedResource(heap: *const HeapKind12, flags: u32, desc: *const ResourceDesc12, state: u32, clear: *const c_void, id: *const Id, to: *mut Raw) -> Answer;
        28 CreateHeap(desc: *const MemoryDesc12, id: *const Id, to: *mut Raw) -> Answer;
        29 CreatePlacedResource(memory: Raw, offset: u64, desc: *const ResourceDesc12, state: u32, clear: *const c_void, id: *const Id, to: *mut Raw) -> Answer;
        31 CreateSharedHandle(object: Raw, security: *const c_void, access: u32, name: *const u16, to: *mut Raw) -> Answer;
        32 OpenSharedHandle(handle: Raw, id: *const Id, to: *mut Raw) -> Answer;
        36 CreateFence(value: u64, flags: u32, id: *const Id, to: *mut Raw) -> Answer;
        37 GetDeviceRemovedReason() -> Answer;
        39 CreateQueryHeap(desc: *const QueryDesc12, id: *const Id, to: *mut Raw) -> Answer;
        63 GetRaytracingAccelerationStructurePrebuildInfo(of: *const TreeInputs12, to: *mut TreeSizes12);
    }
    Queue12 "ID3D12CommandQueue" {
        10 ExecuteCommandLists(count: u32, lists: *const Raw);
        14 Signal(fence: Raw, value: u64) -> Answer;
        15 Wait(fence: Raw, value: u64) -> Answer;
        16 GetTimestampFrequency(to: *mut u64) -> Answer;
    }
    Allocator12 "ID3D12CommandAllocator" {
        8 Reset() -> Answer;
    }
    Fence12 "ID3D12Fence" {
        8 GetCompletedValue() -> u64;
        9 SetEventOnCompletion(value: u64, event: Raw) -> Answer;
    }
    Resource12 "ID3D12Resource" {
        8 Map(part: u32, read: *const c_void, to: *mut Raw) -> Answer;
        9 Unmap(part: u32, written: *const c_void);
        11 GetGPUVirtualAddress() -> u64;
    }
    // The answer of these two is a struct, which the caller makes room for.
    Heap12 "ID3D12DescriptorHeap" {
        9 GetCPUDescriptorHandleForHeapStart(to: *mut usize) -> *mut usize;
        10 GetGPUDescriptorHandleForHeapStart(to: *mut u64) -> *mut u64;
    }
    List12 "ID3D12GraphicsCommandList4" {
        9 Close() -> Answer;
        10 Reset(memory: Raw, pipeline: Raw) -> Answer;
        14 Dispatch(x: u32, y: u32, z: u32);
        15 CopyBufferRegion(to: Raw, to_offset: u64, from: Raw, from_offset: u64, size: u64);
        16 CopyTextureRegion(to: *const Copy12, x: u32, y: u32, z: u32, from: *const Copy12, area: *const c_void);
        25 SetPipelineState(pipeline: Raw);
        26 ResourceBarrier(count: u32, barriers: *const Barrier12);
        28 SetDescriptorHeaps(count: u32, heaps: *const Raw);
        29 SetComputeRootSignature(signature: Raw);
        31 SetComputeRootDescriptorTable(at: u32, table: u64);
        35 SetComputeRoot32BitConstants(at: u32, count: u32, data: *const c_void, offset: u32);
        37 SetComputeRootConstantBufferView(at: u32, address: u64);
        39 SetComputeRootShaderResourceView(at: u32, address: u64);
        41 SetComputeRootUnorderedAccessView(at: u32, address: u64);
        53 EndQuery(heap: Raw, kind: u32, index: u32);
        54 ResolveQueryData(heap: Raw, kind: u32, first: u32, count: u32, to: Raw, offset: u64);
        72 BuildRaytracingAccelerationStructure(desc: *const TreeDesc12, count: u32, after: *const c_void);
    }
}

pub mod id {
    use super::Id;
    pub const RESOURCE1: Id = Id(0x30961379, 0x4609, 0x4a41, [0x99, 0x8e, 0x54, 0xfe, 0x56, 0x7e, 0xe0, 0xc1]);
    pub const DEVICE11_5: Id = Id(0x8ffde202, 0xa0e7, 0x45df, [0x9e, 0x01, 0xe8, 0x37, 0x80, 0x1b, 0x5e, 0xa0]);
    pub const CONTEXT11_4: Id = Id(0x917600da, 0xf58c, 0x4c33, [0x98, 0xd8, 0x3e, 0x15, 0xb3, 0x90, 0xfa, 0x24]);
    pub const FENCE11: Id = Id(0xaffde9d1, 0x1df7, 0x4bb7, [0x8a, 0x34, 0x0f, 0x46, 0x25, 0x1d, 0xab, 0x80]);
    pub const DEVICE12_5: Id = Id(0x8b4f173b, 0x2fea, 0x4b80, [0x8f, 0x58, 0x43, 0x07, 0x19, 0x1a, 0xb9, 0x5d]);
    pub const QUEUE12: Id = Id(0x0ec870a6, 0x5d7e, 0x4c22, [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed]);
    pub const ALLOCATOR12: Id = Id(0x6102dee4, 0xaf59, 0x4b09, [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24]);
    pub const LIST12_4: Id = Id(0x8754318e, 0xd3a9, 0x4541, [0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc, 0x48, 0x74]);
    pub const FENCE12: Id = Id(0x0a753dcf, 0xc4d8, 0x4b91, [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76]);
    pub const RESOURCE12: Id = Id(0x696442be, 0xa72e, 0x4059, [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad]);
    pub const MEMORY12: Id = Id(0x6b3b2502, 0x6e51, 0x45b3, [0x90, 0xee, 0x98, 0x84, 0x26, 0x5e, 0x8d, 0xf3]);
    pub const ROOT12: Id = Id(0xc54a6b66, 0x72df, 0x4ee8, [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14]);
    pub const PIPELINE12: Id = Id(0x765a30f3, 0xf624, 0x4c6f, [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45]);
    pub const HEAP12: Id = Id(0x8efb471d, 0x616c, 0x4f49, [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51]);
    pub const QUERIES12: Id = Id(0x0d9658ae, 0xed45, 0x469e, [0xa6, 0x1d, 0x97, 0x0e, 0xc5, 0x83, 0xca, 0xb4]);
}

macro_rules! structs {
    ($($name:ident $like:literal { $($field:ident: $kind:ty),* $(,)? })*) => {
        $(#[repr(C)] #[derive(Clone, Copy)] pub struct $name { $(pub $field: $kind),* })*
        /// Name in the header, size, and the place of each field: for `rt_probe --layouts`
        pub fn layouts() -> Vec<(&'static str, usize, Vec<usize>)> {
            vec![$(($like, size_of::<$name>(), vec![$(core::mem::offset_of!($name, $field)),*])),*]
        }
    };
}
#[rustfmt::skip]
structs! {
    Data11 "D3D11_SUBRESOURCE_DATA" { data: *const c_void, row: u32, slice: u32 }
    TextureDesc11 "D3D11_TEXTURE2D_DESC" { width: u32, height: u32, mips: u32, slices: u32, format: u32, samples: [u32; 2], usage: u32, bind: u32, cpu: u32, misc: u32 }
    QueueDesc12 "D3D12_COMMAND_QUEUE_DESC" { kind: u32, priority: i32, flags: u32, mask: u32 }
    ComputeDesc12 "D3D12_COMPUTE_PIPELINE_STATE_DESC" { root: Raw, code: *const c_void, code_size: usize, mask: u32, cached: *const c_void, cached_size: usize, flags: u32 }
    HeapDesc12 "D3D12_DESCRIPTOR_HEAP_DESC" { kind: u32, count: u32, flags: u32, mask: u32 }
    HeapKind12 "D3D12_HEAP_PROPERTIES" { kind: u32, page: u32, pool: u32, made: u32, seen: u32 }
    ResourceDesc12 "D3D12_RESOURCE_DESC" { dimension: u32, alignment: u64, width: u64, height: u32, depth: u16, mips: u16, format: u32, samples: [u32; 2], layout: u32, flags: u32 }
    Room12 "D3D12_RESOURCE_ALLOCATION_INFO" { size: u64, alignment: u64 }
    MemoryDesc12 "D3D12_HEAP_DESC" { size: u64, heap: HeapKind12, alignment: u64, flags: u32 }
    // `of_rows`: 1 for rows in a buffer; 0 for a size of a picture, whose number is in `offset`
    Copy12 "D3D12_TEXTURE_COPY_LOCATION" { resource: Raw, of_rows: u32, offset: u64, format: u32, width: u32, height: u32, depth: u32, row: u32 }
    QueryDesc12 "D3D12_QUERY_HEAP_DESC" { kind: u32, count: u32, mask: u32 }
    Barrier12 "D3D12_RESOURCE_BARRIER" { kind: u32, flags: u32, resource: Raw, part: u32, before: u32, after: u32 }
    Triangles12 "D3D12_RAYTRACING_GEOMETRY_DESC" { kind: u32, flags: u32, transform: u64, index_format: u32, vertex_format: u32, index_count: u32, vertex_count: u32, indices: u64, vertices: u64, stride: u64 }
    TreeInputs12 "D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS" { kind: u32, flags: u32, count: u32, layout: u32, of: u64 }
    TreeDesc12 "D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC" { to: u64, inputs: TreeInputs12, from: u64, scratch: u64 }
    TreeSizes12 "D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO" { result: u64, scratch: u64, update: u64 }
    Thing12 "D3D12_RAYTRACING_INSTANCE_DESC" { transform: [f32; 12], id_and_mask: u32, hit_and_flags: u32, tree: u64 }
}

#[cfg(windows)]
#[link(name = "kernel32")]
#[allow(clashing_extern_declarations)] // each part of the engine has its own
extern "system-unwind" {
    pub fn LoadLibraryA(name: *const u8) -> Raw;
    pub fn GetProcAddress(library: Raw, name: *const u8) -> *mut c_void;
    pub fn CreateEventA(security: *const c_void, manual: i32, set: i32, name: *const u8) -> Raw;
    pub fn WaitForSingleObject(handle: Raw, milliseconds: u32) -> u32;
    pub fn CloseHandle(handle: Raw) -> i32;
}
/// There is no Direct3D elsewhere. These are only there so that all the rest can be checked too.
#[cfg(not(windows))]
mod elsewhere {
    use super::*;
    pub unsafe fn LoadLibraryA(_: *const u8) -> Raw {
        core::ptr::null_mut()
    }
    pub unsafe fn GetProcAddress(_: Raw, _: *const u8) -> *const c_void {
        core::ptr::null()
    }
    pub unsafe fn CreateEventA(_: *const c_void, _: i32, _: i32, _: *const u8) -> Raw {
        core::ptr::null_mut()
    }
    pub unsafe fn WaitForSingleObject(_: Raw, _: u32) -> u32 {
        0
    }
    pub unsafe fn CloseHandle(_: Raw) -> i32 {
        0
    }
}
#[cfg(not(windows))]
pub use elsewhere::*;
