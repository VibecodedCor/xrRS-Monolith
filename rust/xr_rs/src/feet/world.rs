//! What the legs ask: the model, its animations and the level.

use super::ground::Found;
use super::leg::{Bone, Bones};
use super::marks::Playing;
use crate::graphics::hands::{self as models, Blend, Instance, Moves, Tie, CUSTOM};
use crate::math::random::Shared;
use crate::math::Matrix;
use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};

/// An animation that plays, or has played: only [`World::playing`] says whether there still is one.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animation(pub(super) *const Blend);

// Only passed on.
unsafe impl Send for Animation {}

impl Animation {
    pub const NONE: Animation = Animation(core::ptr::null());

    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

/// What somebody plays. Scripts and the game begin with another one while the bones are worked out on another thread.
#[derive(Debug, Default)]
pub struct Played(AtomicPtr<Blend>);

impl Played {
    pub fn now(&self) -> Animation {
        Animation(self.0.load(Relaxed))
    }
    pub fn begin(&self, animation: Animation) {
        self.0.store(animation.0.cast_mut(), Relaxed);
    }
    /// Nothing, unless another one has begun since
    pub fn end(&self, animation: Animation) {
        _ = self.0.compare_exchange(animation.0.cast_mut(), core::ptr::null_mut(), Relaxed, Relaxed);
    }
}

/// `XrRsLegsFrame`: the time, the object and the console variables
#[repr(C)]
pub struct Frame {
    pub object: Matrix,
    pub now_ms: u32,
    pub frame_ms: u32,
    pub now: f32,
    pub frame: f32,
    pub paused: bool,
    /// It is the player, and the camera is in the head.
    pub is_eye: bool,
    /// `ik_allign_free_foot`, `ik_blend_free_foot`, `ik_local_blending`, `ik_collide_blend`
    pub align_free: bool,
    pub blend_free: bool,
    pub local_blending: bool,
    pub collide_blend: bool,
    /// `print_ik_warnings`
    pub warns: bool,
    /// `ik_shift_object`: the body goes up and down with the legs.
    pub shifts: bool,
    pub(super) random: *const Shared,
}

impl Frame {
    pub fn random(&self) -> &Shared {
        // SAFETY: C++ gives `::Random`, which is always there.
        unsafe { &*self.random }
    }
}

/// What a ray meets in the level. False if that is nothing
pub type Ray = unsafe extern "C-unwind" fn(who: *mut c_void, ray: *mut Found) -> bool;

/// Somebody who stands there. The bones are worked out just now, so that their lock is held.
pub struct World {
    model: models::Bones,
    moves: Moves,
    /// `CGameObject`, for the ray, which does not meet it
    who: *mut c_void,
    ray: Ray,
}

/// All bits of the channels
const ALL: u8 = u8::MAX;

// SAFETY of all: the model is there for the whole call, and `bones` are its own.
impl World {
    /// # Safety
    /// `model` has motions, and stays as long as this. `ray` takes `who`.
    pub unsafe fn new(model: models::Bones, who: *mut c_void, ray: Ray) -> World {
        World { model, moves: models::moves(model), who, ray }
    }
    /// What `leg` hears of an animation
    pub fn playing(&self, blend: Animation, leg: u32) -> Playing {
        let mut out = Playing::default();
        unsafe {
            // Before anybody looks into it: it may be gone.
            if models::has_blend(self.moves, blend.0) {
                out.look(self.moves, &*blend.0, leg);
            }
        }
        out
    }
    /// The pose of a bone in the object
    pub fn pose(&self, bone: u16) -> Matrix {
        unsafe { *models::bone(self.model, bone) }
    }
    /// The pose of the bone above, and the bind pose of this one
    pub fn hip(&self, bone: u16) -> (Matrix, Matrix) {
        unsafe { (self.pose(models::parent(self.model, bone)), *models::bind(self.model, bone)) }
    }
    /// The pose that the animation gives a bone, without what feet have made of it
    pub fn animated(&self, bone: u16) -> Matrix {
        const FIRST: u8 = 1;
        let mut out = Matrix::IDENTITY;
        unsafe { models::alone(self.model, bone, FIRST, false, &mut out) };
        out
    }
    /// Foot and toe when the animations have gone on for so long
    pub fn later(&self, bones: &Bones, time: f32) -> (Matrix, Matrix) {
        const LEGS: u32 = 0;
        let mut found = [Matrix::IDENTITY; 2];
        unsafe {
            let playing = (0..models::blend_count(self.moves, LEGS)).map(|i| models::blend(self.moves, LEGS, i));
            let before: Vec<(*mut Blend, Blend)> = playing.map(|blend| (blend, *blend)).collect();
            for &(blend, _) in &before {
                if models::go_on_alone(blend, time) {
                    (*blend).amount = 0.0;
                }
            }
            let first = (&raw mut found).cast::<Matrix>();
            let tied = [bones.foot, bones.toe].map(|bone| (bone, self.tied(bone)));
            for (i, (bone, _)) in tied.iter().enumerate() {
                models::tie(self.model, *bone, CUSTOM, take_matrix, first.add(i).cast(), false);
            }
            models::alone(self.model, bones.toe, ALL, false, &mut Matrix::IDENTITY.clone());
            self.give_back(&tied);
            for (blend, was) in before {
                *blend = was;
            }
        }
        (found[0], found[1])
    }
    /// Whether a ray meets something, and what
    pub fn ray(&self, ray: &mut Found) -> bool {
        unsafe { (self.ray)(self.who, ray) }
    }
    /// Works the bones of a leg out again with these angles in its joints
    pub fn bend(&self, bones: &Bones, angles: &[f32; 7]) {
        let [hip, x, y, knee, foot, foot_x, foot_y] = *angles;
        let joints = [(bones.hip, [hip, x, y], false), (bones.knee, [knee, 0.0, 0.0], true), (bones.foot, [foot, foot_x, foot_y], false)];
        unsafe {
            let tied = joints.map(|(bone, ..)| (bone, self.tied(bone)));
            let mut bent = joints.map(|(bone, angles, is_knee)| {
                Bent { model: self.model, above: models::parent(self.model, bone), bone: Bone::new(*models::bind(self.model, bone), angles, is_knee) }
            });
            let first = bent.as_mut_ptr();
            for (i, (bone, ..)) in joints.iter().enumerate() {
                models::tie(self.model, *bone, CUSTOM, bend_bone, first.add(i).cast(), true);
            }
            models::branch(self.model, bones.hip, models::bone(self.model, models::parent(self.model, bones.hip)));
            self.give_back(&tied);
        }
    }
    unsafe fn tied(&self, bone: u16) -> Tie {
        let mut tie = Tie { kind: 0, call: None, whom: core::ptr::null_mut(), overwrites: false };
        models::tie_of(self.model, bone, &mut tie);
        tie
    }
    unsafe fn give_back(&self, tied: &[(u16, Tie)]) {
        for (bone, tie) in tied {
            models::tie_as(self.model, *bone, tie);
        }
    }

