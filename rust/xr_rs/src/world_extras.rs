//! Small rules of the world and the player. Port of the decisions and sums of
//! `src/xrGame/weaponBM16.cpp` (double-barrelled guns) and `Actor_Weapon.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

/// Of the player's state: 1 jumps, 2 crouches, 4 falls, 8 sprints
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_extras_moves(state: u32) -> u32 {
    const JUMP: u32 = 1 << 7;
    const CROUCH: u32 = 1 << 4;
    const FALL: u32 = 1 << 8;
    const SPRINT: u32 = 1 << 12;
    [JUMP, CROUCH, FALL, SPRINT].iter().enumerate().fold(0, |moves, (i, bit)| moves | ((state & bit != 0) as u32) << i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves() {
        assert_eq!(xr_rs_extras_moves(1 << 12 | 1 << 4), 10);
    }
}
