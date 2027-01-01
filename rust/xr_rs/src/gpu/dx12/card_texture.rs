//! What the graphics card holds of a texture: its picture and how shaders see it, or the pictures of a sequence.
//! When a texture is loaded, and waiting for that, is in `graphics/textures.rs`.

use super::card_pictures::of_view;
use super::objects::{Any, Device1, Object};
use super::{picture, thing};
use crate::graphics::texture_files::{frame_now, read_sequence};
use core::ffi::CStr;
use core::ptr::null_mut;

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
    /// Null if it is no sequence
    frames: *mut Vec<Frame>,
    /// As large as with Direct3D 11, for C++ knows where the next thing is
    _rest: [u64; 7],
}
const _: () = assert!(size_of::<Texture>() == 80);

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
impl Default for Texture {
    fn default() -> Self {
        Self { surface: null_mut(), seen: null_mut(), frames: null_mut(), _rest: [0; 7] }
    }
}
impl Texture {
    pub fn is_sequence(&self) -> bool {
        !self.frames.is_null()
    }
    /// The size is always that of the picture.
    pub fn forget_size(&mut self) {}
    /// # Safety
    /// It has a living picture or none.
    pub unsafe fn size(&mut self) -> [u32; 2] {
        thing::picture(self.surface).map_or([0; 2], |p| [p.form.size[0], p.form.size[1]])
    }
    fn frames(&mut self) -> &mut Vec<Frame> {
        if self.frames.is_null() {
            self.frames = Box::into_raw(Box::default());
        }
        // SAFETY: ours, from the line above
        unsafe { &mut *self.frames }
    }
}

/// Holds another picture from now on, or none.
/// # Safety
/// For all of these: pictures are living ones or null.
pub unsafe fn set(texture: &mut Texture, _device: Device1, surface: Object) {
    hold(surface); // before the old one goes, which may be the same
    release(&mut texture.surface);
    release(&mut texture.seen);
    texture.surface = surface;
    texture.seen = of_view(picture::seen(surface));
}
/// With a view that is made already, for buffers which the usual one cannot describe
/// # Safety
/// See [`set`]
pub unsafe fn see(texture: &mut Texture, surface: Object, seen: Object) {
    let old = [texture.surface, texture.seen];
    (texture.surface, texture.seen) = (null_mut(), null_mut());
    if !surface.is_null() && !seen.is_null() {
        hold(surface);
        hold(seen);
        (texture.surface, texture.seen) = (surface, seen);
    }
    for mut object in old {
        release(&mut object);
    }
}
/// Takes a picture that was just loaded. It is always on the graphics card already, so it never has to be settled: false
/// # Safety
/// See [`set`]. The caller held `surface` and gives that up.
pub unsafe fn loaded(texture: &mut Texture, _device: Device1, surface: Object) -> bool {
    texture.surface = surface;
    texture.seen = of_view(picture::seen(surface));
    false
}
/// Nothing to do, see [`loaded`]
/// # Safety
/// See [`set`]
pub unsafe fn settle(_texture: &mut Texture, _device: Device1, _context: Object) {}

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
/// See [`set`]. `load` gives a picture that is held for us, or null, and says what it takes.
pub unsafe fn sequence(texture: &mut Texture, _device: Device1, file: &[u8], load: &mut dyn FnMut(&CStr, &mut u32) -> Object) -> Option<Sequence> {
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
        places[frame.first as usize] = Some(texture.frames().len());
        texture.frames().push(Frame { surface, seen: of_view(picture::seen(surface)) });
        memory = memory.wrapping_add(taken);
    }
    Some(Sequence { memory, ms: list.ms, cycled: list.cycled })
}
/// Shows the picture of a sequence that is due.
/// # Safety
/// It must be a sequence.
pub unsafe fn play(texture: &mut Texture, now: u32, ms: u32, cycled: bool) {
    let frames = &*texture.frames;
    let frame = &frames[frame_now(now, ms, frames.len() as u32, cycled) as usize];
    (texture.surface, texture.seen) = (frame.surface, frame.seen);
}
/// Gives up all that is held.
/// # Safety
/// See [`set`]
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
