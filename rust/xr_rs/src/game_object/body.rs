//! What a `CPhysicsShellHolder` does: an object of [`super::life`] that can have a body of the physics ([`crate::solids`]), whether it lies
//! about or walks, dies and falls ([`crate::ragdoll::support`]), and that shows effects on its bones ([`crate::reactions::bone_effects`]).
//! Every function of its face, `src/xrGame/PhysicsShellHolder.h`, is one here, and what the physics ask of whoever has shapes in the world.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::life;
use crate::attached::owner;
use crate::graphics::fog::host::Bodies;
use crate::hit::{kind, Blow, NO_BONE};
use crate::leftovers::calls::xr_rs_calls_forget_object;
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec3};
use crate::object::{Kind as Is, Object};
use crate::physics::carrying::Capture;
use crate::physics::hands::{self as bodies, Shell, Touch, Toucher};
use crate::physics::holders::{Holder, Holders};
use crate::physics::making::destroy_physics_shell;
use crate::physics::mover::Mover;
use crate::physics::walker::xr_rs_mover_thrown_by;
use crate::physics::walker;
use crate::ragdoll::body::{self as fallen, xr_rs_body_push};
use crate::ragdoll::support::{self, Support};
use crate::reactions::bone_effects::{self as effects, Player as Effects};
use crate::rules::ffi::exports;
use crate::solids::{self, rules, Solid};
use crate::cars::Car;
use crate::items::{explosive, missile::Missile};
use crate::player::Player;
use crate::solids::world::Struck;
use crate::whole::{Deed, Kind as Class, What};
use core::ffi::c_void;
use core::ptr::null_mut;

/// Of a [`Is::PhysicsShellHolder`]
impl Object {
    /// How it walks, dies and falls. Null for things, and for those who are not yet ready
    pub(crate) fn support(self) -> *mut Support {
        unsafe { (&raw const (*self.solid()).support).read_unaligned() }
    }

    pub(crate) unsafe fn effects<'a>(self) -> &'a mut Effects {
        &mut *(&raw const (*self.solid()).effects).read_unaligned()
    }

    /// What moves it, while it stands on its own feet
    unsafe fn walks(self) -> Option<*mut Mover> {
        let support = self.support();
        (!support.is_null()).then(|| (*support).mover).filter(|&mover| Mover::is_there(mover))
    }

    unsafe fn set_shell(self, shell: Shell) {
        (&raw mut (*self.solid()).shell).write_unaligned(shell);
    }

    /// Its body goes, if it has one.
    unsafe fn loses_shell(self) {
        let mut shell = self.body().unwrap_or(null_mut());
        destroy_physics_shell(&mut *(&raw mut shell).cast());
        self.set_shell(null_mut());
    }

    /// What hangs on it learns that it has a body, or none. Who walks sees to that alone.
    pub(crate) unsafe fn tell_attachments(self, joins: bool) {
        if self.support().is_null() {
            owner::join((&raw const (*self.life()).attachments).cast(), joins);
        }
    }

    /// `active_ignore_collision`: it passes through what its settings say.
    pub(crate) unsafe fn passes_some(self) {
        bodies::hear_touch(self.body().expect("only a body passes through others"), true, passes);
    }
}

// ---- from its first moment to its last ----

/// `net_Spawn`. False: it can not
pub(crate) unsafe fn comes(it: Object, record: *mut c_void) -> bool {
    effects::xr_rs_bone_effects_on(it.effects(), it.address());
    solids::xr_rs_solid_begin();
    (*it.solid()).is_scheduled = true;
    let comes = super::comes(it, record);
    solids::xr_rs_solid_appear(it.solid());
    comes
}

/// `net_Destroy`
pub(crate) unsafe fn goes(it: Object) {
    xr_rs_calls_forget_object(it.id());
    xr_rs_mover_thrown_by(it, None, None);
    effects::xr_rs_bone_effects_on(it.effects(), null_mut());
    stops_dying(it);
    has_no_body(it);
    super::goes(it);
    (*it.solid()).is_scheduled = false;
    it.loses_shell();
}

/// `deactivate_physics_shell`
pub(crate) unsafe fn has_no_body(it: Object) {
    it.tell_attachments(false);
    it.loses_shell();
}

unsafe fn stops_dying(it: Object) {
    if !it.support().is_null() {
        support::xr_rs_support_stop_dying(it.support());
    }
}

/// `OnChangeVisual`
pub(crate) unsafe fn looks_else(it: Object) {
    life::looks_else(it);
    if it.visual().is_null() {
        stops_dying(it);
        if let Some(shell) = it.body() {
            bodies::stop(shell);
        }
        it.loses_shell();
    }
}

