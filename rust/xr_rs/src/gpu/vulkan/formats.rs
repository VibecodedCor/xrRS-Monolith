//! What Vulkan calls the formats of pixels that the engine names by their `DXGI_FORMAT`.

use ash::vk;
use vk::Format as F;

/// Whole depths of 24 bits are not on every graphics card: `has_24` says it.
pub fn of(format: u32, has_24: bool) -> F {
    match format {
        1 | 2 => F::R32G32B32A32_SFLOAT,
        3 => F::R32G32B32A32_UINT,
        4 => F::R32G32B32A32_SINT,
        5 | 6 => F::R32G32B32_SFLOAT,
        7 => F::R32G32B32_UINT,
        8 => F::R32G32B32_SINT,
        9 | 10 => F::R16G16B16A16_SFLOAT,
        11 => F::R16G16B16A16_UNORM,
        12 => F::R16G16B16A16_UINT,
        13 => F::R16G16B16A16_SNORM,
        14 => F::R16G16B16A16_SINT,
        15 | 16 => F::R32G32_SFLOAT,
        17 => F::R32G32_UINT,
        18 => F::R32G32_SINT,
        19..=22 => F::D32_SFLOAT_S8_UINT,
        23 | 24 => F::A2B10G10R10_UNORM_PACK32,
        25 => F::A2B10G10R10_UINT_PACK32,
        26 => F::B10G11R11_UFLOAT_PACK32,
        27 | 28 => F::R8G8B8A8_UNORM,
        29 => F::R8G8B8A8_SRGB,
        30 => F::R8G8B8A8_UINT,
        31 => F::R8G8B8A8_SNORM,
        32 => F::R8G8B8A8_SINT,
        33 | 34 => F::R16G16_SFLOAT,
        35 => F::R16G16_UNORM,
        36 => F::R16G16_UINT,
        37 => F::R16G16_SNORM,
        38 => F::R16G16_SINT,
        39 | 40 => F::D32_SFLOAT,
        41 => F::R32_SFLOAT,
        42 => F::R32_UINT,
        43 => F::R32_SINT,
        44..=47 if has_24 => F::D24_UNORM_S8_UINT,
        44..=47 => F::D32_SFLOAT_S8_UINT,
        48 | 49 => F::R8G8_UNORM,
        50 => F::R8G8_UINT,
        51 => F::R8G8_SNORM,
        52 => F::R8G8_SINT,
        53 | 55 => F::D16_UNORM,
        54 => F::R16_SFLOAT,
        56 => F::R16_UNORM,
        57 => F::R16_UINT,
        58 => F::R16_SNORM,
        59 => F::R16_SINT,
        60 | 61 | 65 => F::R8_UNORM,
        62 => F::R8_UINT,
        63 => F::R8_SNORM,
        64 => F::R8_SINT,
        67 => F::E5B9G9R9_UFLOAT_PACK32,
        70 | 71 => F::BC1_RGBA_UNORM_BLOCK,
        72 => F::BC1_RGBA_SRGB_BLOCK,
        73 | 74 => F::BC2_UNORM_BLOCK,
        75 => F::BC2_SRGB_BLOCK,
        76 | 77 => F::BC3_UNORM_BLOCK,
        78 => F::BC3_SRGB_BLOCK,
        79 | 80 => F::BC4_UNORM_BLOCK,
        81 => F::BC4_SNORM_BLOCK,
        82 | 83 => F::BC5_UNORM_BLOCK,
        84 => F::BC5_SNORM_BLOCK,
        85 => F::R5G6B5_UNORM_PACK16,
        86 => F::A1R5G5B5_UNORM_PACK16,
        87 | 88 | 90 | 92 => F::B8G8R8A8_UNORM,
        91 | 93 => F::B8G8R8A8_SRGB,
        94 | 95 => F::BC6H_UFLOAT_BLOCK,
        96 => F::BC6H_SFLOAT_BLOCK,
        97 | 98 => F::BC7_UNORM_BLOCK,
        99 => F::BC7_SRGB_BLOCK,
        115 => F::A4R4G4B4_UNORM_PACK16,
        _ => F::UNDEFINED,
    }
}
/// Pixels are in blocks of so many a side, each of so many bytes.
pub fn block(format: u32) -> (u32, u32) {
    match format {
        70..=72 | 79..=81 => (4, 8),
        73..=78 | 82..=84 | 94..=99 => (4, 16),
        67 => (1, 4),
        _ => (1, super::card_memory::pixel_bytes(format)),
    }
}
pub fn has_stencil(format: F) -> bool {
    matches!(format, F::D24_UNORM_S8_UINT | F::D32_SFLOAT_S8_UINT)
}
/// What is in a picture of it: colours, or depth and maybe a stencil
pub fn aspect(format: F) -> vk::ImageAspectFlags {
    match format {
        F::D16_UNORM | F::D32_SFLOAT => vk::ImageAspectFlags::DEPTH,
        f if has_stencil(f) => vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
        _ => vk::ImageAspectFlags::COLOR,
    }
}
/// Which part of a pixel shaders see as red, green, blue and alpha
pub fn parts(format: u32) -> vk::ComponentMapping {
    use vk::ComponentSwizzle as S;
    let [r, g, b, a] = match format {
        65 => [S::ZERO, S::ZERO, S::ZERO, S::R],
        88 | 92 | 93 => [S::IDENTITY, S::IDENTITY, S::IDENTITY, S::ONE],
        _ => [S::IDENTITY; 4],
    };
    vk::ComponentMapping { r, g, b, a }
}
/// Of something in a vertex: 1 if it is whole numbers, 2 if they have a sign, 0 if not
pub fn whole(format: u32) -> u64 {
    match format {
        3 | 7 | 12 | 17 | 25 | 30 | 36 | 42 | 50 | 57 | 62 => 1,
        4 | 8 | 14 | 18 | 32 | 38 | 43 | 52 | 59 | 64 => 2,
        _ => 0,
    }
}
