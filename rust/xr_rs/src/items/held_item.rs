//! An item in the hands on the screen: how it is held, where it hangs, and where its shots and shells leave it. From
//! `attachable_hud_item` (`src/xrGame/player_hud.cpp`). Its model and what it plays are in [`super::on_screen`].

use super::both_hands::BothHands;
use super::hand_calls::Item;
use super::hand_models::Model;
use super::hands_game::Game;
use super::held::{flag, Measures, Motions};
use super::in_hands::InHands;
use crate::math::{Matrix, Vec3};
use crate::player_hud::{place, turned};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// Of a point without a bone
const NO_BONE: u16 = u16::MAX;
/// Which of the offsets of a weapon is that of the thing mounted on it
const MOUNT: usize = 7;

/// Its place among [`BothHands::items`], if it is mounted on another one
pub const SCOPE: usize = 2;

/// `attachable_hud_item`: C++ sees all but the last ones.
#[repr(C)]
pub struct HeldItem {
    pub measures: Measures,
    /// How it lies in the hand
    pub offset: Matrix,
    pub place: Matrix,
    pub place_before: Matrix,
    /// The frame in which it was last placed
    pub frame: u32,
    /// 0 right hand, 1 left hand, 2 on the item in the right hand
    pub at: u16,
    /// The config says which cases fly from it, or none.
    pub has_shells: bool,
    pub owner: Item,
    pub state: *mut InHands,
    /// `IKinematicsAnimated` and its `IKinematics`
    pub model: Model,
    pub bones: *mut c_void,
    section_text: *const c_char,
    /// Null for none
    shells_text: *const c_char,
    pub motions: *const Motions,
    pub(super) game: Option<&'static Game>,
    /// What the texts point to
    section: CString,
    pub(super) shells: Option<CString>,
}

// The header says the same.
const _: () = assert!(core::mem::offset_of!(HeldItem, game) == 808 && core::mem::offset_of!(HeldItem, place_before) == 680);

/// `firedeps`: where shots, their smoke and shells begin
#[repr(C)]
pub struct Points {
    pub particles: Matrix,
    pub muzzle: Vec3,
    pub muzzle_2: Vec3,
    pub dir: Vec3,
    pub shells: Vec3,
    pub silencer: Vec3,
}

/// Where an item hangs on a bone of a hand: `calc_transform`
pub fn hang(hand: &Matrix, bone: &Matrix, offset: &Matrix) -> Matrix {
    hand.mul(bone).mul_43(offset)
}

impl HeldItem {
    pub fn new() -> HeldItem {
        HeldItem {
            measures: Measures::default(),
            offset: Matrix::IDENTITY,
            place: Matrix::IDENTITY,
            place_before: Matrix::IDENTITY,
            frame: u32::MAX,
            at: 0,
            has_shells: false,
            owner: null_mut(),
            state: null_mut(),
            model: null_mut(),
            bones: null_mut(),
            section_text: null(),
            shells_text: null(),
            motions: null(),
            game: None,
            section: CString::default(),
            shells: None,
        }
    }

    pub(super) fn name(&mut self, section: &CStr, shells: Option<CString>) {
        (self.section, self.shells) = (section.to_owned(), shells);
        self.section_text = self.section.as_ptr();
        self.shells_text = self.shells.as_ref().map_or(null(), |shells| shells.as_ptr());
    }

    pub fn section<'a>(&self) -> &'a CStr {
        // SAFETY: the text goes with the item, which nobody deletes while he asks.
        unsafe { super::hand_models::text(self.section_text) }
    }

    /// `CHUDState` of the owner
    pub fn state<'a>(&self) -> &'a InHands {
        // SAFETY: the owner outlives it.
        unsafe { &*self.state }
    }

    fn lie(&mut self, hands: &BothHands) {
        let [at, turn] = if hands.tool.on { hands.tool.item } else { self.measures.item_attach };
        self.offset = place(turn, at);
    }

