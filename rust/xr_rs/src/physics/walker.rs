//! What a [`Mover`] has of the game: the character that it moves, what it carries and whose it is. The functions that C++ calls
//! `CPHMovementControl` by, beyond those of [`super::mover`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::carrying::{xr_rs_ph_capture_drop, xr_rs_ph_capture_forget, xr_rs_ph_capture_is_over, xr_rs_ph_capture_let_go, Capture};
use super::figure::{xr_rs_ph_figure_look_down, xr_rs_ph_figure_set_mass, xr_rs_ph_figure_set_material, xr_rs_ph_figure_set_owner, xr_rs_ph_figure_set_outline, xr_rs_ph_figure_ground, Kind};
use super::hands;
use super::ladder::State;
use super::mover::{xr_rs_mover_begin, xr_rs_mover_init, xr_rs_mover_leap, xr_rs_mover_leap_time, xr_rs_mover_meet_player, xr_rs_mover_read, xr_rs_mover_size, Enemy, Game, Mover};
use super::making::{xr_rs_ph_capture_bone, xr_rs_ph_capture_near};
use super::ode::bodies::dBodySetGravityMode;
use super::owned::OwnPart;
use super::people::{self, xr_rs_ph_person_end, xr_rs_ph_person_make, Person};
use crate::area::{target, RayDefs};
use crate::cdb::{OPT_CULL, OPT_ONLYNEAREST};
use crate::collide_form::Form;
use crate::hit::{kind, Blow, PackedPlace};
use crate::materials;
use crate::math::Vec3;
use crate::object::{Kind as Of, Object};
use crate::weather_config::Config;
use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use std::sync::{Mutex, MutexGuard};

/// `CPHCharacter`
pub(crate) type Character = *mut Person;
/// `IPHCapture`: something that is being carried
pub(crate) type Carried = *mut Capture;

/// `SGameMtl::flInjurious`
const HARMFUL: u32 = 1 << 28;

static GAME: Game = Game { make, destroy, harms, crashed, enemy };

unsafe extern "C-unwind" fn make(m: *mut Mover) {
    Mover::appear(m);
}
unsafe extern "C-unwind" fn destroy(m: *mut Mover) {
    Mover::vanish(m);
}
/// Radiation if the ground is harmful by itself, a blow otherwise
unsafe extern "C-unwind" fn harms(m: *mut Mover, material: u16) {
    let is_harmful = materials::at(material).is_some_and(|it| it.numbers().flags & HARMFUL != 0);
    (*m).harm = if is_harmful { kind::RADIATION } else { kind::STRIKE };
}
unsafe extern "C-unwind" fn enemy(m: *mut Mover, enemy: *mut Enemy) -> bool {
    let Some((from, share, whom)) = (*m).object.and_then(|object| Some((object, crate::mutants::aims(object)?))).map(|(from, (share, whom))| (from, share, whom)) else {
        return false;
    };
    let cell = |object: Object| (*object.stands_on()).cell;
    *enemy = Enemy { from: from.position(), enemy: whom.position(), share, vertex: cell(from), enemy_vertex: cell(whom) };
    true
}

// ---- things that mutants throw ----

/// The first thing it hits is the mutant itself, that is: whoever it hits was hit by the mutant.
struct Thrown {
    thing: u16,
    /// The address of an [`Object`], which only becomes one again on the thread that makes the hits
    mutant: usize,
    /// How much health it costs, if that is not up to the physics
    damage: Option<f32>,
}

/// Those that have not hit anybody yet
static THROWN: Mutex<Vec<Thrown>> = Mutex::new(Vec::new());

fn thrown() -> MutexGuard<'static, Vec<Thrown>> {
    THROWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// `set_collision_hit_callback`: `mutant` has thrown this, or let it go if it is null.
///
/// # Safety
/// They are objects, and `damage` is a number, less than 0 or null if the physics are to find it out.
pub(crate) unsafe fn xr_rs_mover_thrown_by(thing: Object, mutant: Option<Object>, damage: Option<&f32>) {
    let mut all = thrown();
    all.retain(|it| it.thing != thing.id());
    if let Some(mutant) = mutant.filter(|_| thing.is(Of::EntityAlive) || thing.is(Of::PhysicObject)) {
        all.push(Thrown { thing: thing.id(), mutant: mutant.address() as usize, damage: damage.copied().filter(|&d| d >= 0.0) });
    }
}

