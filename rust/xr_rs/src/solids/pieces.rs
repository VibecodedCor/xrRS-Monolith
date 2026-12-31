//! Things that are destroyed and leave others behind: `CPHDestroyable`. The server makes an object for each model that is left. Once all
//! of them have come into the world they take the place and the speed of what was there, are pushed apart, and that is gone.

use super::skeleton::{is_not_saved, new_record, stays, vanish_in};
use super::{bones, config_of, loose, sect, of_model, parts, show, some, Ini, Solid, NO_BONE};
use crate::whole::everybody;
use crate::entities::fields::{ALifeObjectPhysicFields, VisualFields};
use crate::entities::for_game;
use crate::entities::kinds::Kind;
use super::destroyable::Destroyable;
use crate::anomalies::whirlwinds::Torn;
use crate::cars::Car;
use crate::graphics::hands as models;
use crate::ragdoll::support::{self, Support};
use crate::reactions::bone_effects;
use crate::math::random::random_dir;
use crate::math::{Matrix, Vec3};
use crate::num;
use crate::object::Object;
use crate::physics::hands;
use crate::weather_config::Section;
use core::ffi::CStr;
use std::ffi::CString;

/// `CPHDestroyable`: what is left of something that can be destroyed
pub struct Pieces {
    /// `fl_destroyable`, `fl_destroyed`
    can_be_destroyed: bool,
    is_destroyed: bool,
    /// `fl_released`: nobody needs it any more to know where the parts belong.
    is_released: bool,
    /// How many parts are still to come
    pub(super) waits: u16,
    /// Things that are parts of it
    came: Vec<*mut Solid>,
    /// `m_destroyed_obj_visual_names`: the models that it leaves
    looks: Vec<CString>,
    /// The hit that destroys it, once there was one
    pub(super) blow: Option<Blow>,
    /// Its parts are made as things with a skeleton, whatever their section says.
    pub(super) leaves_skeletons: bool,
}

/// The hit that destroyed it
#[derive(Clone, Copy, Default)]
pub struct Blow {
    /// On the bone
    pub(super) point: Vec3,
    pub(super) dir: Vec3,
    pub(super) impulse: f32,
    pub(super) bone: u16,
}

/// How much of what the old thing had goes over to the parts
struct Shares {
    /// Random pushes: for any part by its mass, and by the hit
    least: f32,
    of_hit: f32,
    impulse: f32,
    speed: f32,
    turn: f32,
    /// Where the speed is taken from
    bone: u16,
}

impl Default for Pieces {
    fn default() -> Pieces {
        Pieces { can_be_destroyed: false, is_destroyed: false, is_released: true, waits: 0, came: Vec::new(), looks: Vec::new(), blow: None, leaves_skeletons: false }
    }
}

impl Pieces {
    /// `Init`: no part of it is still to come.
    pub(crate) fn wait_for_none(&mut self) {
        self.waits = 0;
    }

    /// `Destroyed`
    pub(crate) fn is_destroyed(&self) -> bool {
        self.is_destroyed
    }

    /// `CanDestroy`
    pub(crate) fn can_be_destroyed(&self) -> bool {
        self.can_be_destroyed && !self.is_destroyed
    }
}

impl Shares {
    fn read(&mut self, from: &Section) {
        self.impulse = from.float(c"imp_transition_factor");
        self.speed = from.float(c"lv_transition_factor");
        self.turn = from.float(c"av_transition_factor");
    }
}

