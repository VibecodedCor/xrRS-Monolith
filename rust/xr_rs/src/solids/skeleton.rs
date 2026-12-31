//! Things that break into parts, each of which becomes an object of its own: `CPHSkeleton`. Parts that nobody needs vanish.

use super::{bones, config_of, now, of_model, rules, show, some, Record, Shell, Solid};
use crate::scripts::class_makers::xr_rs_make_server_object;
use crate::entities::fields::{set_own_text, set_text, ALifeObjectFields, AbstractFields, Entity, PHSkeletonFields, VisualFields};
use crate::alife::game::life;
use crate::entities::for_game;
use crate::cars::{self, Car};
use crate::graphics::hands as models;
use crate::lamps::hanging::Lamp;
use crate::navigation::here;
use crate::net_packet::NetPacket;
use crate::ragdoll::support;
use crate::whole::{self, Deed, Me, What};
use crate::zones;
use crate::math::Vec3;
use crate::num;
use crate::object::Object;
use crate::physics::{hands, made};
use crate::weather_config::Section;
use core::ffi::CStr;
use core::mem::take;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::ffi::CString;

/// `CSE_PHSkeleton`: what is saved
pub(crate) mod flags {
    pub const ACTIVE: u8 = 1 << 0;
    pub const SPAWN_COPY: u8 = 1 << 1;
    pub const SAVED_DATA: u8 = 1 << 2;
    pub const NOT_SAVE: u8 = 1 << 3;
}

/// An object that is not there, and a bone
const NOBODY: u16 = u16::MAX;

/// `existence_time`: how long a part stays, in milliseconds. From the last section that was read
static STAYS: AtomicU32 = AtomicU32::new(5000);

/// `CPHSkeleton`: what something that breaks has besides its body
pub struct Skeleton {
    vanishes_at: u32,
    pub(super) vanishes: bool,
    pub(super) flags: u8,
    /// Shells that came off, with the bone where: each waits for its object.
    came_off: Vec<(Shell, u16)>,
    /// The animation that it had from the start, for what comes off
    startup: Option<CString>,
}

impl Default for Skeleton {
    fn default() -> Skeleton {
        Skeleton { vanishes_at: u32::MAX, vanishes: false, flags: 0, came_off: Vec::new(), startup: None }
    }
}

impl Drop for Skeleton {
    fn drop(&mut self) {
        // SAFETY: nobody else has these shells.
        unsafe { clear(self) }
    }
}

unsafe fn clear(k: *mut Skeleton) {
    for (shell, _) in take(&mut (*k).came_off) {
        made::free(shell);
    }
}

/// `SetAutoRemove`
pub(super) unsafe fn vanish_in(k: *mut Skeleton, s: *mut Solid, time: u32) {
    (*k).vanishes = true;
    (*k).vanishes_at = rules::vanishes_at(now(), time, hands::time_factor());
    (*k).flags |= flags::NOT_SAVE;
    super::think(s, true);
}

pub(crate) unsafe fn is_not_saved(k: *mut Skeleton) {
    (*k).flags |= flags::NOT_SAVE;
}

pub(super) fn stays() -> u32 {
    STAYS.load(Relaxed)
}

/// `ReadyForRemove`
unsafe fn can_vanish(s: *mut Solid) -> bool {
    let model = bones(s);
    let bones: Vec<_> = (0..models::bone_count(model)).map(|i| rules::Bone { parent: models::parent(model, i), vanishes: (*models::shape(model, i)).vanishes() as u16 }).collect();
    rules::can_vanish(&bones, models::seen(model), models::root(model))
}