/// Whoever has thrown what it has run into is to blame, and may have said how much it costs.
unsafe extern "C-unwind" fn crashed(m: *mut Mover) {
    let f = &mut *(*m).figure;
    let Some(thing) = f.hit_by().flatten().and_then(|id| crate::whole::game().find_any(id)).filter(|thing| !thing.goes()) else { return };
    let it = {
        let mut all = thrown();
        let Some(i) = all.iter().position(|it| it.thing == thing.id()) else { return };
        all.swap_remove(i)
    };
    let hurts = crate::mutants::body::lifted_thing_hurts((*m).crash_speed, (*m).least_crash);
    if let Some(damage) = it.damage.filter(|_| hurts) {
        (*m).crash_cost = damage;
    }
    (*m).by = if hurts { it.mutant as *mut c_void } else { null_mut() };
    f.is_by_somebody(true);
}

// ---- the character ----

impl Mover {
    /// Somebody who is not in the world yet. `borders`: which of the player's outlines keeps the player away
    pub(crate) unsafe fn new(object: Object, borders: Kind) -> Box<Mover> {
        let mut m = Box::<Mover>::new_uninit();
        xr_rs_mover_init(m.as_mut_ptr(), &GAME);
        let mut m = m.assume_init();
        m.object = Some(object);
        m.is_player = borders == Kind::Player;
        m.character = people::new(m.is_player);
        m.figure = &raw mut (*m.character).figure;
        xr_rs_ph_figure_set_mass(&mut *m.figure, m.mass);
        (*m.figure).put(m.place);
        (*m.figure).set_kind(borders);
        m
    }

    /// The same as dropping it, but while others may still reach it
    pub(crate) unsafe fn free(m: *mut Mover) {
        xr_rs_ph_person_end(&mut *(*m).character);
        let character = core::mem::replace(&mut (*m).character, null_mut());
        (*m).figure = null_mut();
        people::free(character);
        Mover::drop_carried(m);
        drop(Box::from_raw(m));
    }

    unsafe fn drop_carried(m: *mut Mover) {
        let carried = core::mem::replace(&mut (*m).carried, null_mut());
        if !carried.is_null() {
            xr_rs_ph_capture_drop(carried);
        }
    }

    /// `CreateCharacter`
    pub(crate) unsafe fn appear(m: *mut Mover) {
        let mut size = Vec3::ZERO;
        xr_rs_mover_size(&*m, &mut size);
        xr_rs_ph_person_make(&mut *(*m).character, &size);
        (*m).harm = kind::STRIKE;
        let f = &mut *(*m).figure;
        f.state.air_control = (*m).air_control;
        f.put((*m).place);
        f.state.damage_factor = (*m).damage_factor * (*m).damage_factor;
        xr_rs_mover_begin(&mut *m);
    }

    /// It carries something, or has lost it since.
    pub(crate) unsafe fn is_loaded(m: *const Mover) -> bool {
        !(*m).carried.is_null()
    }
    /// `DestroyCharacter`
    pub(crate) unsafe fn vanish(m: *mut Mover) {
        if let Some(owner) = Object::of_holder((*(*m).figure).owner) {
            crate::grass::xr_rs_grass_leave(owner.id());
        }
        xr_rs_ph_person_end(&mut *(*m).character);
        Mover::drop_carried(m);
    }

    /// `SetPhysicsRefObject`
    pub(crate) unsafe fn belong_to(m: *mut Mover, object: Object) {
        xr_rs_ph_figure_set_owner(&mut *(*m).figure, object.holder());
    }

    /// `SetPosition`
    pub(crate) unsafe fn put(m: *mut Mover, place: Vec3) {
        (*m).place = place;
        (*(*m).figure).put(place);
    }

    /// `GetCharacterVelocity`
    pub(crate) unsafe fn own_speed(m: *const Mover) -> Vec3 {
        (*m).figure.as_ref().map_or(Vec3::ZERO, |f| f.speed())
    }

    /// `GetVelocity`: how fast it went in the last frame
    pub(crate) unsafe fn speed(m: *const Mover) -> Vec3 {
        (*m).speed
    }

