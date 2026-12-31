//! Objects with a body: how they start to move, what they pass through, what is saved of them, and when broken
//! off parts vanish.

use crate::math::{scalar, Matrix, Vec3, EPS_L};

/// `ALife::EHitType`
const BURN: u32 = 0;
const LIGHT_BURN: u32 = 10;

/// The box around the parts of a body, a bit larger, for places that are saved relative to it: `SaveNetState`
/// and `PHSaveState`
pub fn bounds(places: &[Vec3]) -> (Vec3, Vec3) {
    let (mut least, mut most) = (Vec3::splat(f32::MAX), Vec3::splat(-f32::MAX));
    let low = |a: f32, b: f32| if a < b { a } else { b };
    let high = |a: f32, b: f32| if a > b { a } else { b };
    for p in places {
        least = Vec3::new(low(p.x, least.x), low(p.y, least.y), low(p.z, least.z));
        most = Vec3::new(high(p.x, most.x), high(p.y, most.y), high(p.z, most.z));
    }
    (least.sub_s(2.0 * EPS_L), most.add_s(2.0 * EPS_L))
}

/// A bone of a model
#[derive(Clone, Copy, Debug, Default)]
pub struct Bone {
    /// `u16::MAX` for the first one
    pub parent: u16,
    /// `sfRemoveAfterBreak`
    pub vanishes: u16,
}

/// `ReadyForRemove`: whether all bones from `root` on that can be seen (a bit each) may vanish.
pub fn can_vanish(bones: &[Bone], visible: u64, root: u16) -> bool {
    let below_root = |mut bone: usize| {
        // No model has a longer chain than bones.
        for _ in 0..bones.len() {
            if bone == root as usize {
                return true;
            }
            match bones.get(bones[bone].parent as usize) {
                Some(_) => bone = bones[bone].parent as usize,
                None => return false,
            }
        }
        false
    };
    !(0..bones.len()).any(|i| visible.wrapping_shr(i as u32) & 1 != 0 && bones[i].vanishes == 0 && below_root(i))
}

/// `SetAutoRemove`: when the part vanishes. The physics can run faster or slower than the clock.
pub fn vanishes_at(now: u32, time: u32, speed: f32) -> u32 {
    now.wrapping_add(scalar::i_floor(time as f32 / speed) as u32)
}

/// `CPhysicsShellHolder::Hit`: burning does not push who burns.
pub fn is_own_burn(by_itself: bool, has_bone: bool, kind: u32) -> bool {
    by_itself && !has_bone && (kind == BURN || kind == LIGHT_BURN)
}

/// `activate_physic_shell`: an object that is dropped flies ahead. The speed, and where it would be after a
/// second.
pub fn thrown(pose: &Matrix) -> (Vec3, Matrix) {
    let speed = pose.k.mul(2.0).mul(2.0);
    (speed, Matrix { c: pose.c.add(speed), ..*pose })
}

/// `ICFlags`: what an object passes through
pub mod ignores {
    pub const MAP: u32 = 1;
    pub const OBJECTS: u32 = 2;
    pub const PEOPLE: u32 = 4;
}

/// What an object meets
pub mod other {
    pub const MAP: u32 = 0;
    /// Something without a body
    pub const NOTHING: u32 = 1;
    pub const OBJECT: u32 = 2;
    /// The player, a person or a mutant
    pub const ALIVE: u32 = 3;
}

/// `IgnoreCollisionCallback`: two objects pass through each other only if both do that.
pub fn passes(own: u32, other: u32, others: u32) -> bool {
    match other {
        other::MAP => own & ignores::MAP != 0,
        other::ALIVE => own & ignores::PEOPLE != 0,
        other::OBJECT => own & others & ignores::OBJECTS != 0,
        _ => false,
    }
}

/// `CPHCallOnStepCondition::set_time_interval`: the steps of the physics in a time. Time that is over gives
/// steps that are.
pub fn steps_in(time: f32, step: f32) -> u64 {
    scalar::i_ceil(time / step) as i64 as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_below_the_root_has_to_vanish() {
        let bone = |parent, vanishes| Bone { parent, vanishes };
        let bones = [bone(u16::MAX, 0), bone(0, 1), bone(1, 1), bone(0, 0)];
        assert!(can_vanish(&bones, 0b1111, 1));
        assert!(!can_vanish(&bones, 0b1111, 0));
        assert!(can_vanish(&bones, 0b0110, 0));
    }
}
