//! What is needed to make a shader and to feed it: which variant of the shaders for solid things a
//! material gets, what the constants and pictures of a shader are, and how vertices and pictures lie in
//! memory. Ported from `uber_deffer.cpp`, `dx10r_constants.cpp` (both gone, [`super::blenders`] and
//! [`super::constant_table`] ask now), `dx10BufferUtils.cpp` and `dx10TextureUtils.cpp`. The values of the constants are in [`super::values`].

use core::ffi::{c_char, CStr};

// ---- Names -----------------------------------------------------------------------------------------------

/// What a material has and what the settings ask for, a bit each
#[derive(Clone, Copy)]
pub(crate) struct Has(pub u32);
impl Has {
    /// Light of the level in a picture
    pub const LIGHT_MAP: u32 = 1;
    /// A picture of its bumps
    pub const BUMP: u32 = 2;
    /// Drawn close by
    pub const NEAR: u32 = 4;
    /// Holes
    pub const HOLES: u32 = 8;
    /// Fine detail: in colour, and as bumps
    pub const DETAIL: u32 = 0x10;
    pub const DETAIL_BUMP: u32 = 0x20;
    /// The bumps of the detail have a picture
    pub const DETAIL_BUMP_PICTURE: u32 = 0x40;
    pub const STEEP: u32 = 0x80;
    /// The graphics card makes more triangles: rounds things off, and moves them by the bumps
    pub const TESSELLATION: u32 = 0x100;
    pub const ROUND: u32 = 0x200;
    pub const HEIGHT: u32 = 0x400;
    /// For shadows, not for the picture
    pub const SHADOW: u32 = 0x800;

    fn any(self, bits: u32) -> bool {
        self.0 & bits != 0
    }
}
/// A name with a 0 after it
type Name = [u8; 256];
pub(crate) struct Names {
    vertex: Name,
    pixel: Name,
    hull: Name,
    domain: Name,
    /// Which of `OPTIONS` to compile with, a bit each. Not 0 only with tessellation.
    options: u32,
    tessellation: bool,
}
impl Default for Names {
    fn default() -> Names {
        Names { vertex: [0; 256], pixel: [0; 256], hull: [0; 256], domain: [0; 256], options: 0, tessellation: false }
    }
}
impl Names {
    fn text(name: &Name) -> &CStr {
        CStr::from_bytes_until_nul(name).unwrap_or_default()
    }
    pub fn vertex(&self) -> &CStr {
        Names::text(&self.vertex)
    }
    pub fn pixel(&self) -> &CStr {
        Names::text(&self.pixel)
    }
    pub fn hull(&self) -> &CStr {
        Names::text(&self.hull)
    }
    pub fn domain(&self) -> &CStr {
        Names::text(&self.domain)
    }
    pub fn options(&self) -> u32 {
        self.options
    }
    pub fn more_triangles(&self) -> bool {
        self.tessellation
    }
}
/// In the order in which they are added
pub(super) const OPTIONS: [(u32, &CStr); 5] = [
    (Has::ROUND, c"TESS_PN"),
    (Has::HEIGHT, c"TESS_HM"),
    (Has::LIGHT_MAP, c"USE_LM_HEMI"),
    (Has::DETAIL, c"USE_TDETAIL"),
    (Has::DETAIL_BUMP, c"USE_TDETAIL_BUMP"),
];