    /// `Box`
    pub(crate) unsafe fn bounds(m: *const Mover) -> [Vec3; 2] {
        (*m).size
    }

    /// `EnableCharacter`
    pub(crate) unsafe fn wake(m: *mut Mover) {
        if let Some(f) = Mover::body(m) {
            f.wake();
        }
    }

    /// `SetActorMovable`: whether the player can push it away
    pub(crate) unsafe fn let_player_push(m: *mut Mover, on: bool) {
        (*(*m).figure).set_movable(on);
    }

    /// `SetNonInteractive`: it is only put where its object is, and nothing moves it.
    pub(crate) unsafe fn only_show(m: *mut Mover, on: bool) {
        let Some(f) = Mover::body(m) else { return };
        if (*m).only_shown != on {
            f.state.non_interactive = on;
            if on {
                f.sleep();
            }
            (*m).only_shown = on;
        }
    }

    /// `in_shedule_Update`
    pub(crate) unsafe fn think(m: *mut Mover) {
        if !(*m).carried.is_null() && xr_rs_ph_capture_is_over((*m).carried) {
            Mover::drop_carried(m);
        }
    }

    /// `NetRelcase`: an object goes.
    pub(crate) unsafe fn forget(m: *mut Mover, object: Object) {
        if !object.is(Of::PhysicsShellHolder) {
            return;
        }
        if !(*m).carried.is_null() {
            xr_rs_ph_capture_forget((*m).carried, object.holder().cast());
        }
        if let Some(f) = (*m).figure.as_mut() {
            f.forget_ladder_of(object.holder());
        }
    }

    // ---- what it has run into ----

    /// `DamageInitiator`: who is to blame. The one who uses the thing, or whoever has run into it
    unsafe fn blamed(m: *const Mover) -> Option<Object> {
        let f = &*(*m).figure;
        let own = Object::of_holder(f.owner)?;
        let Some(by) = f.hit_by() else { return Some(own) };
        let find = |id| crate::whole::game().find_any(id);
        let source = by.and_then(find).filter(|by| !by.goes()).map_or(u16::MAX, |by| crate::game_object::body::to_blame(by));
        // C++ took nobody then, and crashed.
        Some(if source == u16::MAX || source == own.id() { own } else { find(source).unwrap_or(own) })
    }

    /// `ContactBone`: the bone that was hit
    unsafe fn hurt_bone(m: *const Mover) -> u16 {
        let f = &*(*m).figure;
        let Some(own) = Object::of_holder(f.owner) else { return 0 };
        let (at, dir) = f.hit_from();
        let ray = RayDefs { start: at, dir, range: f.state.radius, flags: OPT_ONLYNEAREST | OPT_CULL, target: target::OBJECT | target::STATIC };
        let mut found = Vec::new();
        if Form::of(own.shape()).is_some_and(|form| form.ray(&ray, &mut found)) {
            return found[0].element as u16;
        }
        super::figure::xr_rs_ph_figure_bone_near_hit(f, &*crate::graphics::hands::bones(own.visual().cast()))
    }

    /// The hit that its last crash is
    unsafe fn crash(m: *mut Mover) -> Blow {
        let who = Object::new((*m).by).or_else(|| Mover::blamed(m));
        let (at, dir) = (*(*m).figure).hit_from();
        Blow {
            power: (*m).crash_cost,
            dir,
            who,
            who_id: who.map_or(0, |who| who.id()),
            bone: Mover::hurt_bone(m),
            place: PackedPlace(at),
            impulse: 0.0,
            kind: (*m).harm,
            add_wound: true,
            is_aimed: (*m).is_player && (*(*m).figure).is_by_somebody(false),
            ..Blow::NONE
        }
    }

    // ---- what it carries ----

    /// `PHCaptureObject`
    unsafe fn carry(m: *mut Mover, thing: Option<Object>, part: Grab) {
        if !(*m).carried.is_null() {
            return;
        }
        let Some(thing) = thing.filter(|thing| thing.body().is_some_and(|body| unsafe { hands::is_active(body) })) else { return };
        (*m).carried = match part {
            Grab::Bone(bone) => xr_rs_ph_capture_bone((*m).character, thing.holder().cast(), bone),
            Grab::Nearest(may, whom) => {
                let mut asked = Asked { may, whom };
                xr_rs_ph_capture_near((*m).character, thing.holder().cast(), may.map(|_| is_wanted as _), (&raw mut asked).cast())
            }
        };
    }
}

