//! What scripts ask the player, NPCs and mutants for, and tell them. Each function is given an object of the kind that it is for.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::Text;
use super::names::Name;
use super::ordered::{
    xr_rs_ordered_add, xr_rs_ordered_clear, xr_rs_ordered_control, xr_rs_ordered_is_controlled, xr_rs_ordered_may_be_taken,
    xr_rs_ordered_script, Ordered,
};
use super::orders::Order;
use crate::common_npc::Npc;
use crate::mutants::beast::Beast;
use crate::object::{Kind, Object};
use crate::player::Player;
use crate::stalkers::parts::Parts;
use core::ffi::c_void;
use core::ptr::null_mut;

/// How far the eyes reach, in degrees and meters: those of the player and of traders do not change
const PLAYER_SEES: (f32, f32) = (90.0, 500.0);
const TRADER_SEES: (f32, f32) = (150.0, 30.0);

/// `Holder`: what the player or a stalker sits in or shoots with, a `CHolderCustom`. Null for nothing
pub(super) unsafe fn rides(who: Object) -> *mut c_void {
    if let Some(him) = Parts::of(who) {
        return him.gun_on_stand().and_then(|gun| gun.part(Kind::Holder)).map_or(null_mut(), |gun| gun.as_ptr());
    }
    Player::of(who).and_then(|player| player.vehicle()).and_then(|it| it.part(Kind::Holder)).map_or(null_mut(), |it| it.as_ptr().cast())
}

/// `ffGetFov`, `ffGetRange`
pub(super) unsafe fn sees(who: Object) -> (f32, f32) {
    match Npc::of(who) {
        Some(npc) => ((*npc.present).eye_fov.get(), (*npc.present).eye_range.get()),
        None if who.is(Kind::Trader) => TRADER_SEES,
        None => PLAYER_SEES,
    }
}

/// Of a monster or a stalker
pub(super) unsafe fn npc(who: Object) -> &'static Npc {
    Npc::of(who).expect("a monster or a stalker")
}

/// `ChangeTeam`, of a [`Kind::Entity`]
pub(crate) unsafe fn change_team(it: Object, team: [i32; 3]) {
    if let Some(beast) = it.whole::<Beast>() {
        (*beast).changes_team(team);
    } else if let Some(body) = it.living() {
        body.changes_team(team);
    }
}

/// What scripts order somebody to do. None for all that they cannot give orders to
pub(crate) unsafe fn orders<'a>(who: Object) -> Option<&'a Ordered> {
    Ordered::of(who)
}

/// `GetScriptControl` of somebody that scripts can lead
pub(crate) unsafe fn is_scripted(who: Object) -> bool {
    orders(who).is_some_and(|orders| xr_rs_ordered_is_controlled(orders))
}

/// `SetScriptControl`
pub(super) unsafe fn lead(orders: &Ordered, on: bool, script: Text) {
    xr_rs_ordered_control(orders, on, &Name::of(script));
}

pub(super) unsafe fn script_of(orders: &Ordered) -> Text {
    Text(xr_rs_ordered_script(orders))
}

pub(super) unsafe fn may_be_taken(orders: &Ordered) -> bool {
    xr_rs_ordered_may_be_taken(orders)
}

pub(super) unsafe fn forget_orders(orders: &Ordered) {
    xr_rs_ordered_clear(orders);
}

/// `AddAction`: gives a copy of an order, and somebody who is there begins with it at once.
pub(super) unsafe fn command(orders: &Ordered, order: &Order, is_first: bool) {
    xr_rs_ordered_add(orders, order, is_first);
}
