//! Pictures of mods, each perhaps with the one of the frame before. Ported from `bus_targets_update` and what belongs to it.

use super::host::{string, text, Host, Made, Now, PassSpec, Picture, Status, TargetSpec};
use crate::math::Vec4;
use crate::shader_bus::{extent, target_bytes};
use std::ffi::{CStr, CString};

/// `D3DFORMAT` of `ShaderBus::target_format_name`: rgba8, rgb10a2, r11g11b10f, rg16f, r16f, r32f, rgba16f, rgba32f
const FORMATS: [u32; 8] = [21, 35, 64, 112, 111, 114, 113, 116];

struct Target {
    id: CString,
    generation: u32,
    clear: Vec4,
    mips: bool,
    now: Made,
    before: Option<Made>,
    /// Compute shaders write to it.
    written: bool,
    /// Another number each time it is cleared
    clears: u32,
    copied_frame: u32,
}
impl Target {
    /// Both, with all smaller versions, until something is drawn
    fn clear(&mut self, host: &Host, now: &Now, clears: &mut u32) {
        let pictures = || core::iter::once(&self.now).chain(&self.before);
        pictures().for_each(|p| now.card.clear(p.is.target, &self.clear));
        if self.mips {
            pictures().for_each(|p| make_mips(host, now, &p.is));
        }
        *clears = clears.wrapping_add(1);
        self.clears = *clears;
    }
}
/// The smaller versions of a picture, from the largest
pub fn make_mips(host: &Host, now: &Now, picture: &Picture) {
    host.unbind(picture.texture);
    now.make_mips(picture.view);
}

#[derive(Default)]
pub struct Targets {
    all: Vec<Target>,
    /// The number of the wishes and of the level that this was made for
    made_for: Option<(u32, u32)>,
    clears: u32,
}
impl Targets {
    pub fn is_current(&self, serial: u32, now: &Now) -> bool {
        self.made_for == Some((serial, now.epoch))
    }
    pub fn release(&mut self) {
        self.all.clear();
        self.made_for = None;
    }

    /// Makes, keeps or drops each. A new level clears them all.
    ///
    /// # Safety
    /// All texts are strings.
    pub unsafe fn update(&mut self, host: &'static Host, now: &Now, wishes: &[TargetSpec], passes: &[PassSpec], serial: u32) {
        let is_new_level = self.made_for.is_none_or(|(_, epoch)| epoch != now.epoch);
        self.made_for = Some((serial, now.epoch));
        // What is left here in the end goes
        let mut old: Vec<Option<Target>> = core::mem::take(&mut self.all).into_iter().map(Some).collect();

        for wish in wishes {
            let id = text(wish.id);
            if wish.released != 0 {
                host.set_status(id, &Status::only(Status::RELEASED));
                continue;
            }
            let size = extent(wish.size, now.screen, wish.fixed);
            // A pass that is turned off counts too.
            let written = passes.iter().any(|p| {
                p.released == 0 && !text(p.compute).is_empty() && text(p.owner) == text(wish.owner) && p.outputs().any(|o| o == id)
            });

            let was = old.iter_mut().find(|t| t.as_ref().is_some_and(|t| t.id.as_c_str() == id));
            let target = match was {
                Some(slot) if slot.as_ref().is_some_and(|t| t.generation == wish.generation && t.now.is.size == size && t.written == written) => {
                    let mut target = slot.take();
                    if let (Some(target), true) = (&mut target, is_new_level) {
                        target.clear(host, now, &mut self.clears);
                    }
                    target
                }
                was => {
                    // The old ones go first, so that their names are free.
                    if let Some(slot) = was {
                        *slot = None;
                    }
                    let format = FORMATS.get(wish.format as usize).copied().unwrap_or(0);
                    let mips = wish.mips != 0;
                    let make = |ending: &[u8], written| Made::new(host, &string(&[b"$user$bus_", id.to_bytes(), ending]), size, format, written, mips);
                    let mut target = Target {
                        id: id.to_owned(),
                        generation: wish.generation,
                        clear: wish.clear,
                        mips,
                        now: make(b"", written),
                        before: (wish.history != 0).then(|| make(b"_prev", false)),
                        written,
                        clears: 0,
                        copied_frame: 0,
                    };
                    target.clear(host, now, &mut self.clears);
                    Some(target)
                }
            };
            self.all.extend(target);
            let bytes = target_bytes(size, wish.format, wish.history != 0, wish.mips != 0) as u32;
            host.set_status(id, &Status { size, bytes, ..Status::only(Status::READY) });
        }
    }

    fn find(&self, id: &CStr) -> Option<&Target> {
        self.all.iter().find(|t| t.id.as_c_str() == id)
    }
    pub fn picture(&self, id: &CStr) -> Option<Picture> {
        self.find(id).map(|t| t.now.is)
    }
    pub fn picture_before(&self, id: &CStr) -> Option<Picture> {
        self.find(id).and_then(|t| t.before.as_ref()).map(|p| p.is)
    }
    pub fn clears(&self, id: &CStr) -> Option<u32> {
        self.find(id).map(|t| t.clears)
    }

    /// Keeps the picture of the last frame, before something is drawn into it for the first time in this one
    pub fn keep(&mut self, host: &Host, now: &Now, id: &CStr) {
        let Some(target) = self.all.iter_mut().find(|t| t.id.as_c_str() == id) else { return };
        let Some(before) = &target.before else { return };
        if target.now.is.surface.is_null() || before.is.surface.is_null() || target.copied_frame == now.frame || now.second != 0 {
            return;
        }
        (host.set_target)(0, super::host::NOTHING);
        host.unbind(before.is.texture);
        now.copy(before.is.surface, target.now.is.surface);
        target.copied_frame = now.frame;
    }
}