/// Which bone of a thing somebody takes. The nearest may have to be one that `MayGrab` says yes to.
enum Grab {
    Bone(u16),
    Nearest(Option<MayGrab>, *const c_void),
}
/// What [`is_wanted`] asks about each part
struct Asked {
    may: Option<MayGrab>,
    whom: *const c_void,
}
unsafe extern "C-unwind" fn is_wanted(asked: *mut c_void, part: *mut c_void) -> bool {
    let Asked { may, whom } = *asked.cast();
    may.is_none_or(|may| may(whom, (*part.cast::<OwnPart>()).bone))
}
pub(crate) type MayGrab = unsafe extern "C-unwind" fn(whom: *const c_void, bone: u16) -> bool;

// ---- C interface: src/xrGame/xr_rs_mover.h -----------------------------------------------------

macro_rules! doors_in {
    ($($(#[$note:meta])* fn $name:ident($($arg:ident: $kind:ty),*) $(-> $answer:ty)? $body:block)*) => {
        $($(#[$note])* #[no_mangle] pub unsafe extern "C-unwind" fn $name($($arg: $kind),*) $(-> $answer)? $body)*
    };
}

doors_in! {
    fn xr_rs_mover_appear(m: *mut Mover) { Mover::appear(m) }
    fn xr_rs_mover_vanish(m: *mut Mover) { Mover::vanish(m) }
    fn xr_rs_mover_belong_to(m: *mut Mover, object: Object) { Mover::belong_to(m, object) }
    fn xr_rs_mover_pace(m: &Mover) -> f32 { m.actual_speed }
    fn xr_rs_mover_put(m: *mut Mover, place: &Vec3) { Mover::put(m, *place) }
    fn xr_rs_mover_own_speed(m: *const Mover, out: &mut Vec3) { *out = Mover::own_speed(m) }
    /// `SetVelocity`: it goes on with this speed, and remembers it.
    fn xr_rs_mover_goes(m: *mut Mover, speed: &Vec3) {
        (*m).speed = *speed;
        Mover::push_on(m, *speed);
    }
    /// `SetCharacterVelocity`
    fn xr_rs_mover_push_on(m: *mut Mover, speed: &Vec3) { Mover::push_on(m, *speed) }
    fn xr_rs_mover_is_there(m: *const Mover) -> bool { Mover::is_there(m) }
    fn xr_rs_mover_is_awake(m: *const Mover) -> bool { Mover::is_awake(m) }

    /// `Load`
    fn xr_rs_mover_load(m: &mut Mover, config: *const Config, section: *const c_char) {
        let borders = xr_rs_mover_read(m, config, section);
        assert!(m.damage_factor <= 1.0, "ph_collision_damage_factor > 1. {:?}", core::ffi::CStr::from_ptr(section));
        let f = &mut *m.figure;
        if let Ok(borders) = Kind::try_from(borders) {
            f.set_kind(borders);
        }
        xr_rs_ph_figure_set_mass(f, m.mass);
    }
    /// `SetActorRestrictorRadius`
    fn xr_rs_mover_set_outline(m: &mut Mover, kind: Kind, radius: f32) {
        if m.is_player {
            xr_rs_ph_figure_set_outline(&mut *m.figure, kind, radius);
        }
    }
    /// `SetVelocityLimit`
    fn xr_rs_mover_limit_speed(m: &mut Mover, speed: f32) { (*m.figure).state.max_speed = speed }
    /// `SetJumpUpVelocity`
    fn xr_rs_mover_set_jump(m: &mut Mover, speed: f32) { (*m.figure).state.jump_up = speed }
    fn xr_rs_mover_set_air_control(m: &mut Mover, factor: f32) { (*m.figure).state.air_control = factor }
    fn xr_rs_mover_only_moves(m: &mut Mover, on: bool) { (*m.figure).only_moves = on }
    fn xr_rs_mover_falls(m: *mut Mover, on: bool) {
        if let Some(f) = Mover::body(m) {
            dBodySetGravityMode(f.body, on.into());
        }
    }
    /// `CollisionEnable`
    fn xr_rs_mover_collides(m: *mut Mover, on: bool) {
        if let Some(f) = Mover::body(m) {
            f.collide(on);
        }
    }

    /// `GroundNormal`: up if it is not there
    fn xr_rs_mover_ground(m: *mut Mover, out: &mut Vec3) {
        *out = Vec3::new(0.0, 1.0, 0.0);
        if let Some(f) = Mover::body(m) {
            xr_rs_ph_figure_ground(f, out);
        }
    }
    fn xr_rs_mover_set_material(m: &mut Mover, material: u16) { xr_rs_ph_figure_set_material(&mut *m.figure, material) }
    /// `SetPLastMaterialIDX`: where the material goes that it stands on
    fn xr_rs_mover_tell_ground(m: &mut Mover, whom: *mut u16) { (*m.figure).ground = whom }
    fn xr_rs_mover_look_down(m: &mut Mover) { xr_rs_ph_figure_look_down(&mut *m.figure) }
    /// `injurious_material_idx`
    fn xr_rs_mover_harmful(m: &Mover) -> u16 { (*m.figure).harmful_ground() }
    /// `ElevatorState()->State()`
    fn xr_rs_mover_ladder(m: *mut Mover) -> State { Mover::body(m).map_or(State::NoLadder, |f| f.ladder_state()) }

    /// Jumps from where it is.
    fn xr_rs_mover_leap_to(m: *mut Mover, to: &Vec3, time: f32) {
        if let Some(own) = Object::of_holder((*(*m).figure).owner) {
            xr_rs_mover_leap(m, &own.position(), to, time);
        }
    }
    /// `JumpMinVelTime`
    fn xr_rs_mover_time_to(m: *mut Mover, to: &Vec3) -> f32 {
        Object::of_holder((*(*m).figure).owner).map_or(0.0, |own| xr_rs_mover_leap_time(&own.position(), to))
    }

    /// `PHCaptureObject`. `bone`: the one to take. `whom` goes to `may`, which may be null.
    fn xr_rs_mover_carry_bone(m: *mut Mover, thing: Option<Object>, bone: u16) { Mover::carry(m, thing, Grab::Bone(bone)) }
    fn xr_rs_mover_carry(m: *mut Mover, thing: Option<Object>, may: Option<MayGrab>, whom: *const c_void) { Mover::carry(m, thing, Grab::Nearest(may, whom)) }
    fn xr_rs_mover_let_go(m: *mut Mover) {
        if !(*m).carried.is_null() {
            xr_rs_ph_capture_let_go((*m).carried);
        }
    }
    /// It carries something, and has not lost it.
    fn xr_rs_mover_holds(m: *mut Mover) -> bool { !(*m).carried.is_null() && !xr_rs_ph_capture_is_over((*m).carried) }
    /// `PHCaptureGetNearestElemPos`: where the part of a thing is that is nearest
    fn xr_rs_mover_nearest_part(m: *mut Mover, thing: Object, out: &mut Vec3) {
        let part = hands::nearest_part(thing.body().expect("the thing has no physics shell"), &(*m).place);
        // `GetGlobalPositionDynamic`: the middle of its mass
        *out = *hands::center(part);
    }

    /// `UpdateObjectBox`. `player`: whoever it keeps away, or null
    fn xr_rs_mover_keep_away(m: *mut Mover, player: *const Mover) {
        let Some(own) = (*m).object else { return };
        let half = own.bounds().map_or(Vec3::ZERO, |it| it.max.sub(it.min).mul(0.5));
        let (place, camera) = (own.place(), (*crate::engine_device::data()).numbers.direction);
        xr_rs_mover_meet_player(m, player.as_ref().map_or(null_mut(), |player| player.figure), &half, &place.i, &place.k, &camera);
    }

    /// The hit that its last crash is. False if that did not cost any health
    fn xr_rs_mover_crash(m: *mut Mover, out: *mut Blow) -> bool {
        if (*m).crash_cost.abs() < crate::math::EPS {
            return false;
        }
        out.write(Mover::crash(m));
        true
    }
}
