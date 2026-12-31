//! What stalkers and mutants do differently from others on their way. It was in the classes made from `CMovementManager`.

use super::movement::Movement;
use crate::creatures;
use crate::crews;
use crate::game_settings::{flags, g_mt_config};
use crate::hit::Blow;
use crate::math::Vec3;
use crate::npc_memory::ffi::xr_rs_npc_check_item;
use crate::physics::mover::Mover;
use crate::physics::walker::xr_rs_mover_crash;
use crate::scripts::listeners::Event;
use crate::work_lists::{xr_rs_later, xr_rs_not_later};
use core::ffi::{c_char, c_void};
use core::mem::MaybeUninit;
use core::ptr::null;

/// Which of the two ways another thread builds
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Level,
    Smooth,
}

/// `eActionTypeMovement`
const MOVES: u32 = 0;

/// The usual answers are those of a `CMovementManager`.
///
/// # Safety
/// For all of these: it is there, and only the thread of the game asks, except for `avoids`, `is_built` and `build_level_way`.
#[allow(clippy::missing_safety_doc)]
pub trait Habits {
    // ---- the way ----

    /// `can_use_distributed_computations`: may another thread build it?
    unsafe fn may_defer(&self, me: &Movement, which: Which) -> bool {
        let setting = if which == Which::Level { flags::mtLevelPath } else { flags::mtDetailPath };
        me.may_defer(g_mt_config.get() & setting != 0 && !me.owner().goes())
    }

    /// Another thread builds it, or is not to any more.
    unsafe fn defer(&self, me: &Movement, which: Which, yes: bool) {
        unsafe extern "C-unwind" fn level(me: *mut c_void) {
            let me = &*me.cast::<Movement>();
            me.habits().build_level_way(me);
        }
        unsafe extern "C-unwind" fn smooth(me: *mut c_void) {
            (*me.cast::<Movement>()).build_smooth_way();
        }
        let work = if which == Which::Level { level } else { smooth };
        let me = (&raw const *me).cast_mut().cast();
        if yes { xr_rs_later(me, work) } else { xr_rs_not_later(me, work) }
    }

    /// `build_level_path`
    unsafe fn build_level_way(&self, me: &Movement) {
        me.build_level_way();
    }

    /// `on_build_path`
    unsafe fn is_built(&self) {}

    /// `on_travel_point_change`: it has passed this point of its way.
    unsafe fn passes(&self, _before: u32) {}

    /// Cells that it goes around, and how many
    unsafe fn avoids(&self) -> (*const u32, u32) {
        (null(), 0)
    }

    /// `set_level_dest_vertex`
    unsafe fn go_to_cell(&self, me: &Movement, cell: u32) {
        me.go_to_cell(cell);
    }

    /// `move_along_path`. `to`: where it is after that
    unsafe fn moves(&self, me: &Movement, body: *mut Mover, to: &mut Vec3, time: f32) {
        me.move_along(body, to, time);
    }

    /// `prediction_speed`
    unsafe fn speed_ahead(&self, me: &Movement) -> f32 {
        me.journey().wanted_speed()
    }

    // ---- itself ----

    /// `reinit`, once the way has begun again
    unsafe fn begins_again(&self) {}

    /// `reload`
    unsafe fn reads(&self, _section: *const c_char) {}

    /// `on_restrictions_change` of all of it
    unsafe fn zones_changed(&self, me: &Movement) {
        if crews::is_alive(me.owner()) {
            if let Some(mind) = crews::mind(me.owner()) {
                xr_rs_npc_check_item(mind, null());
            }
        }
        me.zones_changed();
    }

    // ---- the world ----

    /// A script says whether it goes on past this point of its patrol.
    unsafe fn goes_on(&self, me: &Movement, point: u32) -> bool {
        me.asks_script(point)
    }

    /// It has come to a point of its patrol. A script may give it another path.
    unsafe fn has_come(&self, me: &Movement, point: u32) {
        me.owner().tell(Event::PatrolPoint, (me.owner().for_scripts(), f64::from(MOVES), f64::from(point)));
    }

    /// `apply_collision_hit`: it feels what it ran into.
    unsafe fn feels(&self, me: &Movement, body: *mut Mover) {
        let mut blow = MaybeUninit::<Blow>::uninit();
        if crews::is_alive(me.owner()) && xr_rs_mover_crash(body, blow.as_mut_ptr()) {
            me.owner().is_told(crate::whole::Deed::hit_with(&mut *blow.as_mut_ptr()));
        }
    }
}

/// Those of everybody else
pub struct Usual;

impl Habits for Usual {}
