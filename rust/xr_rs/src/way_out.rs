//! Where one leaves the level: `CLevelChanger`. The player is asked whether they want to, or goes at once.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::area;
use crate::engine_device::data;
use crate::entities::for_game;
use crate::entities::fields::ALifeLevelChangerFields;
use crate::entities::kinds::Kind;
use crate::interface::game_windows::{self, Journey};
use crate::math::Vec3;
use crate::navigation::paths_ffi::find_mended;
use crate::net_packet::NetPacket;
use crate::rules::ffi::exports;
use crate::weather_config::Section;
use crate::collide_form::Form;
use crate::whole::{config_of, everybody, has_section_in, Deed, Me, What, Whole};
use core::ffi::{c_char, CStr};
use std::ffi::CString;

/// Seconds after which somebody who stays in a level changer is asked again.
const ASKS_AGAIN_AFTER: f32 = 5.0;

/// `update_actor_invitation`: whether to ask again whether they want to leave.
fn asks_again(asked_at: f32, now: f32) -> bool {
    asked_at + ASKS_AGAIN_AFTER < now
}

/// `get_reject_pos`: who does not want to leave is put to the first point of a path, and looks to
/// the second. Pitch, yaw and bank.
fn looks_back(first: Vec3, second: Vec3) -> Vec3 {
    let (yaw, pitch) = second.sub(first).hp();
    Vec3::new(pitch, yaw, 0.0)
}

/// What the player is asked, if the map says nothing else: a line of the texts
const INVITATION: &CStr = c"level_changer_invitation";
const M_CHANGE_LEVEL: u16 = 13;

/// `CLevelChanger`. Scripts open and close it: `is_open` comes first.
#[repr(C)]
pub struct WayOut {
    pub is_open: bool,
    /// Goes without a question
    is_silent: bool,
    /// The player stands in it.
    is_entered: bool,
    asked_at: f32,
    invitation: CString,
    /// Where it leads to: a point of the simulation, a cell, a place, and where one looks
    point: u16,
    cell: u32,
    place: Vec3,
    angles: Vec3,
    me: Me,
}

impl Whole for WayOut {
    const IS: u32 = 0;

    unsafe fn new(me: Me) -> WayOut {
        WayOut {
            is_open: true,
            is_silent: false,
            is_entered: false,
            asked_at: 0.0,
            invitation: INVITATION.to_owned(),
            point: 0,
            cell: 0,
            place: Vec3::ZERO,
            angles: Vec3::ZERO,
            me,
        }
    }

    unsafe fn does(w: *mut WayOut, deed: Deed) -> bool {
        let me = (*w).me;
        match deed.what {
            What::Comes => return comes(w, deed),
            What::Think => {
                me.usual(deed);
                looks_who_is_there(w);
            }
            What::Save => {
                me.usual(deed);
                let packet = deed.packet();
                let _ = packet.w_string_z((*w).invitation.to_bytes()).and_then(|()| packet.w_u8((*w).is_open.into()));
            }
            What::Load => {
                me.usual(deed);
                (*w).invitation = me.text(deed);
                (*w).is_open = me.byte(deed) != 0;
            }
            _ => return me.usual(deed),
        }
        true
    }
}

unsafe fn comes(w: *mut WayOut, deed: Deed) -> bool {
    let me = (*w).me;
    let record = me.record(deed);
    assert!(record.is(Kind::ALifeLevelChanger), "a level changer has the record of something else");
    let known = record.of::<ALifeLevelChangerFields>();
    *w = WayOut {
        is_silent: known.silent_mode != 0,
        point: known.next_graph_id,
        cell: known.next_node_id,
        place: known.next_position,
        angles: known.angles,
        ..WayOut::new(me)
    };
    for_game::take_shape(me.object, deed.with());
    let comes = me.usual(deed);
    if comes {
        me.object.enable(true);
    }
    comes
}

/// `shedule_Update`: asks the player when they step in, and again if they stay.
unsafe fn looks_who_is_there(w: *mut WayOut) {
    let Some(form) = Form::of((*w).me.object.shape()) else { return };
    let ball = form.ball_in_world();
    let mut is_near = false;
    let player = crate::creatures::player();
    area::each_near(ball.p, ball.r, |thing| is_near |= player == Some(thing));
    let is_in = is_near
        && player.is_some_and(|player| !player.goes() && form.is_touched_by(player) && player.living().is_some_and(|body| body.is_alive()));
    let was_in = core::mem::replace(&mut (*w).is_entered, is_in);
    if is_in && !was_in {
        if (*w).is_silent {
            leaves_now(&*w);
        } else {
            asks(w);
        }
    }
    if is_in && !(*w).is_silent && asks_again((*w).asked_at, (*data()).time.global) {
        asks(w);
    }
}

unsafe fn leaves_now(w: &WayOut) {
    let mut packet = NetPacket::new();
    let told = packet
        .w_begin(M_CHANGE_LEVEL)
        .and_then(|()| packet.w_u16(w.point))
        .and_then(|()| packet.w_u32(w.cell))
        .and_then(|()| packet.w_vec3([w.place.x, w.place.y, w.place.z]))
        .and_then(|()| packet.w_vec3([w.angles.x, w.angles.y, w.angles.z]));
    told.expect("an empty packet has room");
    crate::game_server::send(&mut packet);
}

unsafe fn asks(w: *mut WayOut) {
    let me = (*w).me;
    let back = way_back(me);
    let (back_at, back_angles) = back.unwrap_or((Vec3::ZERO, Vec3::ZERO));
    let journey = Journey {
        level_vertex: (*w).cell,
        game_vertex: (*w).point,
        steps_back: back.is_some(),
        is_allowed: (*w).is_open,
        at: (*w).place,
        angles: (*w).angles,
        back_at,
        back_angles,
    };
    if let Some(windows) = game_windows::now() {
        windows.ask_to_travel(&journey, &(*w).invitation);
    }
    (*w).asked_at = (*data()).time.global;
}

/// Where who does not want to leave is put, if its settings name a path for that
unsafe fn way_back(me: Me) -> Option<(Vec3, Vec3)> {
    let ini = (*me.object.life()).ini;
    if ini.is_null() || !has_section_in(ini, c"pt_move_if_reject") {
        return None;
    }
    let settings = config_of(ini);
    let path = Section::new(&settings, c"pt_move_if_reject").text(c"path");
    let way = find_mended(path, true).as_ref()?;
    let first = way.points().first()?.position;
    let second = way.points().get(1)?.position;
    Some((first, looks_back(first, second)))
}

impl WayOut {
    /// `set_level_changer_invitation`
    pub(crate) unsafe fn invite(&mut self, text: *const c_char) {
        self.invitation = if text.is_null() { CString::default() } else { CStr::from_ptr(text).to_owned() };
    }
}

exports! {
    /// It has to be saved: scripts have changed it.
    fn xr_rs_way_out_has_changed(w: &WayOut) -> bool {
        !w.is_open || w.invitation.as_c_str() != INVITATION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_and_sends_back() {
        assert!(!asks_again(10.0, 15.0) && asks_again(10.0, 15.1));
        assert_eq!(looks_back(Vec3::ZERO, Vec3::new(0.0, 0.0, 3.0)), Vec3::ZERO);
        let up = looks_back(Vec3::ZERO, Vec3::new(0.0, 1.0, 1.0));
        assert!((up.x - std::f32::consts::FRAC_PI_4).abs() < 1e-6 && up.y == 0.0);
    }
}
