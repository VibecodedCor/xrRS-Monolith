//! Objects of Direct3D 11: the functions of them that Rust calls, with their number in the object's table. Nobody outside of
//! this folder can call them.
//!
//! `oracle/gpu` compares numbers and arguments with the C headers of mingw-w64.

#![allow(non_snake_case)]

pub use crate::gpu::objects::*;
use crate::graphics::states::{Blend, DepthStencil, Rasterizer, Sampler};
use core::ffi::c_void;


#[rustfmt::skip]
objects! {
    pub(in crate::gpu::dx11),
    /// `ID3DUserDefinedAnnotation`
    Annotation {
        3 BeginEvent(name: *const u16);
        4 EndEvent();
        6 GetStatus();
    }
    /// `ID3D11Device1`
    Device1 {
        3 CreateBuffer(desc: *const BufferDesc, data: *const Contents, to: *mut Object);
        4 CreateTexture1D(desc: *const Texture1dDesc, data: *const Contents, to: *mut Object);
        5 CreateTexture2D(desc: *const Texture2dDesc, data: *const c_void, to: *mut Object);
        6 CreateTexture3D(desc: *const Texture3dDesc, data: *const Contents, to: *mut Object);
        7 CreateShaderResourceView(resource: Object, desc: *const ViewDesc, to: *mut Object);
        8 CreateUnorderedAccessView(resource: Object, desc: *const UnorderedViewDesc, to: *mut Object);
        9 CreateRenderTargetView(resource: Object, desc: *const c_void, to: *mut Object);
        10 CreateDepthStencilView(resource: Object, desc: *const c_void, to: *mut Object);
        11 CreateInputLayout(elements: *const c_void, count: u32, code: *const c_void, size: usize, to: *mut Object);
        12 CreateVertexShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        13 CreateGeometryShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        15 CreatePixelShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        16 CreateHullShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        17 CreateDomainShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        18 CreateComputeShader(code: *const c_void, size: usize, linkage: Object, to: *mut Object);
        20 CreateBlendState(desc: *const Blend, to: *mut Object);
        21 CreateDepthStencilState(desc: *const DepthStencil, to: *mut Object);
        22 CreateRasterizerState(desc: *const Rasterizer, to: *mut Object);
        23 CreateSamplerState(desc: *const Sampler, to: *mut Object);
        24 CreateQuery(desc: *const QueryDesc, to: *mut Object);
        27 CreateDeferredContext(flags: u32, to: *mut Object);
    }
    /// `ID3D11RasterizerState`. The answer of `GetDesc` means nothing here and below.
    RasterizerState {
        7 GetDesc(to: *mut Rasterizer);
    }
    /// `ID3D11DepthStencilState`
    DepthStencilState {
        7 GetDesc(to: *mut DepthStencil);
    }
    /// `ID3D11BlendState`
    BlendState {
        7 GetDesc(to: *mut Blend);
    }
    /// `ID3D11SamplerState`
    SamplerState {
        7 GetDesc(to: *mut Sampler);
    }
    /// `ID3D11Resource`: any picture or buffer
    Resource {
        7 GetType(to: *mut u32);
    }
    /// `ID3D11Buffer`
    Buffer {
        10 GetDesc(to: *mut BufferDesc);
    }
    /// `ID3D11Texture3D`
    Texture3d {
        10 GetDesc(to: *mut Texture3dDesc);
    }
    /// `ID3D11Texture2D`
    Texture2d {
        10 GetDesc(to: *mut Texture2dDesc);
    }
    /// `ID3D11RenderTargetView`
    TargetView {
        7 GetResource(to: *mut Object);
    }
}

/// What the objects are called when one is asked for another
pub mod id {
    pub use crate::gpu::objects::id::*;
    use super::Id;
    pub const DEVICE1: Id = [0xA04B_FB29, 0x43D6_08EF, 0xBDA9_9CA4, 0x86E6_CBBD];
    pub const CONTEXT1: Id = [0xBB2C_6FAA, 0x4082_B5FB, 0x8B38_6B8E, 0xE190_FA8C];
    pub const TEXTURE_2D: Id = [0x6F15_AAF2, 0x4E89_D208, 0x9548_B49A, 0x9C4F_D335];
    pub const ANNOTATION: Id = [0xB2DA_AD8B, 0x4DBF_03D4, 0xAB32_EB95, 0xABD0_634B];
}

/// `D3D11_QUERY_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QueryDesc {
    pub kind: u32,
    pub misc: u32,
}

/// `D3D11_BUFFER_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct BufferDesc {
    /// In bytes
    pub size: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
    pub stride: u32,
}

/// `D3D11_SUBRESOURCE_DATA` and `D3D11_MAPPED_SUBRESOURCE`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Contents {
    pub data: *const c_void,
    pub row: u32,
    pub slice: u32,
}

/// `D3D11_TEXTURE1D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture1dDesc {
    pub width: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_TEXTURE2D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture2dDesc {
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: u32,
    pub samples: [u32; 2],
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_TEXTURE3D_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Texture3dDesc {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub mips: u32,
    pub format: u32,
    pub usage: u32,
    pub bind: u32,
    pub cpu_access: u32,
    pub misc: u32,
}

/// `D3D11_SHADER_RESOURCE_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ViewDesc {
    pub format: u32,
    pub dimension: u32,
    /// Which part of it. For flat pictures and cubes: the first size and how many
    pub place: [u32; 4],
}

/// `D3D11_DEPTH_STENCIL_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct DepthViewDesc {
    pub format: u32,
    pub dimension: u32,
    pub flags: u32,
    pub place: [u32; 3],
}

/// `D3D11_UNORDERED_ACCESS_VIEW_DESC`
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct UnorderedViewDesc {
    pub format: u32,
    pub dimension: u32,
    /// Which part of it. For flat pictures: the size
    pub place: [u32; 3],
}
