//! What the graphics card holds of a texture: its picture and how shaders see it, or the pictures of a sequence, and
//! the copy that a picture gets which was made in memory first.
//!
//! X-Ray had this in `dx10SH_Texture.cpp`. When a texture is loaded, and waiting for that, is in `graphics/textures.rs`.

use super::context::{Functions, Object};
use super::objects::{Any, Device1, Resource, Texture2d, Texture2dDesc, Texture3d, Texture3dDesc};
use crate::graphics::texture_files::{frame_now, read_sequence};
use core::ffi::CStr;
use core::ptr::{null, null_mut};

// D3D11_RESOURCE_DIMENSION_
const FLAT: u32 = 3;
const DEEP: u32 = 4;
// D3D11_USAGE_
const DEFAULT: u32 = 0;
const STAGING: u32 = 3;
// D3D11_BIND_SHADER_RESOURCE
const FOR_SHADERS: u32 = 8;

/// One picture of a sequence. It holds both, also if another one has the same.
struct Frame {
    surface: Object,
    seen: Object,
}

/// `XrRsCardTexture`, a part of `CTexture`. All zero: nothing is there.
#[repr(C)]
pub struct Texture {
    pub surface: Object,
    /// The view for shaders
    pub seen: Object,
    /// What `desc` is about. Compared only, it may be gone.
    described: Object,
    desc: Texture2dDesc,
    /// Null if it is no sequence
    frames: *mut Vec<Frame>,
}

unsafe fn hold(object: Object) {
    if !object.is_null() {
        Any(object).AddRef();
    }
}
unsafe fn release(object: &mut Object) {
    let object = core::mem::replace(object, null_mut());
    if !object.is_null() {
        Any(object).Release();
    }
}
/// `D3D11_RESOURCE_DIMENSION_`
unsafe fn dimension(surface: Object) -> u32 {
    let mut dimension = 0;
    Resource(surface).GetType(&mut dimension);
    dimension
}
unsafe fn flat(surface: Object) -> Texture2dDesc {
    let mut desc = Texture2dDesc::default();
    Texture2d(surface).GetDesc(&mut desc);
    desc
}
unsafe fn deep(surface: Object) -> Texture3dDesc {
    let mut desc = Texture3dDesc::default();
    Texture3d(surface).GetDesc(&mut desc);
    desc
}

impl Default for Texture {
    fn default() -> Self {
        Self { surface: null_mut(), seen: null_mut(), described: null_mut(), desc: Default::default(), frames: null_mut() }
    }
}
impl Texture {
    pub fn is_sequence(&self) -> bool {
        !self.frames.is_null()
    }
    /// What is known of its size is asked for anew the next time.
    pub fn forget_size(&mut self) {
        self.described = null_mut();
    }
    /// # Safety
    /// It has a living picture or none.
    pub unsafe fn size(&mut self) -> [u32; 2] {
        if self.described != self.surface {
            self.describe();
        }
        [self.desc.width, self.desc.height]
    }
    /// Notes the size of a flat one. `true`: it is flat
    unsafe fn describe(&mut self) -> bool {
        self.described = self.surface;
        let is_flat = !self.surface.is_null() && dimension(self.surface) == FLAT;
        if is_flat {
            self.desc = flat(self.surface);
        }
        is_flat
    }
    /// `surface_set`: holds another picture from now on, or none
    unsafe fn set(&mut self, device: Device1, surface: Object) {
        hold(surface); // before the old one goes, which may be the same
        release(&mut self.surface);
        release(&mut self.seen);
        self.surface = surface;
        if !surface.is_null() {
            let is_flat = self.describe();
            super::card_pictures::xr_rs_card_view(device, surface, is_flat.then_some(&self.desc), &mut self.seen);
        }
    }
    fn frames(&mut self) -> &mut Vec<Frame> {
        if self.frames.is_null() {
            self.frames = Box::into_raw(Box::default());
        }
        // SAFETY: ours, from the line above
        unsafe { &mut *self.frames }
    }
}

/// The copy that shaders can see of a picture that was made in memory. Null if Direct3D refuses.
unsafe fn copy(device: Device1, context: Object, from: Object) -> Object {
    let mut to = null_mut();
    match dimension(from) {
        FLAT => {
            let desc = Texture2dDesc { usage: DEFAULT, bind: FOR_SHADERS, cpu_access: 0, ..flat(from) };
            device.CreateTexture2D(&desc, null(), &mut to);
        }
        DEEP => {
            let desc = Texture3dDesc { usage: DEFAULT, bind: FOR_SHADERS, cpu_access: 0, ..deep(from) };
            device.CreateTexture3D(&desc, null(), &mut to);
        }
        _ => {}
    }
    if !to.is_null() {
        let functions = &**context.cast::<*const Functions>();
        (functions.CopyResource)(context, to, from);
    }
    to
}