/// `Spawn`: true if it is a part that came off something else.
pub(crate) unsafe fn appear(k: *mut Skeleton, s: *mut Solid, entity: Record, record: Entity) -> bool {
    let object = Object::of_solid(s);
    (*k).startup = record.of::<VisualFields>().startup_animation.c_str().map(CStr::to_owned);
    let saved = || record.of::<PHSkeletonFields>();
    let source = saved().source_id;
    (*k).flags = saved().flags;
    if (*k).flags & flags::SPAWN_COPY != 0 {
        if let Some((owner, from)) = whole::game().find_any(source).and_then(|owner| Some((owner, owner.skeleton()?))) {
            take_part(from, owner.solid(), k, s);
            (*k).flags &= !flags::SPAWN_COPY;
            saved().flags &= !flags::SPAWN_COPY;
            saved().source_id = NOBODY;
            return true;
        }
    }
    let model = bones(s);
    if !model.is_null() {
        models::set_root(model, saved().bones.root);
        models::show_only(model, saved().bones.mask);
    }
    // `SpawnInitPhysics`, `RestoreNetState`
    match object.whole_kind() {
        Some(_) if object.skeleton() == Some(k) => drop(object.does(What::Body, 0, entity)),
        _ => support::begin(support::of(object), core::ptr::from_mut(record.of::<AbstractFields>())),
    }
    match object.whole::<Car>() {
        Some(car) => cars::life::restore(car, record),
        None => restore(k, s, record),
    }
    super::go_to_shell(s);
    if source != NOBODY {
        tell_source(source, s);
    }
    saved().source_id = NOBODY;

    let ini = of_model(s);
    if ini.is_null() {
        return false;
    }
    let config = config_of(ini);
    let has = |section, key| Section::new(&config, section).ask_text(key, false).is_some();
    if has(c"collide", c"not_collide_parts") {
        hands::group((*s).shell, core::ptr::null_mut());
    }
    if has(c"collide_parts", c"small_object") {
        hands::set_small((*s).shell);
    }
    if has(c"collide_parts", c"ignore_small_objects") {
        hands::ignore_small((*s).shell);
    }
    false
}

/// `RestoreNetState`: the parts of its body are where they were when the game was saved.
pub(crate) unsafe fn restore(k: *mut Skeleton, s: *mut Solid, record: Entity) {
    let saved = record.of::<PHSkeletonFields>();
    if saved.flags & flags::SAVED_DATA == 0 {
        return;
    }
    if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_active(shell)) {
        hands::wake(shell, false);
    }
    let states = saved.bones.bones.all();
    let places = super::places(s);
    if states.len() == places.len() {
        for (place, state) in places.iter().zip(states) {
            place.go_to(state);
        }
    }
    saved.bones.bones.resize(0);
    saved.flags &= !flags::SAVED_DATA;
    (*k).flags &= !flags::SAVED_DATA;
}

/// What the server gets to make an object that comes from this one: `InitServerObject`. It is given everything but its angle.
pub(super) unsafe fn new_record(s: *mut Solid, section: &CStr, source: u16, angle: Vec3) -> Entity<'static> {
    let made = xr_rs_make_server_object(section.as_ptr());
    assert!(!made.is_null(), "the server knows no {section:?}");
    let record = Entity::new(made);
    record.of::<PHSkeletonFields>().source_id = source;
    let all = record.of::<AbstractFields>();
    set_text(&mut all.name, section.as_ptr());
    set_own_text(&mut all.name_replace, c"".as_ptr());
    all.rp = 0xff;
    (all.id, all.id_parent, all.id_phantom) = (NOBODY, NOBODY, NOBODY);
    (all.position, all.angle) = (Object::of_solid(s).position(), angle);
    const LOCAL: u16 = 1;
    (all.flags, all.respawn_time) = (LOCAL, 0);
    let place = record.of::<ALifeObjectFields>();
    // Any place of this level: the world finds the right one later.
    place.graph_id = here::map().filter(|_| !life().is_null()).map_or(NOBODY, |map| map.here());
    place.node_id = (*Object::of_solid(s).stands_on()).cell;
    record
}

/// `SpawnCopy`: asks the server for an object that takes a shell that came off.
unsafe fn send_part(k: *mut Skeleton, s: *mut Solid) {
    let object = Object::of_solid(s);
    if !object.is_local() {
        return;
    }
    let (h, p, b) = object.place().hpb();
    let record = new_record(s, c"ph_skeleton_object", object.id(), Vec3::new(h, p, b));
    record.of::<PHSkeletonFields>().flags |= flags::SPAWN_COPY;
    let look = record.of::<VisualFields>();
    look.set(object.visual_name().c_str().unwrap_or_default());
    set_text(&mut look.startup_animation, (*k).startup.as_ref().map_or(core::ptr::null(), |name| name.as_ptr()));
    for_game::send(record.address());
}

