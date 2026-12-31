//! A seat that scripts make: `CHolderEntityObject`. Whoever sits there only looks around.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_settings::psMouseSensVerticalK;
use super::seats::Place;
use super::world::{Camera, ON_SEAT};
use crate::player::Player;
use crate::cars::yes;
use crate::game_settings::g_fov;
use crate::graphics::hands as models;
use crate::math::Vec3;
use crate::object::{Kind, Object};
use crate::physics::hands;
use crate::whole::{Deed, Me, What, Whole};

pub struct Seat {
    me: Me,
    pub(super) place: Place,
    camera: Camera,
    /// Where the eyes are on it, and how they are turned
    eyes: Vec3,
    aside: Vec3,
    way_out: Vec3,
    may_shoot: bool,
    rider: Option<Object>,
}

/// `Load`
unsafe fn read(s: *mut Seat, deed: Deed) {
    let me = (*s).me;
    me.usual(deed);
    me.with_section_of_game(deed.text(), |from| {
        let place = |key| if from.ask_text(key, false).is_some() { from.vec3(key) } else { Vec3::ZERO };
        (*s).may_shoot = yes(from, c"allow_weapon");
        me.lock(from);
        ((*s).way_out, (*s).eyes, (*s).aside) = (place(c"exit_pos"), place(c"camera_pos"), place(c"camera_angle"));
        me.set_hint(from.ask_text(c"use_action_hint", false));
    });
}

/// `net_Spawn`
unsafe fn appear(s: *mut Seat, deed: Deed) -> bool {
    let me = (*s).me;
    if !me.usual(deed) {
        return false;
    }
    let shell = me.make_shell(false);
    hands::be_exact(shell);
    let root = hands::built_part(shell, models::root(me.model()));
    if !root.is_null() {
        hands::fix(root, true);
    }
    me.work(true);
    me.show(true, true);
    true
}

/// Whoever sits there, if it is a player
unsafe fn player(s: *mut Seat) -> Option<Object> {
    (*s).rider.filter(|rider| rider.is(Kind::Actor))
}

/// `cam_Update`
unsafe fn look_out(s: *mut Seat, fov: f32) {
    let eyes = (*s).me.object.place().transform_tiny((*s).eyes);
    if let Some(player) = player(s) {
        (*s).camera.turn_head(player);
    }
    (*s).camera.look(eyes, (*s).aside, fov);
}

/// `attach_Actor`, `detach_Actor`: while somebody sits there its bones do not move.
unsafe fn sit(s: *mut Seat, who: Option<Object>) {
    let me = (*s).me;
    (*s).rider = who;
    me.seat(who);
    hands::lead_bones(me.shell(), who.is_none());
}

impl Whole for Seat {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Seat {
        let camera = Camera::new(me, ON_SEAT, c"holder_entity_object_cam");
        Seat { me, place: Place::default(), camera, eyes: Vec3::ZERO, aside: Vec3::ZERO, way_out: Vec3::ZERO, may_shoot: false, rider: None }
    }

    unsafe fn does(s: *mut Seat, deed: Deed) -> bool {
        let me = (*s).me;
        match deed.what {
            What::Comes => return appear(s, deed),
            What::Goes => {
                me.usual(deed);
                me.work(false);
            }
            What::Reads => read(s, deed),
            What::Frame => {
                me.usual(deed);
                if player(s).and_then(Player::of).is_some_and(Player::is_viewed) {
                    look_out(s, g_fov.get());
                    (*s).camera.show(-1.0);
                }
            }
            What::Hit => {
                if (*s).rider.is_none() {
                    me.usual(deed);
                }
            }
            What::Used => return (*s).rider.is_none(),
            What::Boards => sit(s, Object::new(deed.with())),
            What::Alights => sit(s, None),
            What::Mouse => {
                let [dx, dy] = *deed.answer::<[i32; 2]>();
                if me.object.is_local() {
                    (*s).camera.hear(dx, dy, psMouseSensVerticalK.get());
                }
            }
            What::Ridden | What::Steered | What::IsInside => {}
            What::MayShoot => return (*s).may_shoot,
            What::WayOut => *deed.answer() = (*s).way_out,
            What::Eyes => *deed.answer() = (*s).camera.raw(),
            _ => return me.usual(deed),
        }
        true
    }
}
