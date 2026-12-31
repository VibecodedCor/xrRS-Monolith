//! The passes that mods add with their own pixel or compute shader over the whole screen: what each reads and writes, and
//! why one cannot be. Ported from `CBlender_bus_pass`.

use super::recorder::{Recorder, PICTURE, SAMPLER, WRITTEN};
use super::*;
use crate::graphics::bus::PassSpec;
use crate::graphics::values::place_fits;
use std::{ffi::c_char, ptr};

/// `CTexture::rstCompute`, and how many places a compute shader can write to
const COMPUTE: u32 = 1281;
const WRITTEN_PLACES: u32 = 8;
/// `ShaderBus::max_pass_outputs`
const OUTPUTS: usize = 4;
/// `ShaderBus::blend_alpha`
const BY_ALPHA: u32 = 2;

/// `XrRsBusPass`
#[repr(C)]
pub struct Pass {
    /// One of the two, the other is null
    compute: *const c_char,
    pixel: *const c_char,
    outputs: [*const c_char; OUTPUTS],
    /// The other target if it runs more than once and they take turns, or null
    pingpong: *const c_char,
    /// Names in the shader and pictures
    inputs: *const [*const c_char; 2],
    /// The picture so far, or null
    image: *const c_char,
    output_count: u32,
    input_count: u32,
    blend: u32,
    writes_scene: u32,
    // What comes out
    pub reads_image: u32,
    pub written: [Written; OUTPUTS],
    /// Why it cannot be, or empty
    reason: [u8; 508],
}
const _: () = assert!(size_of::<Pass>() == 664);
/// `XrRsBusPass::Written`: an output of a compute shader, as the shader has it
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Written {
    pub place: u32,
    pub returns: u32,
    pub dimension: u32,
    pub components: u32,
}

impl Pass {
    /// Of a mod's wish. `image` is the picture so far, if there is one at its stage.
    ///
    /// # Safety
    /// All texts are strings, and they live as long as this.
    pub unsafe fn new(wish: &PassSpec, image: Option<&'static CStr>, writes_scene: bool) -> Self {
        let there = |s: *const c_char| if text(s).is_some_and(|t| !t.is_empty()) { s } else { ptr::null() };
        let compute = there(wish.compute);
        Self {
            compute,
            pixel: if compute.is_null() { wish.pixel } else { ptr::null() },
            outputs: wish.outputs,
            pingpong: there(wish.pingpong),
            inputs: wish.inputs,
            image: image.map_or(ptr::null(), CStr::as_ptr),
            output_count: wish.output_count,
            input_count: wish.input_count,
            blend: wish.blend,
            writes_scene: writes_scene.into(),
            reads_image: 0,
            written: Default::default(),
            reason: [0; 508],
        }
    }
    /// Why it cannot be
    pub fn refused(&self) -> Option<&[u8]> {
        self.reason.split(|&c| c == 0).next().filter(|r| !r.is_empty())
    }

    /// The last reason counts.
    fn refuse(&mut self, parts: &[&[u8]]) {
        let text = parts.concat();
        let count = text.len().min(self.reason.len() - 1);
        self.reason[..count].copy_from_slice(&text[..count]);
        self.reason[count..].fill(0);
    }
    /// Gives the shader a picture under this name, if it has one there
    fn bind(&mut self, r: &mut Recorder, name: &CStr, picture: Option<&CStr>) {
        let Some(found) = r.find(name) else { return };
        if found.kind != PICTURE {
            self.refuse(&[b"'", name.to_bytes(), b"' is not a texture"]);
        } else if !place_fits(found.place) {
            self.refuse(&[b"'", name.to_bytes(), b"' is bound past the texture slots its shader stage has"]);
        } else if let Some(picture) = picture {
            r.texture(name, picture);
        }
    }

    /// Makes one element. The second is for the runs that write to the other target.
    ///
    /// # Safety
    /// All pointers are valid.
    pub(super) unsafe fn make(&mut self, r: &mut Recorder) {
        let pingpong = text(self.pingpong);
        if r.number() > u32::from(pingpong.is_some()) {
            return;
        }
        let outputs = self.outputs;
        let output = |i: usize| text(outputs[i]).unwrap_or_default();
        let count = (self.output_count as usize).min(OUTPUTS);
        let own = |name: &CStr| join(&[c"bus_", name]);

        if let Some(shader) = text(self.compute) {
            r.compute(shader);
            for i in 0..count {
                let name = own(output(i));
                let found = r.find(&name);
                let known = found.unwrap_or_default();
                self.written[i] = Written { place: 0, returns: known.returns, dimension: known.dimension, components: known.components };
                match found {
                    Some(found) if found.kind == WRITTEN => {
                        let place = found.place.wrapping_sub(COMPUTE);
                        if place < WRITTEN_PLACES {
                            self.written[i].place = place;
                        } else {
                            self.refuse(&[b"'", name.to_bytes(), b"' sits past slot u7"]);
                        }
                    }
                    _ => self.refuse(&[b"output '", name.to_bytes(), b"' is not a RWTexture2D or RWBuffer of the pass"]),
                }
            }
        } else {
            let pass = super::Pass::screen(text(self.pixel).unwrap_or_default());
            r.pass(match self.blend {
                BY_ALPHA => pass.blend(blend::ALPHA, blend::REST),
                0 => pass,
                _ => pass.blend(blend::ONE, blend::ONE),
            });
            // These are the renderer's own targets. The alpha of the colors holds the gloss, that of the light how much
            // of it shines.
            let only = |name: &CStr| count == 1 && output(0) == name;
            if only(c"albedo") || (only(c"light") && self.blend == BY_ALPHA) {
                r.colors(NO_ALPHA);
            }
            if let Some(other) = pingpong {
                // It reads what the run before has written.
                let before = if r.number() == 0 { other } else { output(0) };
                self.bind(r, &own(output(0)), Some(&join(&[c"$user$bus_", before])));
                if r.find(&own(other)).is_some() {
                    self.refuse(&[b"it reads its pingpong target '", other.to_bytes(), b"'"]);
                }
            } else if self.writes_scene == 0 {
                for i in 0..count {
                    if r.find(&own(output(i))).is_some() {
                        self.refuse(&[b"it reads its own output '", output(i).to_bytes(), b"'"]);
                    }
                }
            }
        }

        const IMAGE: &CStr = c"s_image";
        let mut asked = false;
        for i in 0..self.input_count as usize {
            let [name, picture] = *self.inputs.add(i);
            let name = text(name).unwrap_or_default();
            self.bind(r, name, text(picture));
            asked |= name == IMAGE;
        }
        let reads = !asked && r.find(IMAGE).is_some();
        let image = text(self.image);
        self.reads_image = (reads && image.is_some()).into();
        match image {
            Some(image) if reads => self.bind(r, IMAGE, Some(image)),
            Some(_) if asked => self.refuse(&[b"s_image is the image before the pass at this stage"]),
            None if reads => self.refuse(&[b"s_image has no scene at this stage"]),
            _ => {}
        }
        for name in [
            c"smp_nofilter",
            c"smp_rtlinear",
            c"smp_linear",
            c"smp_base",
            c"smp_material",
            c"smp_smap",
            c"smp_jitter",
            c"smp_linear2",
            c"smp_point",
        ] {
            match r.find(name) {
                Some(found) if found.kind != SAMPLER => self.refuse(&[b"'", name.to_bytes(), b"' is not a sampler"]),
                Some(_) => drop(r.sampler(name)),
                None => {}
            }
        }
        r.end();
    }
}