    /// All bones go up by `up`, while nobody moves the root by hand.
    pub fn shift(&self, up: Option<f32>, then: impl FnOnce()) {
        unsafe {
            let root = models::root(self.model);
            let tie = self.tied(root);
            models::tie_as(self.model, root, &Tie { call: None, overwrites: true, ..tie });
            if let Some(up) = up {
                self.move_bones(up);
            }
            then();
            models::tie_as(self.model, root, &tie);
        }
    }
    unsafe fn move_bones(&self, up: f32) {
        let count = models::bone_count(self.model);
        for bone in 0..count {
            (*models::bone(self.model, bone)).c.y += up;
        }
        for bone in 0..count {
            models::call(self.model, bone);
            (*models::bone_drawn(self.model, bone)).c.y += up;
        }
    }
}

/// Where a bone is, for who is told as `callback_param`
unsafe extern "C-unwind" fn take_matrix(bone: *mut Instance) {
    *(*bone).callback_param().cast::<Matrix>() = *(*bone).transform();
}

/// A bone of a leg with new angles in its joint
struct Bent {
    model: models::Bones,
    above: u16,
    bone: Bone,
}

unsafe extern "C-unwind" fn bend_bone(bone: *mut Instance) {
    let bent = &mut *(*bone).callback_param().cast::<Bent>();
    bent.bone.parent = *models::bone(bent.model, bent.above);
    bent.bone.decide();
    Instance::put(bone, &bent.bone.pose);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_has_ended_is_forgotten() {
        let (one, other) = (Animation(8 as *const Blend), Animation(16 as *const Blend));
        let played = Played::default();
        assert!(played.now().is_null());
        played.begin(one);
        played.begin(other); // on another thread, while the end of the first is found
        played.end(one);
        assert_eq!(played.now(), other);
        played.end(other);
        assert!(played.now().is_null());
    }
}
