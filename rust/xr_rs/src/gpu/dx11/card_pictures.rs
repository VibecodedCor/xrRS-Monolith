//! Pictures on the graphics card: those the engine draws into (render targets), how shaders see a picture, and pictures
//! that the engine fills itself: films, animated pictures, noise.
//!
//! X-Ray had this in `dx10SH_RT.cpp`, `dx10SH_Texture.cpp`, `gifPlayer.cpp`, `r4_rendertarget.cpp` and `dx103DFluidRenderer.cpp`.

use super::context::Object;
use super::objects::{Answer, Contents, DepthViewDesc, Device1, Texture2dDesc, Texture3dDesc, UnorderedViewDesc, ViewDesc};
use crate::graphics::shader_make::picture_format;
use core::ptr::{null, null_mut};

// D3D11_BIND_
const FOR_SHADERS: u32 = 8;
const DRAWN_INTO: u32 = 0x20;
const DEPTH: u32 = 0x40;
const UNORDERED: u32 = 0x80;

// D3D11_RESOURCE_MISC_
const MAKES_MIPS: u32 = 1;
const CUBE: u32 = 4;

/// `DXGI_FORMAT_`
mod format {
    pub const RGBA32_FLOAT: u32 = 2;
    pub const RGBA8: u32 = 28;
    pub const RGBA8_SIGNED: u32 = 31;
    pub const DEPTH32: u32 = 39;
    pub const DEPTH32_WRITTEN: u32 = 40;
    pub const DEPTH32_READ: u32 = 41;
    pub const DEPTH24: u32 = 44;
    pub const DEPTH24_WRITTEN: u32 = 45;
    pub const DEPTH24_READ: u32 = 46;
    pub const RG8: u32 = 49;
    pub const R8: u32 = 61;
}

/// `XrRsTargetAsk`: what the engine wants to draw into
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub width: u32,
    pub height: u32,
    /// `D3DFORMAT`
    pub format: u32,
    /// `u32::MAX`: one, and smaller sizes too
    pub samples: u32,
    /// Shaders may write anywhere in it
    pub is_unordered: bool,
    /// Room for smaller sizes, down to one pixel
    pub has_mips: bool,
    /// Samples at the places that all graphics cards have in common
    pub is_standard_pattern: bool,
    /// Whether the graphics card has Direct3D 11.0
    pub is_level_11: bool,
}

/// What Direct3D is asked for
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Plan {
    pub picture: Texture2dDesc,
    /// 0: colours
    pub is_depth: u32,
    pub depth: DepthViewDesc,
    pub is_unordered: u32,
    pub unordered: UnorderedViewDesc,
}

/// `XrRsTarget`: the begin of `CRT`
#[repr(C)]
pub struct Target {
    pub surface: Object,
    pub colours: Object,
    pub depth: Object,
    pub unordered: Object,
}

/// Formats of Direct3D 9 for depth: D24X8, D24S8, D15S1, D16, D16_LOCKABLE, D32F_LOCKABLE and "DF24"
fn is_depth(format: u32) -> bool {
    matches!(format, 77 | 75 | 73 | 80 | 70 | 82) || format == u32::from_le_bytes(*b"DF24")
}

impl Ask {
    pub fn plan(&self) -> Plan {
        let (samples, has_mips) = if self.samples == u32::MAX { (1, true) } else { (self.samples, self.has_mips) };
        let is_depth = is_depth(self.format);
        let format = if self.format == 75 { format::DEPTH24 } else { picture_format(self.format) };
        let has_mips = has_mips && !is_depth && samples == 1;
        let is_unordered = self.is_unordered && self.is_level_11 && !is_depth && samples == 1;
        let is_smooth = samples > 1;

        let mut bind = if is_depth { DEPTH } else { DRAWN_INTO };
        if !(is_smooth && is_depth) {
            bind |= FOR_SHADERS;
        }
        if is_unordered {
            bind |= UNORDERED;
        }
        let mut plan = Plan {
            picture: Texture2dDesc {
                width: self.width,
                height: self.height,
                mips: !has_mips as u32, // 0: all
                slices: 1,
                format,
                samples: [samples, if is_smooth && self.is_standard_pattern { u32::MAX } else { 0 }],
                bind,
                misc: if has_mips { MAKES_MIPS } else { 0 },
                ..Default::default()
            },
            is_depth: is_depth as u32,
            is_unordered: is_unordered as u32,
            ..Default::default()
        };
        if is_depth {
            plan.depth.format = match format {
                format::DEPTH24 => format::DEPTH24_WRITTEN,
                format::DEPTH32 => format::DEPTH32_WRITTEN,
                _ => 0,
            };
            plan.depth.dimension = if is_smooth { 5 } else { 3 }; // D3D11_DSV_DIMENSION_TEXTURE2DMS and _TEXTURE2D
        }
        if is_unordered {
            // D3D11_UAV_DIMENSION_TEXTURE2D, the largest size
            plan.unordered = UnorderedViewDesc { format, dimension: 4, place: [0; 3] };
        }
        plan
    }
}

