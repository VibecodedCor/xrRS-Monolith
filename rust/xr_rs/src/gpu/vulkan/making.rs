//! Small things that many parts of the engine need of any object of the graphics card, and pictures of simple forms.

use super::card::{Card, Owned};
use super::card_pictures::{make, of_view};
use super::gpu::gpu;
use super::heaps::{self, Slot};
use super::objects::{Answer, Any, Device1, Object, SwapChain3};
use super::picture::{self, Form, Pixels};
use super::thing;
use crate::graphics::states::Sampler;
use crate::math::Vec4;
use core::ptr::null_mut;
use ash::vk;

/// One more needs it.
/// # Safety
/// It is a living object, as for all of these.
pub unsafe fn hold(object: Object) {
    Any(object).AddRef();
}
/// One fewer needs it. With the last one it goes.
/// # Safety
/// See [`hold`]
pub unsafe fn release(object: Object) {
    Any(object).Release();
}
/// For tools that show what the graphics card does
/// # Safety
/// See [`hold`]
pub unsafe fn tell_name(object: Object, name: &[u8]) {
    if let (Some(p), Some(names)) = (thing::picture(object), &gpu().names) {
        let name = std::ffi::CString::new(name.split(|&c| c == 0).next().unwrap_or_default()).unwrap_or_default();
        let _ = names.set_debug_utils_object_name(&vk::DebugUtilsObjectNameInfoEXT::default().object_handle(p.image).object_name(&name));
    }
}
/// The picture that the monitor shows next
/// # Safety
/// See [`hold`]
pub unsafe fn shown_next(_chain: SwapChain3) -> Option<Owned> {
    let picture = super::screen::calls::window_picture();
    if picture.is_null() {
        return None;
    }
    hold(picture);
    Some(Owned(picture))
}
/// The picture that is drawn to through this
/// # Safety
/// See [`hold`]
pub unsafe fn picture_of(target: Object) -> Owned {
    let picture = thing::view(target).map_or(null_mut(), |v| v.of.get());
    if !picture.is_null() {
        hold(picture);
    }
    Owned(picture)
}
/// How shaders see all of a picture
/// # Safety
/// See [`hold`]
pub unsafe fn seen(_device: Device1, picture: Object) -> Option<Owned> {
    let view = of_view(picture::seen(picture));
    (!view.is_null()).then_some(Owned(view))
}
/// A flat picture that shaders read. `mips`: how many sizes, 0 for all. `data`: of a picture with 4 bytes for each pixel and one size
/// # Safety
/// `data` has all pixels.
pub unsafe fn flat(_device: Device1, [width, height]: [u32; 2], mips: u32, format: u32, data: Option<&[u32]>) -> Result<Owned, Answer> {
    let data = data.map(|pixels| Pixels { data: pixels.as_ptr().cast(), row: width as usize * 4, slice: 0 });
    let mut to = null_mut();
    let answer = make(Form { size: [width, height, 1], mips, format, ..Form::FLAT }, data.as_slice(), &mut to);
    if answer < 0 { Err(answer) } else { Ok(Owned(to)) }
}
/// A row of pixels that shaders read, each of four numbers of half the size
/// # Safety
/// The device is there.
pub unsafe fn row_of_halves(_device: Device1, pixels: &[[u16; 4]], to: *mut Object) -> Answer {
    let form = Form { size: [pixels.len() as u32, 1, 1], is_row: true, format: 10, ..Form::FLAT }; // R16G16B16A16_FLOAT
    make(form, &[Pixels { data: pixels.as_ptr().cast(), row: size_of_val(pixels), slice: 0 }], &mut *to)
}

/// A picture with depth, whose slices are drawn to all at once
pub struct Deep {
    // In the order in which they go
    pub target: Owned,
    /// How shaders read it
    pub view: Owned,
    pub cells: Owned,
}
impl Deep {
    /// `format` of `DXGI_FORMAT`. It is empty. None if there is no memory for it.
    pub fn new(card: &Card, size: [u32; 3], format: u32) -> Option<Self> {
        // SAFETY: the graphics card is there.
        unsafe {
            let cells = Owned::make(|to| make(Form { size, is_deep: true, format, is_target: true, ..Form::FLAT }, &[], &mut *to))?;
            let view = seen(card.device, cells.0)?;
            let target = Owned(of_view(picture::target(cells.0)));
            card.clear(target.0, &Vec4::new(0.0, 0.0, 0.0, 0.0));
            Some(Self { target, view, cells })
        }
    }
}

/// The same one for the same wishes
pub unsafe fn sampler(d: &Sampler) -> Slot {
    let key = core::mem::transmute::<Sampler, [u32; 13]>(*d);
    heaps::sampler(key, || {
        let limits = &gpu().limits;
        // `D3D11_FILTER`: a bit for each of these
        let has = |bit: u32| d.filter & bit != 0;
        let is_sharp = has(0x40);
        let filter = |bit| if has(bit) || is_sharp { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
        let [u, v, w] = d.address.map(|a| match a {
            1 => vk::SamplerAddressMode::REPEAT,
            2 => vk::SamplerAddressMode::MIRRORED_REPEAT,
            4 => vk::SamplerAddressMode::CLAMP_TO_BORDER,
            5 if gpu().has.mirror_once => vk::SamplerAddressMode::MIRROR_CLAMP_TO_EDGE,
            _ => vk::SamplerAddressMode::CLAMP_TO_EDGE,
        });
        let (border, is_own) = match d.border {
            [0.0, 0.0, 0.0, 0.0] => (vk::BorderColor::FLOAT_TRANSPARENT_BLACK, false),
            [0.0, 0.0, 0.0, 1.0] => (vk::BorderColor::FLOAT_OPAQUE_BLACK, false),
            [1.0, 1.0, 1.0, 1.0] => (vk::BorderColor::FLOAT_OPAQUE_WHITE, false),
            _ if gpu().has.borders && d.address.contains(&4) => (vk::BorderColor::FLOAT_CUSTOM_EXT, true),
            [r, ..] => (if r > 0.5 { vk::BorderColor::FLOAT_OPAQUE_WHITE } else { vk::BorderColor::FLOAT_TRANSPARENT_BLACK }, false),
        };
        let mut own = vk::SamplerCustomBorderColorCreateInfoEXT::default().custom_border_color(vk::ClearColorValue { float32: d.border });
        let min_lod = d.min_lod.clamp(0.0, 1000.0);
        let mut info = vk::SamplerCreateInfo::default()
            .mag_filter(filter(4))
            .min_filter(filter(16))
            .mipmap_mode(if has(1) || is_sharp { vk::SamplerMipmapMode::LINEAR } else { vk::SamplerMipmapMode::NEAREST })
            .address_mode_u(u)
            .address_mode_v(v)
            .address_mode_w(w)
            .mip_lod_bias(d.mip_bias.clamp(-limits.max_sampler_lod_bias, limits.max_sampler_lod_bias))
            .anisotropy_enable(is_sharp)
            .max_anisotropy((d.max_anisotropy as f32).clamp(1.0, limits.max_sampler_anisotropy))
            .compare_enable(has(0x80))
            .compare_op(super::pipelines::comparison(d.comparison))
            .min_lod(min_lod)
            .max_lod(d.max_lod.clamp(min_lod, 1000.0))
            .border_color(border);
        if is_own {
            info = info.push_next(&mut own);
        }
        gpu().device.create_sampler(&info, None).expect("room for samplers")
    })
}
const _: () = assert!(size_of::<Sampler>() == 13 * 4);