    /// The hands have moved: it goes with a bone of its hand.
    pub fn follow(&mut self, hands: &BothHands, bone: &Matrix, frame: u32) {
        self.lie(hands);
        self.place_before = self.place;
        self.place = hang(&hands.place[usize::from(self.at != 0)], bone, &self.offset);
        self.frame = frame;
    }

    /// The same for what is mounted on `main`
    pub fn follow_item(&mut self, hands: &BothHands, main: &HeldItem) {
        self.lie(hands);
        let [at, turn] = if hands.tool.on { hands.tool.offsets.map(|o| o[MOUNT]) } else { main.measures.hands_offset.map(|o| o[MOUNT]) };
        self.place = main.place.mul_43(&turned(turn, at));
    }

    /// The size of what is mounted on it
    pub fn scale_of_mounted(&self, hands: &BothHands) -> f32 {
        if hands.tool.on { hands.tool.scale } else { self.measures.attach_scale }
    }

    /// Only what the config names changes in `to`. `bone` gives a bone of the item's model.
    pub fn points(&self, hands: &BothHands, to: &mut Points, mut bone: impl FnMut(u16) -> Matrix) {
        let m = &self.measures;
        let tool = hands.tool.on.then_some(&hands.tool.points);
        let dir = tool.map_or(m.fire_direction, |t| t[1][0]);
        let mut on_bone = |id: u16, point: Vec3| self.place.transform_tiny(bone(id).transform_tiny(point));

        if m.flags & flag::FIRE_POINT != 0 {
            let (k, j, i) = self.place.transform_dir(dir).orthonormal_basis_normalized();
            to.particles = Matrix::from_axes(i, j, k, Vec3::ZERO);
            to.muzzle = on_bone(m.fire_bone, tool.map_or(m.fire_point, |t| t[0][0]));
            // The C++ forgot to turn it once it had seen to the silencer.
            to.dir = dir;
            to.silencer = on_bone(m.fire_bone_silencer, tool.map_or(m.fire_point_silencer, |t| t[0][0]));
        }
        if m.flags & flag::FIRE_POINT_2 != 0 {
            to.muzzle_2 = on_bone(m.fire_bone_2, tool.map_or(m.fire_point_2, |t| t[0][1]));
            to.dir = dir;
        }
        if m.flags & flag::SHELL_POINT != 0 && m.shell_bone != NO_BONE {
            to.shells = on_bone(m.shell_bone, tool.map_or(m.shell_point, |t| t[1][1]));
        }
    }
}

impl Drop for HeldItem {
    fn drop(&mut self) {
        if let Some(game) = self.game {
            game.drop_model(self.model);
        }
    }
}

impl Default for HeldItem {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_mounted_lies_on_the_main_item() {
        let hands = BothHands::new();
        let mut main = HeldItem::new();
        main.measures.hands_offset[0][MOUNT] = Vec3::new(0.0, 1.0, 0.0);
        let bone = Matrix { c: Vec3::new(3.0, 0.0, 0.0), ..Matrix::IDENTITY };
        main.follow(&hands, &bone, 5);
        assert_eq!((main.place.c, main.place_before.c, main.frame), (bone.c, Vec3::ZERO, 5));
        let mut scope = HeldItem::new();
        scope.follow_item(&hands, &main);
        assert_eq!((scope.place.c, scope.frame), (Vec3::new(3.0, 1.0, 0.0), u32::MAX));
    }

    #[test]
    fn only_points_with_a_bone_change() {
        let hands = BothHands::new();
        let mut item = HeldItem::new();
        item.measures.flags = flag::FIRE_POINT_2 | flag::SHELL_POINT;
        item.measures.shell_bone = NO_BONE;
        item.measures.fire_point_2 = Vec3::new(0.0, 0.0, 2.0);
        let far = Vec3::new(9.0, 9.0, 9.0);
        let mut p = Points { particles: Matrix::IDENTITY, muzzle: far, muzzle_2: far, dir: far, shells: far, silencer: far };
        item.points(&hands, &mut p, |_| Matrix::IDENTITY);
        assert_eq!([p.muzzle, p.muzzle_2, p.shells, p.dir], [far, Vec3::new(0.0, 0.0, 2.0), far, Vec3::ZERO]);
    }
}