/// `Destroy`
pub(crate) unsafe fn destroy(p: *mut Pieces, s: *mut Solid, source: u16, section: &CStr) {
    if !(*p).can_be_destroyed || (*p).is_destroyed {
        return;
    }
    (*p).came.clear();
    if let Some(k) = Object::of_solid(s).skeleton() {
        is_not_saved(k);
    }
    if let Some(shell) = some((*s).shell) {
        hands::wake(shell, true);
    }
    Object::of_solid(s).work(true);
    let object = Object::of_solid(s);
    object.work(true);
    if source == object.id() {
        (*p).is_released = false;
    }
    for look in (*p).looks.clone() {
        let record = new_record(s, section, source, object.place().xyz());
        record.of::<VisualFields>().set(&look);
        if (*p).leaves_skeletons && record.is(Kind::ALifeObjectPhysic) {
            record.of::<ALifeObjectPhysicFields>().joint_type = loose::Kind::Skeleton as u32;
        }
        for_game::send(record.address());
        (*p).waits = (*p).waits.wrapping_add(1);
    }
    (*p).is_destroyed = true;
}

/// `NotificateDestroy`: a part has come into the world.
pub(super) unsafe fn arrive(p: *mut Pieces, s: *mut Solid, part: *mut Solid) {
    Object::of_solid(s).show(false);
    (*p).waits = (*p).waits.wrapping_sub(1);
    show(part, false);
    stop(part);
    (*p).came.push(part);
    if (*p).waits != 0 {
        return;
    }
    for piece in core::mem::take(&mut (*p).came) {
        start(p, s, piece);
    }
    remove(s);
    (*p).is_released = true;
}

/// Nothing moves the shell or touches it.
unsafe fn stop(s: *mut Solid) {
    hands::wake((*s).shell, false);
    hands::collide((*s).shell, false);
}

/// `PhysicallyRemoveSelf`
unsafe fn remove(s: *mut Solid) {
    let object = Object::of_solid(s);
    if object.is(crate::object::Kind::Actor) {
        crate::ragdoll::body::xr_rs_body_remove(crate::ragdoll::support::of(object).cast());
    } else {
        stop(s);
    }
    show(s, false);
}

/// `NotificatePart`: a part starts to move.
unsafe fn start(p: *mut Pieces, s: *mut Solid, new: *mut Solid) {
    let (own, shell) = ((*s).shell, (*new).shell);
    let mut place = Matrix::IDENTITY;
    hands::place(own, &mut place);
    hands::put(shell, &place);

    let mut shares = Shares { least: 1.0, of_hit: 1.0, impulse: 1.0, speed: 1.0, turn: 1.0, bone: models::root(bones(s)) };
    let named = |section: &Section| section.ask_text(c"ref_bone", false).map(|name| models::find(bones(s), name.as_ptr()));
    let has = |ini: Ini, section: &CStr| sect(ini, section).is_some();
    let (own_ini, new_ini) = (of_model(s), of_model(new));
    let (own_config, new_config) = (config_of(own_ini), config_of(new_ini));
    if has(own_ini, c"impulse_transition_to_parts") {
        let section = Section::new(&own_config, c"impulse_transition_to_parts");
        shares.least = section.float(c"random_min");
        shares.of_hit = section.float(c"random_hit_imp");
        shares.bone = named(&section).unwrap_or(shares.bone);
        shares.read(&section);
        let collides = section.other(c"collide_parts");
        if collides.ask_text(c"small_object", false).is_some() {
            hands::set_small(shell);
        }
        if collides.ask_text(c"ignore_small_objects", false).is_some() {
            hands::ignore_small(shell);
        }
    }
    if has(new_ini, c"impulse_transition_from_source_bone") {
        let section = Section::new(&new_config, c"impulse_transition_from_source_bone");
        shares.bone = named(&section).unwrap_or(shares.bone);
        shares.read(&section);
    }

    let from = hands::part_of_bone(own, shares.bone);
    for part in parts(shell) {
        push(p, s, part, &shares);
        let (mut speed, mut turn) = (Vec3::ZERO, Vec3::ZERO);
        let center = *hands::center(part);
        hands::speed_at(from, &center, &mut speed);
        hands::part_spin(from, &mut turn);
        hands::set_part_speed(part, &speed.mul(shares.speed));
        hands::set_part_spin(part, &turn.mul(shares.turn));
    }

    hands::wake(shell, true);
    hands::collide(shell, true);
    show(new, true);
    hands::group(shell, own);
    let Some(k) = Object::of_solid(new).skeleton() else { return };
    for (ini, config, section) in [(own_ini, &own_config, c"autoremove_parts"), (new_ini, &new_config, c"autoremove")] {
        if has(ini, section) {
            let time = Section::new(config, section).ask_text(c"time", false);
            let time = time.map_or_else(stays, |text| num::atoi(text.to_bytes()) as u32);
            vanish_in(k, new, time.wrapping_mul(1000));
        }
    }
}