/// Puts a name together. What does not fit is left out.
fn put(to: &mut Name, parts: &[&[u8]]) {
    let mut at = 0;
    for p in parts {
        let n = p.len().min(to.len() - 1 - at);
        to[at..at + n].copy_from_slice(&p[..n]);
        at += n;
    }
    to[at..].fill(0);
}
/// `uber_deffer` and `uber_shadow`
pub(crate) fn names(has: Has, vertex: &[u8], pixel: &[u8]) -> Names {
    let mut out = Names::default();
    let bump = has.any(Has::BUMP);
    let pick = |bits: u32, name: &'static str| if has.any(bits) { name.as_bytes() } else { b"" };
    out.tessellation = bump && has.any(Has::NEAR) && has.any(Has::TESSELLATION);
    if out.tessellation {
        let mut options = [""; 5];
        for (i, &(bit, _)) in OPTIONS.iter().enumerate() {
            if has.any(bit) {
                options[i] = ["TESS_PN,", "TESS_HM,", "USE_LM_HEMI,", "USE_TDETAIL,", "USE_TDETAIL_BUMP,"][i];
            }
            out.options |= u32::from(has.any(bit)) << i;
        }
        let [a, b, c, d, e] = options.map(str::as_bytes);
        put(&mut out.vertex, &[b"deffer_", vertex, b"_bump(", a, b, c, d, e, b")"]);
        if !has.any(Has::SHADOW) {
            put(&mut out.pixel, &[b"deffer_", pixel, pick(Has::HOLES, "_aref"), b"_bump(", a, b, c, d, e, b")"]);
        }
        put(&mut out.hull, &[b"DX11\\tess(", a, b, c, d, e, b")"]);
        put(&mut out.domain, &[b"DX11\\tess", pick(Has::SHADOW, "_shadow"), b"(", a, b, c, d, e, b")"]);
        return out;
    }
    let near = has.any(Has::NEAR);
    let light = pick(Has::LIGHT_MAP, "_lmh");
    let holes = pick(Has::HOLES, "_aref");
    let detail = near && has.any(Has::DETAIL | Has::DETAIL_BUMP);
    let detail_name: &[u8] = if detail { b"_d" } else { b"" };
    if !bump {
        put(&mut out.vertex, &[b"deffer_", vertex, light, b"_flat", detail_name]);
        put(&mut out.pixel, &[b"deffer_", pixel, light, holes, b"_flat", detail_name]);
        return out;
    }
    let bumps: &[u8] = if near && has.any(Has::STEEP) { b"_steep" } else { b"_bump" };
    let detail_pixel = if detail && has.any(Has::DETAIL_BUMP_PICTURE) { b"_db" } else { detail_name };
    let end: &[u8] = if near { b"-hq" } else { b"" };
    put(&mut out.vertex, &[b"deffer_", vertex, light, b"_bump", detail_name, end]);
    put(&mut out.pixel, &[b"deffer_", pixel, light, holes, bumps, detail_pixel, end]);
    out
}

// ---- Constants and pictures of a shader ---------------------------------------------------------------------

const NO_NUMBER: u16 = u16::MAX;

/// `parseConstants`: from the numbers of Direct3D for what a constant is, its `R_constant::type` and `R_constant_load::cls`.
/// `None` for those to leave out.
pub(crate) fn constant_kind(kind: u32, class: u32, columns: u32, rows: u32) -> Option<(u16, u16)> {
    // D3D_SVT_
    let kind = match kind {
        3 => 0,  // float: RC_float
        2 => 1,  // int: RC_int
        1 => 2,  // bool: RC_bool
        19 => 3, // unsigned: RC_uint
        _ => NO_NUMBER,
    };
    // D3D_SVC_
    let class = match (class, columns, rows) {
        (0, ..) => 0,    // scalar: RC_1x1
        (1, 4, _) => 1,  // RC_1x4
        (1, 3, _) => 2,  // RC_1x3
        (1, 2, _) => 3,  // RC_1x2
        (2, 4, 2) => 4,  // matrix in rows: RC_2x4
        (2, 4, 3) => 5,  // RC_3x4
        (2, 4, 4) => 6,  // RC_4x4
        (1..=3 | 5, ..) => NO_NUMBER,
        _ => return None,
    };
    Some((kind, class))
}
/// `parseResources`: `RC_` number and place of a picture, a sampler or a buffer to write to. `None` for others.
pub(crate) fn resource_kind(kind: u32, stage: u32, place: u32) -> Option<(u16, u16)> {
    // D3D_SIT_
    let kind = match kind {
        2 => 100, // RC_dx10texture
        3 => 99,  // RC_sampler
        4 => 101, // RC_dx11UAV
        _ => return None,
    };
    // RC_dest_pixel and so on, with the first place of each: CTexture::rstPixel and so on
    const STAGES: [(u32, u32); 6] = [(1, 0), (2, 257), (8, 513), (0x10, 769), (0x20, 1025), (0x40, 1281)];
    let place = STAGES.iter().find(|s| stage & s.0 != 0).map_or(NO_NUMBER, |s| place.wrapping_add(s.1) as u16);
    Some((kind, place))
}

// ---- Vertices and pictures ----------------------------------------------------------------------------------