/// `UpdateCL`
pub(crate) unsafe fn has_frame(it: Object) {
    life::has_frame(it);
    effects::xr_rs_bone_effects_update(it.effects());
}

/// `Hit`
pub(crate) unsafe fn is_hit(it: Object, blow: *mut Blow) {
    if !rules::is_own_burn((*blow).who == Some(it), (*blow).bone != NO_BONE, (*blow).kind) {
        it.is_pushed(blow);
    }
}

/// `PHHit`: a hit pushes it.
pub(crate) unsafe fn is_pushed(it: Object, blow: *mut Blow) {
    if !it.support().is_null() {
        return support::xr_rs_support_hit(it.support(), blow, false);
    }
    let b = *blow;
    if let Some(shell) = it.body().filter(|_| b.impulse > 0.0) {
        let crate::hit::PackedPlace(place) = b.place;
        bodies::take_hit(shell, &place, &{ b.dir }, b.impulse, b.bone, b.kind == kind::EXPLOSION);
    }
}

/// `PHGetLinearVell`
pub(crate) unsafe fn how_fast(it: Object) -> Vec3 {
    if it.support().is_null() { it.speed() } else { support::how_fast(it.support()) }
}

// ---- something that can be carried: `CPhysicItem` ----

unsafe fn poses(it: Object) {
    let bones = it.bones();
    if !bones.is_null() {
        models::calculate_anew(bones);
    }
}

/// `net_Spawn`
pub(crate) unsafe fn item_comes(it: Object, record: *mut c_void) -> bool {
    let comes = comes(it, record);
    if comes {
        poses(it);
    }
    comes
}

/// Whether nobody carries it. If somebody does it has no body.
pub(crate) unsafe fn item_is_shown(it: Object, on: bool) {
    it.show(on);
    it.enable(on);
    if !on {
        has_no_body(it);
    }
}

/// `UpdateCL`
pub(crate) unsafe fn item_has_frame(it: Object) {
    if let Some(shell) = it.body().filter(|&shell| it.parent().is_none() && bodies::is_active(shell)) {
        let mut place = it.place();
        bodies::shown(shell, &mut place);
        it.set_place(place);
    }
    has_frame(it);
}

/// `activate_physic_shell`: whoever carries it lets it fall.
pub(crate) unsafe fn item_is_thrown(it: Object) {
    it.set_place(it.parent().expect("somebody carries it").place());
    solids::xr_rs_solid_throw(it.solid());
    poses(it);
}

// ---- how its parts lie, for a saved game ----

// ---- what it runs into ----

/// `IgnoreCollisionCallback`
unsafe extern "C-unwind" fn passes(collide: *mut bool, is_first: bool, touch: *mut bodies::Contact, _one: *mut c_void, _other: *mut c_void) {
    if !*collide {
        return;
    }
    let side = |second| {
        let mut side = core::mem::MaybeUninit::<Toucher>::uninit();
        if bodies::toucher(touch, second, side.as_mut_ptr()) { Object::of_holder(side.assume_init().holder) } else { None }
    };
    let Some(own) = side(!is_first) else { return };
    let ignores = |it: Object| (*it.solid()).ignores;
    let (meets, others) = match side(is_first) {
        None => (rules::other::MAP, 0),
        Some(other) if [Is::Actor, Is::Stalker, Is::BaseMonster].into_iter().any(|kind| other.is(kind)) => (rules::other::ALIVE, ignores(other)),
        Some(other) => (rules::other::OBJECT, ignores(other)),
    };
    if rules::passes(ignores(own), meets, others) {
        *collide = false;
    }
}
const _: Touch = passes;

fn of(holder: *mut Holder) -> Object {
    Object::of_holder(holder.cast()).expect("somebody has these shapes")
}

/// What the physics ask of whoever has shapes in the world
pub(crate) static HOLDERS: Holders = Holders { number, pose, shell, owner, leaves, is_player, is_stalker, capture, hide_weapons, collides, can_break, bounces, hit, moves, falls_asleep, touched };