/// The hit that destroyed the old thing pushes a part, and chance does.
unsafe fn push(p: *mut Pieces, s: *mut Solid, part: super::Part, shares: &Shares) {
    let mut at_random = shares.least * hands::mass(part);
    if let Some(blow) = (*p).blow.filter(|blow| blow.bone != NO_BONE) {
        at_random += shares.of_hit * blow.impulse;
        let at = Object::of_solid(s).place().mul_43(&*models::bone(bones(s), blow.bone)).transform_tiny(blow.point);
        hands::hit_part_at(part, &at, &blow.dir, blow.impulse * shares.impulse);
    }
    hands::hit_part(part, &random_dir(everybody().random()), at_random);
}

/// The models that are left, from a section of the game's config or of that of a model: one line has the name, or `with_all` each line
/// is one.
pub(crate) unsafe fn load(p: *mut Pieces, ini: Ini, section: &CStr, with_all: bool) {
    let config = config_of(ini);
    let name = Section::new(&config, section).ask_text(c"destroyed_vis_name", false);
    (*p).can_be_destroyed = if let Some(name) = name {
        (*p).looks.push(name.to_owned());
        true
    } else if let Some(lines) = with_all.then(|| sect(ini, section)).flatten() {
        (*p).looks.extend(lines.lines().iter().filter_map(|line| line.first.c_str()).filter(|name| !name.is_empty()).map(CStr::to_owned));
        lines.count != 0
    } else {
        false
    };
}

/// `SetFatalHit`
pub(crate) unsafe fn be_hit(p: *mut Pieces, blow: &crate::hit::Blow) {
    let by = Blow { point: blow.place.0, dir: blow.dir, impulse: blow.impulse, bone: blow.bone };
    (*p).blow = (blow.kind != crate::hit::kind::COUNT as u32).then_some(by);
}

/// What a whirlwind asks of whatever is in it: a [`Tear`](crate::anomalies::whirlwinds::Tear)
pub(crate) unsafe extern "C-unwind" fn tear(object: Object, what: Torn, owner: u16) -> u32 {
    let Some(p) = Support::pieces(support::of(object)).or_else(|| object.pieces().filter(|_| object.whole::<Destroyable>().is_some())) else { return 0 };
    match what {
        Torn::IsTearable => (*p).can_be_destroyed().into(),
        Torn::GoesAway => {
            remove(object.solid());
            0
        }
        Torn::FallsApart => {
            destroy(p, object.solid(), owner, c"ph_skeleton_object");
            (*p).looks.len() as u32
        }
    }
}

/// `RespawnInit`
pub(crate) unsafe fn forget(p: *mut Pieces) {
    (*p).is_destroyed = false;
    (*p).is_released = true;
    (*p).looks.clear();
    (*p).came.clear();
    (*p).waits = 0;
}

/// `SheduleUpdate`
pub(crate) unsafe fn think(p: *mut Pieces, s: *mut Solid) {
    if (*p).is_destroyed && (*p).is_released && can_vanish(Object::of_solid(s)) {
        super::vanish(s);
    }
}

/// `CanRemoveObject`
unsafe fn can_vanish(object: Object) -> bool {
    if let Some(thing) = object.whole::<Destroyable>() {
        return Destroyable::can_vanish(thing);
    }
    if let Some(car) = object.whole::<Car>() {
        return Car::can_vanish(car);
    }
    support::of(object).is_null() || !object.is(crate::object::Kind::Actor) && !bone_effects::play(object)
}
