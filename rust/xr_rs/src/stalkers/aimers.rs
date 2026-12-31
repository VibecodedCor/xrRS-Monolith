//! How his bones have to turn at once so that they, or his weapon, point at something: `aimers_*.cpp`. The sums are in
//! [`crate::rules::aim`].
//!
//! Each bone turns a part of the way, and the next ones do the rest. So a second channel plays the same as the first one, or the
//! motion that comes, and each bone is looked at there while those before it are turned already.

use super::looks::Aim;
use crate::graphics::hands::{self as models, Bones, Callback, Instance, Tie};
use crate::math::{Matrix, Vec3, EPS};
use crate::rules::aim::{aim_at, aim_weapon, part_of, to_local, WeaponPose};
use core::ffi::{c_char, c_void};
use core::ptr::{null, null_mut};

/// `MAX_PARTS`, and `SAMPLE_SPF`
const PARTS: u16 = 5;
const SAMPLE: f32 = 1.0 / 30.0;
const CHANNEL: u8 = 1;

/// `XrRsAimer`: who aims, and by which bones
#[repr(C)]
pub struct Aimer {
    pub(super) bones: Bones,
    /// Where the motion that moves him has begun, or where he is
    pub(super) start: Matrix,
    pub(super) motion: *const c_char,
    /// What moves him fades in, so its root stays.
    pub(super) keeps_root: bool,
    pub(super) spine: *const c_char,
    pub(super) shoulder: *const c_char,
    pub(super) head: *const c_char,
    /// Of the weapon, whose place is in its config
    pub(super) right: *const c_char,
    pub(super) left: *const c_char,
    pub(super) position: Vec3,
    pub(super) orientation: Vec3,
    pub(super) fire_point: Vec3,
}

const _: () = assert!(size_of::<Aimer>() == 168);

/// Turns a bone and leaves it where it is.
unsafe extern "C-unwind" fn turn(bone: *mut Instance) {
    let (now, _) = Instance::matrices(bone);
    let rotation = Instance::tie(bone).whom.cast::<Matrix>().read_unaligned();
    let before = now.read_unaligned();
    now.write_unaligned(Matrix { c: before.c, ..rotation.mul_43(&before) });
}

impl Aimer {
    pub(super) const NONE: Aimer = Aimer {
        bones: null_mut(),
        start: Matrix::IDENTITY,
        motion: null(),
        keeps_root: false,
        spine: null(),
        shoulder: null(),
        head: null(),
        right: null(),
        left: null(),
        position: Vec3::ZERO,
        orientation: Vec3::ZERO,
        fire_point: Vec3::ZERO,
    };

    /// `fill_bones`: where these bones are before `start`, if only the second channel counts
    unsafe fn look<const N: usize>(&self, at_start: bool, ids: [u16; N]) -> [Matrix; N] {
        let (bones, moves) = (self.bones, models::moves(self.bones));
        let root = models::root(bones);
        let mut before = Tie { kind: 0, call: None, whom: core::ptr::null_mut(), overwrites: false };
        models::tie_of(bones, root, &mut before);
        if !self.keeps_root {
            models::tie_as(bones, root, &Tie { kind: models::CUSTOM, call: None, whom: core::ptr::null_mut(), overwrites: false });
        }
        if at_start {
            for part in 0..PARTS {
                for i in 0..models::blend_count(moves, part.into()) {
                    let blend = models::blend(moves, part.into(), i);
                    let same = models::play_beside(moves, part, (*blend).motion_id, true, CHANNEL);
                    if !same.is_null() {
                        *same = *blend;
                        (*same).channel = CHANNEL;
                    }
                }
            }
        } else {
            let motion = models::any_motion(moves, self.motion);
            for part in 0..PARTS {
                let blend = models::play_beside(moves, part, motion, false, CHANNEL);
                if !blend.is_null() {
                    (*blend).time_current = (*blend).time_total - (SAMPLE + EPS);
                }
            }
        }
        let found = ids.map(|bone| {
            let mut here = Matrix::IDENTITY;
            models::alone(bones, bone, 1 << CHANNEL, false, &mut here);
            here
        });
        for part in 0..PARTS {
            models::close(moves, part, 1 << CHANNEL);
        }
        models::tie_as(bones, root, &Tie { kind: models::CUSTOM, overwrites: false, ..before });
        found
    }

    /// Does something while a bone is turned.
    unsafe fn turned<R>(&self, bone: u16, rotation: &mut Matrix, then: impl FnOnce() -> R) -> R {
        let mut before = Tie { kind: 0, call: None, whom: core::ptr::null_mut(), overwrites: false };
        models::tie_of(self.bones, bone, &mut before);
        let turn: Callback = turn;
        models::tie_as(self.bones, bone, &Tie { kind: models::CUSTOM, call: Some(turn), whom: (&raw mut *rotation).cast::<c_void>(), overwrites: false });
        let result = then();
        models::tie_as(self.bones, bone, &Tie { kind: models::CUSTOM, overwrites: false, ..before });
        result
    }

    /// `aimers::bone`: spine and shoulders turn the head there.
    unsafe fn with_head(&self, aim: &mut Aim) {
        let [spine, shoulder, head] = [self.spine, self.shoulder, self.head].map(|name| models::find(self.bones, name));
        let (at_start, target) = (aim.at_start != 0, aim.target);
        let one = |bone: u16| {
            let [bone, head] = self.look(at_start, [bone, head]).map(|local| self.start.mul_43(&local));
            to_local(&self.start, &aim_at(target, bone.c, head.c, head.k))
        };
        let mut first = part_of(&one(spine), 1.0 / 2.0);
        let second = self.turned(spine, &mut first, || part_of(&one(shoulder), 1.0));
        // The head itself turns no more, but the sums of nothing are not always nothing.
        let third = to_local(&self.start, &Matrix::IDENTITY);
        aim.turned = [first, second, third];
    }

    /// `aimers::weapon`: spine and shoulders turn the weapon there.
    unsafe fn with_weapon(&self, aim: &mut Aim) {
        let [spine, shoulder, right, left] = [self.spine, self.shoulder, self.right, self.left].map(|name| models::find(self.bones, name));
        let (at_start, target) = (aim.at_start != 0, aim.target);
        let one = |bone: u16| {
            let [bone, right, left] = self.look(at_start, [bone, right, left]);
            aim_weapon(&WeaponPose {
                start: self.start,
                left,
                right,
                position: self.position,
                orientation: self.orientation,
                fire_point: self.fire_point,
                bone: self.start.mul_43(&bone).c,
                target,
            })
        };
        let mut first = part_of(&one(spine), 0.5);
        let second = self.turned(spine, &mut first, || one(shoulder));
        aim.turned[..2].copy_from_slice(&[first, second]);
    }
}

/// # Safety
/// He must have a model with these bones.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_aimer_turn(aimer: &Aimer, aim: &mut Aim) {
    if aim.with_head != 0 {
        aimer.with_head(aim)
    } else {
        aimer.with_weapon(aim)
    }
}
