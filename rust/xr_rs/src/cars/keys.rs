//! What keys do in a car, whoever presses them: the player or a script that drives it. `CCar::OnKeyboardPress`,
//! `OnKeyboardRelease`, `bfAssignMovement` and `bfAssignObject`.
//!
//! How the car drives then is in [`super`], and what keys do in a car that flies in [`crate::vehicles::drones`].

use crate::scripts::ordered::Part;
use crate::scripts::orders::Order;
use super::life::watch;
use super::{doors, model, act, is_door, turn_found_door, turn_light, Car, Key, What};
use crate::game_settings::{flags::AF_AIM_TOGGLE, psActorFlags};
use crate::graphics::hands as models;
use crate::vehicles::car_gun::{FIRES, IS_ON};
use crate::vehicles::drones::Then;
use crate::player::Player;
use core::ffi::c_char;

/// The actions that have a meaning in a car: `EGameActions`, which `src/xrGame/xr_rs_vehicles.cpp` compares
pub mod action {
    pub const JUMP: u32 = 4;
    pub const CROUCH: u32 = 5;
    pub const ACCEL: u32 = 6;
    pub const SPRINT: u32 = 7;
    pub const FORWARD: u32 = 8;
    pub const BACK: u32 = 9;
    pub const LEFT: u32 = 10;
    pub const RIGHT: u32 = 11;
    pub const LEFT_LOOKOUT: u32 = 12;
    pub const RIGHT_LOOKOUT: u32 = 13;
    /// The next two belong to the other two cameras.
    pub const CAMERA_1: u32 = 14;
    pub const CAMERA_3: u32 = 16;
    pub const CAMERA_IN: u32 = 17;
    pub const CAMERA_OUT: u32 = 18;
    pub const TORCH: u32 = 19;
    pub const DETECTOR: u32 = 21;
    pub const FIRE: u32 = 30;
    pub const ZOOM: u32 = 31;
    pub const GUN: u32 = 35;
    /// `kLEFT`, `kRIGHT`, `kUP`, `kDOWN` come before this one.
    pub const FIRST_AFTER_ARROWS: u32 = 4;
}
use action::*;

/// `OnKeyboardPress`, `OnKeyboardRelease`
pub unsafe fn press(c: *mut Car, action: u32, down: bool) {
    if !(*c).me.object.is_local() {
        return;
    }
    (*c).sight.press(action, down, psActorFlags.get() & AF_AIM_TOGGLE != 0);
    if let Some(drone) = &mut (*c).drone {
        match drone.press(action, down) {
            Then::Nothing => {}
            Then::SwitchEngine => act(c, What::SwitchEngine),
            Then::Watch(camera) => watch(c, camera),
        }
        return;
    }
    drive(c, action, down);
}

/// `OnKeyboardHold`: some keys move the camera as long as they are down.
pub unsafe fn hold(c: *mut Car, action: u32) {
    let moves = matches!(action, 0..FIRST_AFTER_ARROWS | CAMERA_IN | CAMERA_OUT);
    if moves && (*c).me.object.is_local() && (*c).drone.is_none() {
        (&(*c).cameras)[(*c).watches as usize].move_by(action);
    }
}

/// A key goes down or up in a car that drives.
unsafe fn drive(c: *mut Car, action: u32, down: bool) {
    let steers = |key: Key, to: f32| {
        super::press(c, key, down);
        if let Some(player) = (*c).player() {
            if let Some(player) = Player::of(player) {
                player.steers(if down { to } else { 0.0 });
            }
        }
    };
    match action {
        FORWARD => super::press(c, Key::Forward, down),
        BACK => super::press(c, Key::Back, down),
        RIGHT => steers(Key::Right, 1.0),
        LEFT => steers(Key::Left, -1.0),
        JUMP => super::press(c, Key::Space, down),
        FIRE => (*c).act_gun(FIRES, down),
        _ if !down => (),
        CAMERA_1..=CAMERA_3 => watch(c, action - CAMERA_1),
        ACCEL => act(c, What::GearUp),
        CROUCH => act(c, What::GearDown),
        DETECTOR => act(c, What::SwitchEngine),
        TORCH => act(c, What::SwitchLights),
        GUN => {
            let on = (&(*c).gun).as_ref().is_some_and(|gun| gun.is_on);
            (*c).act_gun(IS_ON, !on);
        }
        _ => (),
    }
}

// ---- scripts ----

/// `CScriptMovementAction::EInputKeys`, which `src/xrGame/xr_rs_vehicles.cpp` compares
const ON: u32 = 1 << 8;
const OFF: u32 = 1 << 9;
/// `MonsterSpace::eObjectActionActivate`
const ACTIVATE: u32 = 16;
/// Its keys, in the order in which they are pressed
const KEYS: [(u32, u32); 7] =
    [(1 << 1, FORWARD), (1 << 2, BACK), (1 << 3, LEFT), (1 << 4, RIGHT), (1 << 5, ACCEL), (1 << 6, CROUCH), (1 << 7, JUMP)];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    action: u32,
    down: bool,
}

/// Every key that a script holds or lets go. While it says how fast the car shall be, that is what brakes and steers, and these keys
/// must not undo it.
fn pressed(input: u32, keeps_speed: bool) -> impl Iterator<Item = Press> {
    let keys = KEYS.into_iter().filter(move |k| !(keeps_speed && matches!(k.1, BACK | LEFT | RIGHT)));
    keys.map(move |(bit, action)| Press { action, down: input & bit != 0 })
}

/// `bfAssignMovement`, `bfAssignObject`: how it follows these parts of a script's order.
pub(crate) unsafe fn follows(c: *mut Car, part: Part, order: &mut Order) {
    if part == Part::Move {
        if !order.go.is_done {
            obeys(c, order.go.keys as u32);
        }
        return;
    }
    let with = &mut order.object;
    let bone = with.bone.text().0;
    with.is_done = with.is_done || *bone == 0 || handles(c, bone, (with.action as u32).wrapping_sub(ACTIVATE));
}

/// A script holds these keys, and may turn the engine on or off.
unsafe fn obeys(c: *mut Car, input: u32) {
    for key in pressed(input, (*c).keeps_speed) {
        press(c, key.action, key.down);
    }
    if input & ON != 0 {
        act(c, What::StartEngine);
    }
    if input & OFF != 0 {
        act(c, What::StopEngine);
    }
}

/// A script does something with a door or a light. `goal` counts from [`ACTIVATE`]: open or turn on, close or
/// turn off, switch, anything else. True if there is nothing left to do for it
unsafe fn handles(c: *mut Car, bone: *const c_char, goal: u32) -> bool {
    let bone = models::find(model(c), bone);
    if !is_door(c, bone) {
        return turn_light(c, bone, [1, 0, 2].get(goal as usize).copied().unwrap_or(3));
    }
    let turns = match goal {
        0 => turn_found_door(c, bone, doors::What::Open),
        1 => turn_found_door(c, bone, doors::What::Close),
        2 => turn_found_door(c, bone, doors::What::Switch),
        _ => false,
    };
    !turns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_that_sets_the_speed_does_not_steer_with_keys() {
        let all: Vec<_> = pressed(1 << 1 | 1 << 7, false).collect();
        assert_eq!(all.len(), 7);
        assert_eq!((all[0], all[6]), (Press { action: FORWARD, down: true }, Press { action: JUMP, down: true }));
        assert!(all[1..6].iter().all(|k| !k.down));
        let fewer: Vec<_> = pressed(!0, true).map(|k| k.action).collect();
        assert_eq!(fewer, [FORWARD, ACCEL, CROUCH, JUMP]);
    }
}