unsafe extern "C-unwind" fn number(o: *mut Holder) -> u16 {
    of(o).id()
}
unsafe extern "C-unwind" fn pose(o: *mut Holder) -> *const Matrix {
    &raw const (*of(o).form()).place
}
unsafe extern "C-unwind" fn shell(o: *mut Holder) -> *mut crate::physics::shells::Shell {
    of(o).body().map_or(null_mut(), |shell| bodies::inner(shell))
}
unsafe extern "C-unwind" fn owner(shell: *mut c_void) -> *mut Holder {
    bodies::part_holder(bodies::part(shell, 0)).cast()
}
unsafe extern "C-unwind" fn leaves(o: *mut Holder) -> bool {
    of(o).goes()
}
unsafe extern "C-unwind" fn is_player(o: *mut Holder) -> bool {
    of(o).is(Is::Actor)
}
unsafe extern "C-unwind" fn is_stalker(o: *mut Holder) -> bool {
    of(o).is(Is::Stalker)
}
unsafe extern "C-unwind" fn capture(o: *mut Holder) -> *mut Capture {
    let support = of(o).support();
    if support.is_null() { null_mut() } else { (*(*support).mover).carried.cast() }
}
unsafe extern "C-unwind" fn collides(o: *mut Holder, is: bool) {
    walker::xr_rs_mover_collides((*of(o).support()).mover, is);
}
unsafe extern "C-unwind" fn bounces(o: *mut Holder, factor: *mut f32) {
    if let Some(own) = support::softens(of(o).support()) {
        *factor = own;
    }
}
unsafe extern "C-unwind" fn moves(o: *mut Holder, is: bool) {
    of(o).work(is);
    if !is {
        of(o).is_told(Deed::of(What::Moves, 0, null_mut::<()>()));
    }
}
unsafe extern "C-unwind" fn falls_asleep(_: *mut Holder) {}

/// Those that take harm when they run into something or something into them
fn breaks(it: Object) -> bool {
    matches!(it.whole_kind(), Some(Class::Destroyable | Class::Pane | Class::Car))
}
unsafe extern "C-unwind" fn hide_weapons(o: *mut Holder, on: bool) {
    if let Some(player) = Player::of(of(o)) {
        player.hides_all_weapons(on);
    }
}
unsafe extern "C-unwind" fn can_break(o: *mut Holder) -> bool {
    breaks(of(o))
}
unsafe extern "C-unwind" fn hit(o: *mut Holder, by: u16, bone: u16, power: f32, dir: *const Vec3, at: *mut Vec3) {
    let mut how = Struck { power, dir, at, source: by };
    of(o).does(What::Bumped, bone.into(), &raw mut how);
}
unsafe extern "C-unwind" fn touched(o: *mut Holder) {
    let it = of(o);
    if it.whole_kind() == Some(Class::Pane) {
        it.does(What::StepOver, 0, null_mut::<c_void>());
    }
}

/// `IDamageSource::Initiator`: who has thrown it, or whatever its damage is from. 0xffff: nobody
pub(crate) unsafe fn to_blame(it: Object) -> u16 {
    if let Some(car) = it.whole::<Car>() {
        return crate::cars::life::initiator(car);
    }
    if it.whole_kind() == Some(Class::Bolt) {
        return it.whole::<Missile>().map_or(u16::MAX, |bolt| (*bolt).seen.thrower);
    }
    // The helicopter answers for nothing that it runs into.
    let blast = explosive::of(it).filter(|_| it.whole_kind() != Some(Class::Helicopter));
    blast.map_or(u16::MAX, |blast| (*blast).caused_by(it))
}

/// What stirs fog in a box: bodies, people, and what pushes others while an animation moves somebody
pub(crate) unsafe fn stir_fog(center: &Vec3, half_size: &Vec3, to: &mut Bodies) {
    use crate::physics::owned::fog;
    let mut found = Vec::new();
    if let Some(things) = crate::area::things() {
        things.in_box(crate::things::DRAWN, *center, *half_size, &mut found);
    }
    fog::begin();
    for it in found.iter().filter_map(|thing| Object::new(thing.object())).filter(|it| it.is(Is::PhysicsShellHolder)) {
        let support = it.support();
        if !support.is_null() {
            xr_rs_body_push(support.cast());
        }
        let shell = it.body().unwrap_or_else(|| if support.is_null() { null_mut() } else { support::xr_rs_support_pusher(support) });
        if !shell.is_null() {
            fog::thing(&*shell.cast());
        } else if let Some(mover) = it.walks() {
            fog::person(&*(*mover).character.cast());
        }
    }
    fog::end(to);
}

/// `setup_physic_shell` of something to carry
pub(crate) unsafe fn item_is_laid(it: Object) {
    solids::xr_rs_solid_lay(it.solid());
    poses(it);
}

/// The last of a body
pub(crate) unsafe fn ends(it: Object) {
    it.loses_shell();
    effects::xr_rs_bone_effects_delete(it.effects());
}

exports! {
    fn xr_rs_solid_is_pushed(it: Object, blow: *mut Blow) { is_pushed(it, blow) }
    fn xr_rs_solid_speed(it: Object, to: &mut Vec3) { *to = how_fast(it) }
}
