//! What C++ and scripts ask of the player: `CActor` in `src/xrGame/Actor.h`. `it` is the object that [`super::whole`] keeps.

use crate::items::on_screen::Hands;
use super::{Played, Player};
use crate::math::{Matrix, Vec3};
use crate::object::Object;
use crate::rules::ffi::exports;
use core::ffi::c_void;

type It = *mut Played;

exports! {
    /// The classes before the player's are made.
    fn xr_rs_player_begins(it: It) { Player(it).begins() }
    /// The keys are theirs now.

    // ---- keys and the camera ----

    /// They see their hands: `HUDview`.
    fn xr_rs_player_looks_out(it: It) -> bool { Player(it).looks_out() }
    fn xr_rs_player_takes_camera(it: It, which: u32) { Player(it).takes_camera(which as usize) }
    /// The camera of their death or of a script comes, or goes.
    fn xr_rs_player_follows(it: It, on: bool) -> *mut c_void {
        if on {
            Player(it).follows_death();
        } else {
            Player(it).follows_death_no_longer();
        }
        (*it).death_view.cast()
    }

    // ---- weapons ----

    fn xr_rs_player_aims(it: It, from: &mut Vec3, dir: &mut Vec3) { (*from, *dir) = Player(it).aims() }
    /// Of a player without an outfit that has its own
    fn xr_rs_hands_load_default() {
        if let Some(hands) = Hands::now() {
            hands.load_default();
        }
    }
    fn xr_rs_player_night_vision(it: It, on: bool, with_sounds: bool, tells: bool) { Player(it).night_vision(on, with_sounds, tells) }
    fn xr_rs_player_lowers(it: It, on: bool) { Player(it).lowers(on) }
    fn xr_rs_player_hides_weapons(it: It, slots: u16, on: bool) { Player(it).hides_weapons(slots, on) }

    // ---- where they are ----

    fn xr_rs_player_is_put_as(it: It, to: &Matrix) { Player(it).is_put_as(to) }

    // ---- how they look ----

    fn xr_rs_player_gets_look(it: It) { Player(it).gets_look() }
    fn xr_rs_player_flinches(it: It, percent: f32, dir: &Vec3, bone: u16) { Player(it).flinches(percent, dir, bone) }
}
