//! The legs that a model has: `CIKLimbsController::Create`. Its config may say which bones they are.

use super::leg::{Bones, Made};
use super::legs::{Legs, MOST};
use super::shape::{Shape, FOOT, TOE};
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec2, Vec3};
use crate::num::atoi;
use crate::text_and_console::settings::say;
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;

/// `ik_bones`: thigh, calf, foot and toe. People have legs first, and then arms
const USUAL: [&str; MOST] = [
    "bip01_l_thigh,bip01_l_calf,bip01_l_foot,bip01_l_toe0",
    "bip01_r_thigh,bip01_r_calf,bip01_r_foot,bip01_r_toe0",
    "bip01_l_upperarm,bip01_l_forearm,bip01_l_hand,bip01_l_finger0",
    "bip01_r_upperarm,bip01_r_forearm,bip01_r_hand,bip01_r_finger0",
];
const NO_BONE: u16 = u16::MAX;

type Line = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, i32) -> *const c_char;

/// Up to the first one whose bones the model does not have
pub unsafe fn add_all(legs: &mut Legs, model: models::Bones, line: Line) {
    let settings = models::settings(model);
    let config = Config::new(settings, line);
    let count = if settings.is_null() { None } else { Section::new(&config, c"ik").ask_text(c"num_limbs", false) };
    let config = count.is_some().then_some(&config);
    let count = count.map_or(2, |text| MOST.min(atoi(text.to_bytes()) as u16 as usize));
    for id in 0..count {
        if !add(legs, model, id, config) {
            return;
        }
    }
}

unsafe fn add(legs: &mut Legs, model: models::Bones, id: usize, config: Option<&Config>) -> bool {
    let name = CString::new(format!("ik_limb{id}")).unwrap_or_default();
    let settings = config.map(|config| Section::new(config, &name));
    let names = settings.as_ref().map_or(USUAL[id].as_bytes(), |s| s.text(c"bones"));
    let mut names = names.split(|&c| c == b',').map(<[u8]>::trim_ascii);
    let mut bones = [NO_BONE; 4];
    for bone in &mut bones {
        let name = CString::new(names.next().unwrap_or_default()).unwrap_or_default();
        *bone = models::find(model, name.as_ptr());
        if *bone == NO_BONE {
            say(format!("! No IK for limb {id}: the model has no bone [{}]", name.to_string_lossy()));
            return false;
        }
    }

    let mut binds = vec![Matrix::IDENTITY; models::bone_count(model).into()];
    models::binds(model, binds.as_mut_ptr());
    let mut limits = [[Vec2::default(); 3]; 3];
    for (limits, &bone) in limits.iter_mut().zip(&bones) {
        models::limits(model, bone, limits);
    }
    let (mut bone, mut normal, mut direction) = (FOOT, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0));
    if let Some(settings) = &settings {
        if settings.yes(c"align_toe") {
            bone = TOE;
        }
        (normal, direction) = (settings.vec3(c"foot_normal"), settings.vec3(c"foot_direction"));
    }
    let made = Made {
        bones: Bones { hip: bones[0], knee: bones[1], foot: bones[2], toe: bones[3] },
        binds: bones.map(|bone| binds[usize::from(bone)]),
        limits,
        foot: Shape::of(bone, normal, direction),
    };
    legs.add(&made, &corners(model, bones[2]), &corners(model, bones[3]));
    true
}

unsafe fn corners(model: models::Bones, bone: u16) -> Vec<Vec3> {
    unsafe extern "C-unwind" fn one(all: *mut c_void, corner: *const Vec3) {
        (*all.cast::<Vec<Vec3>>()).push(corner.read_unaligned());
    }
    let mut all = Vec::new();
    models::corners(model, bone, one, (&raw mut all).cast());
    all
}

/// Of something wrong with the animation, for the log
pub fn text_or_none(text: *const c_char) -> *const c_char {
    const UNKNOWN: &CStr = c"<unavailable>";
    if text.is_null() { UNKNOWN.as_ptr() } else { text }
}