/// How shaders see a picture
pub fn view(of: &Texture2dDesc) -> Option<ViewDesc> {
    let format = match of.format {
        format::DEPTH24 => format::DEPTH24_READ,
        format::DEPTH32 => format::DEPTH32_READ,
        _ => 0, // as the picture itself
    };
    let is_smooth = of.samples[0] > 1;
    if is_smooth && format == format::DEPTH24_READ {
        return None;
    }
    // D3D11_SRV_DIMENSION_TEXTURECUBE, _TEXTURE2DMS and _TEXTURE2D
    let dimension = if of.misc & CUBE != 0 { 9 } else if is_smooth { 6 } else { 4 };
    Some(ViewDesc { format, dimension, place: [0, of.mips, 0, 0] })
}

/// `XrRsPictureKind`: pictures that the engine fills itself
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Written anew for each picture of the film
    Film,
    /// One of an animated picture, never changed
    Animated,
    Noise,
    /// With all smaller sizes, filled later
    NoiseMips,
    /// Of numbers with a point
    Directions,
    /// One byte a pixel, for smoke
    SmokeNoise,
}

pub fn describe(kind: Kind, width: u32, height: u32) -> Texture2dDesc {
    let format = match kind {
        Kind::Film | Kind::Animated => format::RGBA8,
        Kind::Noise | Kind::NoiseMips => format::RGBA8_SIGNED,
        Kind::Directions => format::RGBA32_FLOAT,
        Kind::SmokeNoise => format::R8,
    };
    // D3D11_USAGE_ and D3D11_CPU_ACCESS_
    let (usage, cpu_access) = match kind {
        Kind::Film => (2, 0x10000),
        Kind::Animated => (1, 0),
        _ => (0, 0),
    };
    Texture2dDesc {
        width,
        height,
        mips: (kind != Kind::NoiseMips) as u32,
        slices: 1,
        format,
        samples: [1, 0],
        usage,
        bind: FOR_SHADERS,
        cpu_access,
        misc: 0,
    }
}

/// Bytes from one row to the next
fn row(kind: Kind, width: u32) -> u32 {
    match kind {
        Kind::Directions => width.wrapping_mul(16),
        Kind::SmokeNoise => width,
        _ => width.wrapping_mul(4),
    }
}

/// How materials reflect light
fn describe_materials(width: u32, height: u32, depth: u32) -> Texture3dDesc {
    // D3D11_USAGE_IMMUTABLE
    Texture3dDesc { width, height, depth, mips: 1, format: format::RG8, usage: 1, bind: FOR_SHADERS, cpu_access: 0, misc: 0 }
}

/// Makes a picture to draw into, and its views. If Direct3D refuses one of them, the others are made still, as X-Ray did;
/// then the answer is that of the last one it refused.
///
/// # Safety
/// `device` must be one of Direct3D 11. What is in `to` before is not released.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_target(device: Device1, ask: &Ask, to: &mut Target) -> Answer {
    let plan = ask.plan();
    *to = Target { surface: null_mut(), colours: null_mut(), depth: null_mut(), unordered: null_mut() };
    let answer = device.CreateTexture2D(&plan.picture, null(), &mut to.surface);
    if answer < 0 {
        return answer;
    }
    let mut answer = if plan.is_depth != 0 {
        device.CreateDepthStencilView(to.surface, (&raw const plan.depth).cast(), &mut to.depth)
    } else {
        device.CreateRenderTargetView(to.surface, null(), &mut to.colours)
    };
    if plan.is_unordered != 0 {
        let second = device.CreateUnorderedAccessView(to.surface, &plan.unordered, &mut to.unordered);
        if second < 0 {
            answer = second;
        }
    }
    answer
}