// ---- For `graphics/textures.rs` ----------------------------------------------------------------
// `device` is the one of the engine, and all pictures are its own.

/// # Safety
/// See above.
pub unsafe fn set(texture: &mut Texture, device: Device1, surface: Object) {
    texture.set(device, surface);
}
/// With a view that is made already, for buffers which the usual one cannot describe
/// # Safety
/// See above.
pub unsafe fn see(texture: &mut Texture, surface: Object, seen: Object) {
    let old = [texture.surface, texture.seen];
    (texture.surface, texture.seen) = (null_mut(), null_mut());
    if !surface.is_null() && !seen.is_null() {
        hold(surface);
        hold(seen);
        (texture.surface, texture.seen) = (surface, seen);
        texture.describe();
    }
    for mut object in old {
        release(&mut object);
    }
}
/// Takes a picture that was just loaded. `true`: it is in memory only, `settle` has to come first.
/// # Safety
/// See above. The caller held `surface` and gives that up.
pub unsafe fn loaded(texture: &mut Texture, device: Device1, surface: Object) -> bool {
    texture.surface = surface;
    if surface.is_null() {
        return false;
    }
    let usage = match dimension(surface) {
        FLAT => flat(surface).usage,
        DEEP => deep(surface).usage,
        _ => DEFAULT,
    };
    if usage != STAGING {
        device.CreateShaderResourceView(surface, null(), &mut texture.seen);
    }
    usage == STAGING
}
/// From memory to the graphics card
/// # Safety
/// See above. `context` is that of `device`.
pub unsafe fn settle(texture: &mut Texture, device: Device1, context: Object) {
    let mut settled = copy(device, context, texture.surface);
    texture.set(device, settled);
    release(&mut settled);
}

pub struct Sequence {
    pub memory: u32,
    /// Milliseconds for a picture
    pub ms: u32,
    /// Forth and back
    pub cycled: bool,
}
/// Loads the pictures that a `.seq` file names. One that comes again is loaded once and counted once. `None`: the file is
/// damaged.
/// # Safety
/// See above. `load` gives a picture that is held for us, or null, and says what it takes.
pub unsafe fn sequence(texture: &mut Texture, device: Device1, file: &[u8], load: &mut dyn FnMut(&CStr, &mut u32) -> Object) -> Option<Sequence> {
    let list = read_sequence(file)?;
    let mut memory = 0u32;
    // For the first picture of each file, its place once it is loaded
    let mut places = vec![None; list.frames.len()];
    for frame in &list.frames {
        if let Some(place) = places[frame.first as usize] {
            let Frame { surface, seen } = texture.frames()[place];
            hold(surface);
            hold(seen);
            texture.frames().push(Frame { surface, seen });
            continue;
        }
        let mut taken = 0;
        let surface = load(CStr::from_ptr(list.names[frame.name as usize..].as_ptr().cast()), &mut taken);
        if surface.is_null() {
            continue;
        }
        let mut seen = null_mut();
        device.CreateShaderResourceView(surface, null(), &mut seen);
        places[frame.first as usize] = Some(texture.frames().len());
        texture.frames().push(Frame { surface, seen });
        memory = memory.wrapping_add(taken);
    }
    Some(Sequence { memory, ms: list.ms, cycled: list.cycled })
}
/// Shows the picture of a sequence that is due.
/// # Safety
/// See above. It must be a sequence.
pub unsafe fn play(texture: &mut Texture, now: u32, ms: u32, cycled: bool) {
    let frames = &*texture.frames;
    let frame = &frames[frame_now(now, ms, frames.len() as u32, cycled) as usize];
    (texture.surface, texture.seen) = (frame.surface, frame.seen);
}
/// Gives up all that is held.
/// # Safety
/// See above.
pub unsafe fn drop_all(texture: &mut Texture) {
    let frames = core::mem::replace(&mut texture.frames, null_mut());
    if !frames.is_null() {
        for mut frame in *Box::from_raw(frames) {
            release(&mut frame.surface);
            release(&mut frame.seen);
        }
        // They were one of the sequence.
        (texture.surface, texture.seen) = (null_mut(), null_mut());
    }
    release(&mut texture.surface);
    release(&mut texture.seen);
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts() {
        assert_eq!(size_of::<super::Texture>(), 80);
        assert_eq!((core::mem::offset_of!(super::Texture, seen), core::mem::offset_of!(super::Texture, desc)), (8, 24));
    }
}
