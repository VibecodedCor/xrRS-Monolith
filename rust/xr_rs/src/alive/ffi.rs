//! The C interface, declared for C++ in `src/xrGame/xr_rs_being.h`. `C-unwind`: what C++ is asked runs callbacks of bones.

use super::spots::{Search, Shapes, Spot};
use super::{traces, Being};
use crate::condition::{xr_rs_condition_load, xr_rs_condition_save, Condition};
use crate::configs::log;
use crate::engine_device::data;
use crate::graphics::hands as models;
use crate::graphics::model::Visual;
use crate::graphics::settings::{heat_vision_cooldown, heat_vision_cooldown_time};
use crate::hit::Blow;
use crate::materials::Meeting;
use crate::math::Vec3;
use crate::net_packet::NetPacket;
use crate::object::{Living, Object};
use crate::rules::ffi::exports;
use crate::whole::everybody;
use core::ffi::{c_char, c_void, CStr};

impl Living {
    pub(crate) unsafe fn new() -> Living {
        Living { being: Box::into_raw(Box::new(Being::new((*data()).time.global_ms))), condition: Box::into_raw(Box::new(Condition::new())) }
    }
    pub(crate) unsafe fn free(&self) {
        drop((Box::from_raw(self.being), Box::from_raw(self.condition)));
    }
}

exports! {
    fn xr_rs_mortal_new() -> Living { Living::new() }
    fn xr_rs_mortal_free(living: &Living) { living.free() }

    // ---- what happens to it ----

    fn xr_rs_mortal_reads_again(it: Object, section: *const c_char) { it.as_living().reads_again(CStr::from_ptr(section)) }
    fn xr_rs_mortal_reads_material(it: Object, section: *const c_char) { it.as_living().reads_material(CStr::from_ptr(section)) }
    fn xr_rs_mortal_is_killed(it: Object, who: u16, anyway: bool) { it.as_living().is_killed(who, anyway) }
    fn xr_rs_mortal_changes_team(it: Object, team: i32, squad: i32, group: i32) { it.as_living().changes_team([team, squad, group]) }

    // ---- how it looks to others ----

    /// Of `OnChangeVisual`
    fn xr_rs_mortal_looks_else(it: Object) {
        if let Some(look) = it.visual().cast::<Visual>().as_ref() {
            look.is_hot(true);
        }
        // Other threads may use the being at the same time.
        (*&raw const (*it.as_living().being).spots).forget()
    }
    /// `GetHotness`
    fn xr_rs_mortal_hotness(it: Object) -> f32 {
        let body = it.as_living();
        (*body.being).hotness(heat_vision_cooldown.get() != 0, body.is_alive(), (*data()).time.global_ms, heat_vision_cooldown_time.get())
    }

    // ---- the ground ----

    fn xr_rs_mortal_begins_on_ground(it: Object) { it.as_living().begins_on_ground() }
    fn xr_rs_mortal_looks_at_ground(it: Object) -> *const Meeting { it.as_living().looks_at_ground() }

    // ---- saved ----

    fn xr_rs_mortal_saves(it: Object, to: *mut NetPacket) {
        assert!(xr_rs_condition_save(it.as_living().condition, to) != 0, "NET_Packet overflow: write exceeds 16 KB packet limit");
    }
    /// How many bytes it has read
    fn xr_rs_mortal_loads(it: Object, data: *const c_void, length: i32) -> u32 {
        let mut ended = 0;
        let read = xr_rs_condition_load(it.as_living().condition, data.cast(), length.max(0) as u32, 1, &mut ended);
        if ended != 0 {
            log(&[b"! The saved condition of [", it.name().text(), b"] ends too early. What is missing is taken as 0."].concat());
        }
        read
    }

    // ---- spots ----

    /// A spot of its body to look at, on this bone. False if there is none. Whoever looks may do so on a thread of their own.
    fn xr_rs_mortal_find_spot(it: Object, bone: &mut u16, place: &mut Vec3) -> bool {
        let bones = if it.visual().is_null() { return false } else { models::bones(it.visual().cast()) };
        if bones.is_null() {
            return false;
        }
        let mut spot = Spot::default();
        let search = (*&raw const (*it.as_living().being).spots).find(&Shapes::new(bones, everybody().random()), &mut spot);
        if search == Search::Missed {
            log(format!(
                "![CEntityAlive::get_new_local_point_on_mesh] ERROR, iterated through all m_hit_bone_surface_areas[{}] but accumulator {:.5} < selected_area {:.5}",
                spot.count, spot.sum, spot.chosen
            ).as_bytes());
        }
        if search == Search::Found {
            (*bone, *place) = (spot.bone, spot.place);
        }
        search == Search::Found
    }

    /// A place on a bone, in the world
    fn xr_rs_mortal_on_bone(it: Object, bone: u16, place: &mut Vec3) {
        *place = traces::on_bone(it, bone, *place)
    }
}

const _: () = {
    use core::mem::{offset_of};
    assert!(offset_of!(Being, level_death) == 16 && offset_of!(Being, used_time) == 48 && offset_of!(Being, killer) == 68);
    assert!(offset_of!(Being, is_member) == 74 && offset_of!(Condition, player) == 288 && offset_of!(Condition, last_hitter) == 296);
};