/// Lets shaders see a picture. `of`: what it is, null if it is not a flat one. Gives 0 and no view for one that shaders
/// can't read.
///
/// # Safety
/// `picture` must be one of `device`, and `of` its description.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_view(device: Device1, picture: Object, of: Option<&Texture2dDesc>, to: &mut Object) -> Answer {
    *to = null_mut();
    match of.map(view) {
        None => device.CreateShaderResourceView(picture, null(), to),
        Some(Some(desc)) => device.CreateShaderResourceView(picture, &desc, to),
        Some(None) => 0,
    }
}

/// `data`: may be null. `seen`: null, or where the view for shaders goes.
///
/// # Safety
/// `device` must be one of Direct3D 11, and `data` have `height` rows.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_picture(
    device: Device1,
    kind: Kind,
    width: u32,
    height: u32,
    data: *const u8,
    to: &mut Object,
    seen: Option<&mut Object>,
) -> Answer {
    let contents = Contents { data: data.cast(), row: row(kind, width), slice: 0 };
    let contents: *const Contents = if data.is_null() { null() } else { &contents };
    *to = null_mut();
    let answer = device.CreateTexture2D(&describe(kind, width, height), contents.cast(), to);
    if let (0.., Some(seen)) = (answer, seen) {
        *seen = null_mut();
        device.CreateShaderResourceView(*to, null(), seen);
    }
    answer
}

/// # Safety
/// `device` must be one of Direct3D 11, and `data` have two bytes for each point.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_materials(device: Device1, width: u32, height: u32, depth: u32, data: *const u16, to: &mut Object) -> Answer {
    let contents = Contents { data: data.cast(), row: width * 2, slice: width * height * 2 };
    *to = null_mut();
    device.CreateTexture3D(&describe_materials(width, height, depth), &contents, to)
}

/// `CGIFAnimationPlayer::Frame`
#[repr(C)]
pub struct Frame {
    pub surface: Object,
    pub seen: Object,
    /// Milliseconds that it is shown
    pub delay: u32,
}

/// Where an animated picture is
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AnimatedTime {
    pub frame: u32,
    /// Milliseconds this frame has been shown
    pub shown: u32,
    pub last: u32,
}

/// After a long pause it does not run through all that was missed.
const MOST_SKIPPED: u32 = 10;

/// Whether another frame is shown now
///
/// # Safety
/// `frames` must have `count`, and `time.frame` be one of them.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_animate(frames: *const Frame, count: u32, now: u32, time: &mut AnimatedTime) -> bool {
    let frames = core::slice::from_raw_parts(frames, count as usize);
    time.shown = time.shown.wrapping_add(now.wrapping_sub(time.last));
    time.last = now;
    let mut delay = frames[time.frame as usize].delay;
    if time.shown < delay {
        return false;
    }
    let mut skipped = 0;
    loop {
        time.shown -= delay;
        time.frame = if time.frame + 1 == count { 0 } else { time.frame + 1 };
        delay = frames[time.frame as usize].delay;
        if skipped == MOST_SKIPPED {
            time.shown = 0;
            return true;
        }
        skipped += 1;
        if time.shown < delay {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!((size_of::<Ask>(), size_of::<Target>(), size_of::<Frame>()), (20, 32, 24));
        assert_eq!((size_of::<ViewDesc>(), size_of::<DepthViewDesc>(), size_of::<UnorderedViewDesc>()), (24, 24, 20));
        assert_eq!((size_of::<Texture2dDesc>(), size_of::<Texture3dDesc>()), (44, 36));
    }

    #[test]
    fn targets() {
        let ask = Ask { width: 64, height: 32, format: 75, samples: 1, is_unordered: true, has_mips: true, is_standard_pattern: true, is_level_11: true };
        let depth = ask.plan();
        assert_eq!((depth.picture.mips, depth.picture.bind, depth.is_unordered, depth.depth.format), (1, DEPTH | FOR_SHADERS, 0, 45));
        assert_eq!(view(&depth.picture).unwrap().format, 46);
        let smooth = Ask { samples: 4, ..ask }.plan();
        assert_eq!((smooth.picture.bind, smooth.picture.samples, smooth.depth.dimension), (DEPTH, [4, u32::MAX], 5));
        assert!(view(&smooth.picture).is_none());
        let colours = Ask { format: 21, samples: u32::MAX, has_mips: false, ..ask }.plan();
        assert_eq!((colours.picture.mips, colours.picture.misc, colours.picture.bind, colours.picture.samples), (0, 1, 0xA8, [1, 0]));
    }
}
