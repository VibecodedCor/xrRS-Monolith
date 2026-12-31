//! How much a hit does to a bone (`CDamageManager`), and how much a thing that something runs into feels
//! (`src/xrGame/PHCollisionDamageReceiver.cpp`). What breaks and what creaks is in [`crate::solids`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::{self, Config, Item};
use crate::graphics::hands::{self as models, Bones};
use crate::items::bones::number;
use crate::math::{scalar::is_zero, EPS_S};
use crate::num::atoi;
use crate::object::Object;
use crate::rules::ffi::exports;
use crate::shooting::item_count;
use core::ffi::CStr;

const NO_BONE: u16 = u16::MAX;

/// What a model keeps for each bone: how much a hit does, whether the bone can be shot off, how much it bleeds, and how much an aimed
/// first bullet does
#[derive(Clone, Copy, Debug, PartialEq)]
struct Weakness {
    hit: f32,
    comes_off: f32,
    wound: f32,
    first_hit: f32,
}

impl Weakness {
    const USUAL: Weakness = Weakness { hit: 1.0, comes_off: 1.0, wound: 1.0, first_hit: 0.0 };

    fn read(text: &[u8]) -> Weakness {
        let first = if item_count(text) < 4 { 0 } else { 3 };
        let comes_off = text.split(|&c| c == b',').nth(1).map_or(0, atoi) as f32;
        Weakness { hit: number(text, 0), comes_off, wound: number(text, 2), first_hit: number(text, first) }
    }

    /// `HitScale`: an aimed first bullet has its own if it is not 0.
    fn hit_of(self, is_aimed: bool) -> f32 {
        if is_aimed && self.first_hit != 0.0 { self.first_hit } else { self.hit }
    }
}

/// What a hit that is on no bone does, and how much it bleeds
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Scale {
    pub hit: f32,
    pub wound: f32,
}

impl Scale {
    pub const USUAL: Scale = Scale { hit: 1.0, wound: 1.0 };

    /// `HitScale`: what a hit on this bone does, and how much it bleeds
    pub unsafe fn on(&self, of: Object, bone: u16, is_aimed: bool) -> Scale {
        match bones(of).filter(|_| bone != NO_BONE) {
            Some(bones) => {
                let [hit, comes_off, wound, first_hit] = *models::weakness(bones, bone);
                Scale { hit: Weakness { hit, comes_off, wound, first_hit }.hit_of(is_aimed), wound }
            }
            None => *self,
        }
    }
}

/// With a line: of the section that it names, if it is there
pub(crate) unsafe fn read_named(of: Object, config: Option<&Config>, section: &CStr, line: &CStr) -> Scale {
    let named = config.and_then(|config| config.section(section.to_bytes())).and_then(|its| its.line(line.to_bytes()));
    match named.and_then(|line| line.second.c_str()) {
        Some(name) => read(of, config, name),
        None => read(of, None, section),
    }
}

unsafe fn bones(of: Object) -> Option<Bones> {
    let look = of.visual();
    let bones = if look.is_null() { return None } else { models::bones(look.cast()) };
    (!bones.is_null()).then_some(bones)
}

/// `CDamageManager::reload`: without a section all bones are as usual.
pub(crate) unsafe fn read(of: Object, config: Option<&Config>, section: &CStr) -> Scale {
    weaken(bones(of), config.and_then(|config| config.section(section.to_bytes())).map_or(&[][..], |section| section.lines()), section)
}

/// The same with the lines of the section
pub(crate) unsafe fn weaken(bones: Option<Bones>, lines: &[Item], section: &CStr) -> Scale {
    let usual = lines.iter().find(|line| line.first.text() == b"default").map_or(Weakness::USUAL, |line| Weakness::read(line.second.text()));
    let scale = Scale { hit: usual.hit, wound: usual.wound };
    let Some(bones) = bones else { return scale };
    for bone in 0..models::bone_count(bones) {
        let its = models::weakness(bones, bone);
        ((*its)[0], (*its)[1], (*its)[2]) = (usual.hit, 1.0, usual.wound);
    }
    for line in lines.iter().filter(|line| line.first.text() != b"default") {
        let bone = models::find(bones, line.first.c_text());
        if bone == NO_BONE {
            configs::stop(&[&b"section ["[..], section.to_bytes(), b"] is about the bone [", line.first.text(), b"], which the model does not have"].concat());
        }
        let its = Weakness::read(line.second.text());
        *models::weakness(bones, bone) = [its.hit, its.comes_off, its.wound, its.first_hit];
        if bone == 0 && (is_zero(its.hit, EPS_S) || is_zero(its.wound, EPS_S)) {
            configs::stop(&[&b"hit_scale and wound_scale for root bone cannot be zero. see section ["[..], section.to_bytes(), b"]"].concat());
        }
    }
    scale
}

exports! {
    /// `CPHCollisionDamageReceiver::CollisionHit`: false if it is too weak to count
    fn xr_rs_thing_collides(power: &mut f32, factor: f32) -> bool {
        *power *= factor;
        !(*power < 5.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_bullet_has_its_own_scale_if_any() {
        let its = |text: &[u8]| Weakness::read(text);
        assert_eq!(its(b"1, 1, 0.5, 3"), Weakness { hit: 1.0, comes_off: 1.0, wound: 0.5, first_hit: 3.0 });
        assert_eq!((its(b"1, 1, 1, 3").hit_of(true), its(b"1, 1, 1, 3").hit_of(false), its(b"1, 1, 1, 0").hit_of(true), its(b"2, 1, 1").hit_of(true)), (3.0, 1.0, 1.0, 2.0));
    }
}