/// `D3DVERTEXELEMENT9`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Element9 {
    stream: u16,
    offset: u16,
    kind: u8,
    method: u8,
    usage: u8,
    usage_index: u8,
}
impl Element9 {
    /// `kind`: of `D3DDECLTYPE`, `usage`: of `D3DDECLUSAGE`
    pub(crate) const fn new(offset: u16, kind: u8, usage: u8, usage_index: u8) -> Self {
        Element9 { stream: 0, offset, kind, method: 0, usage, usage_index }
    }
    /// `D3DDECL_END`
    pub(crate) const END: Self = Self { stream: 0xFF, offset: 0, kind: 17, method: 0, usage: 0, usage_index: 0 };
    /// All of it
    pub(crate) fn number(&self) -> u64 {
        let [offset, kind, method, usage, index]: [u64; 5] = [self.offset.into(), self.kind.into(), self.method.into(), self.usage.into(), self.usage_index.into()];
        u64::from(self.stream) | offset << 16 | kind << 32 | method << 40 | usage << 48 | index << 56
    }
    #[cfg(test)]
    pub(crate) fn parts(&self) -> (u16, u8, u8, u8) {
        (self.offset, self.kind, self.usage, self.usage_index)
    }
    /// `D3DDECL_END`
    pub(crate) fn is_end(&self) -> bool {
        self.stream == 0xFF
    }
    pub(crate) fn size(&self) -> u32 {
        // D3DDECLTYPE_
        const SIZES: [u8; 17] = [4, 8, 12, 16, 4, 4, 4, 8, 4, 4, 8, 4, 8, 4, 4, 4, 8];
        SIZES.get(self.kind as usize).map_or(0, |&n| n.into())
    }
    /// `D3DXGetDeclVertexSize`: bytes from one vertex to the next in a buffer
    pub(crate) fn size_together(format: &[Self], stream: u16) -> u32 {
        format.iter().take_while(|e| !e.is_end()).filter(|e| e.stream == stream).map(|e| e.offset as u32 + e.size()).max().unwrap_or(0)
    }
}
/// `D3D11_INPUT_ELEMENT_DESC`
#[repr(C)]
pub struct Element11 {
    name: *const c_char,
    index: u32,
    format: u32,
    slot: u32,
    offset: u32,
    per_instance: u32,
    step: u32,
}
/// `ConvertSemantic`, by the number of DirectX 9
fn semantic(usage: u8) -> *const c_char {
    const NAMES: [Option<&CStr>; 11] = [
        Some(c"POSITION"),
        Some(c"BLENDWEIGHT"),
        Some(c"BLENDINDICES"),
        Some(c"NORMAL"),
        Some(c"PSIZE"),
        Some(c"TEXCOORD"),
        Some(c"TANGENT"),
        Some(c"BINORMAL"),
        None,
        Some(c"POSITIONT"),
        Some(c"COLOR"),
    ];
    NAMES.get(usage as usize).copied().flatten().map_or(core::ptr::null(), CStr::as_ptr)
}
/// `ConvertVertexFormat`: `DXGI_FORMAT_`, 0 for those there are not
fn vertex_format(kind: u8) -> u32 {
    const FORMATS: [u8; 17] = [41, 16, 6, 2, 28, 30, 38, 14, 28, 37, 13, 35, 11, 0, 0, 34, 10];
    FORMATS.get(kind as usize).map_or(0, |&f| f.into())
}
fn element(e: &Element9) -> Element11 {
    Element11 {
        name: semantic(e.usage),
        index: e.usage_index.into(),
        format: vertex_format(e.kind),
        slot: e.stream.into(),
        offset: e.offset.into(),
        per_instance: 0,
        step: 0,
    }
}
/// `ConvertTextureFormat`: from `D3DFMT_` to `DXGI_FORMAT_`, 0 for those there are not
pub fn picture_format(format: u32) -> u32 {
    match format {
        21 | 23 | 32 => 28, // A8R8G8B8, R5G6B5 and A8B8G8R8: R8G8B8A8_UNORM
        34 => 35,           // G16R16
        36 => 11,           // A16B16G16R16
        50 => 61,           // L8: R8_UNORM
        60 => 51,           // V8U8: R8G8_SNORM
        63 => 31,           // Q8W8V8U8: R8G8B8A8_SNORM
        64 => 26,           // V16U16, but R11G11B10_FLOAT: smaller for HDR
        77 => 44,           // D24X8: R24G8_TYPELESS
        82 => 39,           // D32F_LOCKABLE: R32_TYPELESS
        111 => 54,          // R16F
        112 => 34,          // G16R16F
        113 => 10,          // A16B16G16R16F
        114 => 41,          // R32F
        116 => 2,           // A32B32G32R32F
        35 => 24,           // A2R10G10B10: R10G10B10A2_UNORM
        _ => 0,
    }
}

// ---- C interface, only for rigs: xr_rs_buffers.h of oracle/common/last_layers.sh ----

/// # Safety
/// Both lists must have `count`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_shader_vertices(from: *const Element9, count: u32, to: *mut Element11) {
    for i in 0..count as usize {
        to.add(i).write(element(&*from.add(i)));
    }
}