/// `UnsplitSingle`: the first shell that came off goes to an object that has come into the world for it.
unsafe fn take_part(k: *mut Skeleton, s: *mut Solid, new: *mut Skeleton, to: *mut Solid) {
    let Some(&(shell, bone)) = (*k).came_off.first() else { return };
    (*to).shell = shell;
    let (old, its) = (bones(s), bones(to));
    let before = models::seen(old);
    models::show(old, bone, false, true);
    models::calculate_anew(old);
    let gone = before & !models::seen(old);
    models::set_root(its, bone);
    models::show_only(its, gone);
    models::calculate_anew(its);
    made::adopt(shell, Object::of_solid(to), bone, gone);
    if !hands::is_awake(shell) {
        Object::of_solid(to).work(false);
    }
    hands::belong_to(shell, Object::of_solid(to).holder());
    (*k).came_off.remove(0);
    show(to, true);
    copied(new, to);
    copied(k, s);
}

/// `CopySpawnInit`: what broke may consist only of parts that vanish now.
unsafe fn copied(k: *mut Skeleton, s: *mut Solid) {
    if can_vanish(s) {
        vanish_in(k, s, stays());
    }
    if let Some(lamp) = Object::of_solid(s).whole::<Lamp>() {
        Lamp::breaks(lamp);
    }
}

/// The object that one came from hears of it: it is destroyed, or it is an anomaly that has torn something.
unsafe fn tell_source(source: u16, part: *mut Solid) {
    const EXPLOSION: u32 = 8;
    let Some(source) = whole::game().find_any(source) else { return };
    if let Some(pieces) = source.pieces() {
        super::pieces::arrive(pieces, source.solid(), part);
    } else if source.whole_kind() == Some(whole::Kind::Mincer) {
        zones::tears(source.whole().expect("an anomaly"), Object::of_solid(part).address(), EXPLOSION);
    }
}

/// `Update`
pub(super) unsafe fn think(k: *mut Skeleton, s: *mut Solid) {
    if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_fractured(shell)) {
        let new = made::split(shell);
        let count = new.len();
        (*k).came_off.extend(new);
        for _ in 0..count {
            send_part(k, s);
        }
    }
    if (*k).vanishes && now() > (*k).vanishes_at && (*k).came_off.is_empty() {
        super::vanish(s);
        (*k).vanishes = false;
    }
}

/// For a thing that has one, while it does a deed
impl Me {
    pub unsafe fn skeleton(self) -> *mut Skeleton {
        self.object.skeleton().expect("its class says so")
    }

    /// `Spawn`, with what the server knows. True if it is a part that came off something else
    pub unsafe fn skeleton_comes(self, deed: Deed) -> bool {
        appear(self.skeleton(), self.solid, deed.with(), self.record(deed))
    }

    /// `RespawnInit`: whole again, for somebody else
    pub unsafe fn skeleton_goes(self) {
        forget(self.skeleton(), self.solid);
    }

    /// `Update`
    pub unsafe fn skeleton_thinks(self) {
        think(self.skeleton(), self.solid);
    }

    /// `SaveNetState`
    pub unsafe fn skeleton_saves(self, deed: Deed) {
        save(self.skeleton(), self.solid, deed.packet());
    }
}

/// `remove_time` of a section, in seconds
pub(super) fn read(section: &Section) {
    STAYS.store((num::atoi(section.text(c"remove_time")) as u32).wrapping_mul(1000), Relaxed);
}

/// `RespawnInit`: whole again, for somebody else
pub(crate) unsafe fn forget(k: *mut Skeleton, s: *mut Solid) {
    (*k).startup = None;
    let model = bones(s);
    if !model.is_null() {
        models::set_root(model, 0);
        models::show_only(model, u64::MAX);
        models::calculate_anew(model);
    }
    (*k).vanishes_at = u32::MAX;
    (*k).vanishes = false;
    clear(k);
}

/// `SaveNetState`
pub(crate) unsafe fn save(k: *mut Skeleton, s: *mut Solid, packet: &mut NetPacket) {
    if let Some(shell) = some((*s).shell).filter(|&shell| hands::is_active(shell)) {
        (*k).flags = ((*k).flags & !flags::ACTIVE) | if hands::is_awake(shell) { flags::ACTIVE } else { 0 };
    }
    packet.w_u8((*k).flags).expect("an object exceeds the 16 KB of a packet");
    super::save_places(s, packet);
}
