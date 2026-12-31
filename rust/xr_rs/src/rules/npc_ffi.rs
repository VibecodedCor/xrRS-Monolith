//! The C interface of whom NPCs fight, declared for C++ in `src/xrGame/xr_rs_squad.h` and
//! of how they use smart covers, in `xr_rs_smart_covers.h`, of what they say, in
//! `xr_rs_voices.h`, and of what they fear, in `xr_rs_dangers.h`. And of how NPCs rate each other, go around things and turn their bones, in
//! `xr_rs_stalker_bones.h`, and of what everybody alive has in
//! common, in `xr_rs_living.h`. What scripts order them to do is in `xr_rs_orders.h`,
//! who leads a group
//! in `xr_rs_groups.h`, and what NPCs keep to until
//! they choose again in `xr_rs_choices.h`.

use super::choices::{self, Span};
use super::ffi::{exports, play, CHost};
use super::living::{Found, Living, Moment, Moments, Present, Sort};
use super::orders::{self, Follower, MapGoal, Touch};
use super::plans::Plan;
use super::stalker::makeup::{self, PlanMoment};
use super::world::Question;
use crate::math::{Matrix, Vec3};
use crate::stalkers::fighter::{Fighter, Setting};
use crate::stalkers::himself::Himself;
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};
/// Gives the bone of each line of a section to the last argument, with the one before it.
type BonesFn = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, unsafe extern "C" fn(*mut c_void, u16));

/// Lets `f` change a flag of the C++.
unsafe fn with_flag(flag: *mut i32, f: impl FnOnce(&mut bool) -> bool) -> bool {
    let mut value = *flag != 0;
    let result = f(&mut value);
    *flag = value as i32;
    result
}

exports! {
    // ---- voices ----

    // ---- the planners of stalkers ----

    // ---- ratings, only for the rig: the game has crate::crews::ratings ----

    // ---- how the bones of a stalker turn ----

    // ---- everybody alive ----

    fn xr_rs_living_new() -> *mut Living {
        Box::into_raw(Box::default())
    }

    /// `bones` gives the bone of each line of a section to its last argument.
    fn xr_rs_living_begin(living: *mut Living, config: *const Config, section: *const c_char, sort: Sort, ctx: *mut c_void, bones: BonesFn) {
        until_thrown(|| {
            (*living).begin(&Section::new(&*config, CStr::from_ptr(section)), sort, |section, mut add| {
                unsafe extern "C" fn tell(add: *mut c_void, bone: u16) {
                    (*add.cast::<&mut dyn FnMut(u16)>())(bone)
                }
                bones(ctx, section.as_ptr(), (&raw mut add).cast(), tell)
            })
        })
    }

    /// Null if it has no wound, or none of a mutant.
    fn xr_rs_living_wound_motion(living: *const Living) -> *const c_char {
        (*living).motion().map_or(core::ptr::null(), CStr::as_ptr)
    }

    /// Only for the rig
    fn xr_rs_living_hurt(living: *const Living, last_hit: *mut u32) -> f32 {
        let hurt = (*living).hurt();
        *last_hit = hurt.last_hit;
        hurt.sum
    }

    // ---- orders ----

    // ---- groups, only for the rig: the game has crate::crews ----

    // ---- choices ----

}
