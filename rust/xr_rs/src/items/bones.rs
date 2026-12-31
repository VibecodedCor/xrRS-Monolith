//! What an outfit, a helmet or the skin of an NPC does for each bone (`SBoneProtections`), read from the section of the
//! config line by line ([`super::small`]). Keep the C interface in step with `src/xrGame/small_items.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::num::atof;
use core::ffi::{c_char, CStr};
use std::collections::BTreeMap;

/// What a bone without a model has
const NO_BONE: u16 = 0xffff;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bone {
    /// The part of the protection of the whole that is there for this bone
    pub share: f32,
    pub armor: f32,
    pub lets_bullets_through: bool,
}

/// `SBoneProtections`: C++ has names for the first three
#[repr(C)]
#[derive(Debug, PartialEq)]
pub struct Bones {
    /// The least that a bullet leaves of itself, for an NPC and for the player
    least_npc: f32,
    pub(super) least_player: f32,
    pub(crate) ap_scale: f32,
    others: Bone,
    bones: BTreeMap<i16, Bone>,
}

/// The text between the commas number `i` - 1 and `i`, empty if there is none
fn part(text: &[u8], i: usize) -> &[u8] {
    text.split(|&c| c == b',').nth(i).unwrap_or(b"")
}

pub(crate) fn number(text: &[u8], i: usize) -> f32 {
    atof(part(text, i)) as f32
}

impl Bones {
    const BARE: Bone = Bone { share: 1.0, armor: 0.0, lets_bullets_through: false };
    pub const NEW: Bones =
        Bones { least_npc: 0.1, least_player: 0.1, ap_scale: 1.0, others: Bones::BARE, bones: BTreeMap::new() };

    /// Forgets all but what is kept for the player
    pub(super) fn clear(&mut self) {
        *self = Bones { least_player: self.least_player, ..Bones::NEW };
    }

    /// One line of a section. `adds`: it is one of an upgrade, which changes what is there.
    pub(super) fn line(&mut self, name: &[u8], text: &[u8], bone: u16, adds: bool) {
        let change = |to: &mut f32, by: f32| *to = if adds { *to + by } else { by };
        let to = match name {
            b"hit_fraction_npc" => return change(&mut self.least_npc, atof(text) as f32),
            b"ap_scale" => return change(&mut self.ap_scale, atof(text) as f32),
            _ if name.windows(12).any(|part| part == b"hit_fraction") => return,
            b"default" => &mut self.others,
            _ if bone == NO_BONE => return,
            _ => self.bones.entry(bone as i16).or_default(),
        };
        change(&mut to.share, number(text, 0));
        change(&mut to.armor, number(text, 1));
        if !adds {
            to.lets_bullets_through = atof(part(text, 2)) > 0.5;
        }
    }

    /// What a bullet with this piercing meets at a bone of an NPC
    pub fn for_npc(&self, bone: i16, piercing: f32) -> crate::rules::aim::Armor {
        crate::rules::aim::Armor { piercing, armor: self.of(bone).armor, piercing_scale: self.ap_scale, least: self.least_npc }
    }

    pub fn for_player(&self) -> f32 {
        self.least_player
    }

    pub fn of(&self, bone: i16) -> &Bone {
        self.bones.get(&bone).unwrap_or(&self.others)
    }
}

// ---- C interface ----

unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() {
        b""
    } else {
        unsafe { CStr::from_ptr(s) }.to_bytes()
    }
}

/// This, `xr_rs_bones_clear` and `xr_rs_bones_line` are for the rig `oracle/actor`.
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_bones_new() -> Box<Bones> {
    Box::new(Bones::NEW)
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_bones_delete(bones: Option<Box<Bones>>) {
    drop(bones);
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_bones_clear(bones: &mut Bones) {
    bones.clear();
}

/// # Safety
/// `name` and `value` are texts or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_bones_line(bones: &mut Bones, name: *const c_char, value: *const c_char, bone: u16, adds: bool) {
    unsafe { bones.line(text(name), text(value), bone, adds) };
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_bones_armor(bones: &Bones, bone: i16) -> f32 {
    bones.of(bone).armor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_upgrade_adds() {
        let mut bones = Bones::NEW;
        bones.least_player = 0.3;
        for (name, text, bone) in [("default", "0.5, 0.1", 0), ("bip01_head", "1, 0.4, 1", 7), ("tail", "9, 9", NO_BONE)] {
            bones.line(name.as_bytes(), text.as_bytes(), bone, false);
        }
        bones.line(b"bip01_head", b"0.5, 0.1", 7, true);
        bones.line(b"ap_scale", b"0.5", NO_BONE, true);
        bones.line(b"hit_fraction_actor", b"0.5", NO_BONE, true);
        assert_eq!(*bones.of(7), Bone { share: 1.5, armor: 0.5, lets_bullets_through: true });
        assert_eq!(*bones.of(8), Bone { share: 0.5, armor: 0.1, lets_bullets_through: false });
        assert_eq!((bones.ap_scale, bones.least_player), (1.5, 0.3));
        bones.clear();
        assert_eq!((bones.of(7).share, bones.ap_scale, bones.least_player), (1.0, 1.0, 0.3));
    }
}
