//! Dogs: what one does that has nothing to do, when it jumps, and how soon it looks for a new path: `CAI_Dog`

use crate::math::Vec3;
use crate::mutants::fight::whole;
use core::ffi::CStr;

/// `get_current_animation`: what it does when it has nothing to do, how it sits, lies and eats
const MOTIONS: [&CStr; 17] = [
    c"stand_idle_1",
    c"stand_idle_smelling_up_0",
    c"stand_idle_smelling_down_0",
    c"stand_idle_smelling_look_around_0",
    c"stand_idle_dig_ground_0",
    c"stand_idle_howl_0",
    c"stand_growl_idle_0",
    c"stand_idle_shake_0",
    c"stand_sit_down_0",
    c"sit_idle_0",
    c"sit_idle_1",
    c"sit_idle_2",
    c"sit_stand_up_0",
    c"sit_lie_down_0",
    c"lie_to_sit_0",
    c"stand_eat_0",
    c"stand_threaten_0",
];
const DIGS: u32 = 4;
const HOWLS: u32 = 5;

/// One of [`MOTIONS`]
pub fn motion(which: u32) -> &'static CStr {
    MOTIONS.get(which as usize).unwrap_or(&MOTIONS[0])
}

/// `random_anim`: it howls at night.
pub fn rests(factor: u32, hour: u32, roll: impl Fn(i32) -> u32) -> u32 {
    if factor > roll(100) {
        return if hour <= 6 || hour >= 21 { HOWLS } else { DIGS };
    }
    roll(4)
}

/// `can_use_agressive_jump`: at whoever is that much higher than itself
pub fn jumps_up(at: f32, enemy: f32, is_player_jumping: bool) -> bool {
    enemy - at > if is_player_jumping { 0.8 + 0.8 } else { 0.8_f32 }
}

/// `get_attack_rebuild_time`: in ms, until a new path to the enemy
pub fn new_path(enemy: Vec3, at: Vec3) -> u32 {
    whole(25.0 * enemy.distance_to(at)).wrapping_add(100)
}
