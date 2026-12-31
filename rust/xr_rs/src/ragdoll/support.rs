//! What a [`Body`] does in the game, and what it has there: `CCharacterPhysicsSupport`. Everybody who is or was alive has a
//! [`Support`] in the class of that name, which only has the names that C++ calls.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::body::*;
use super::doors;
use super::hits::Playing;
use super::follower::Follower;
use crate::area::{self, target};
use crate::crews;
use crate::entities::fields::{AbstractFields, Entity, PHSkeletonFields};
use crate::feet::walker::Feet;
use crate::follow::death::{self as lead, Death};
use crate::graphics::hands::{self as models, Bones, Callback, Instance, Moves, CUSTOM};
use crate::hit::{kind, Blow, PackedPlace};
use crate::items::item::Item;
use crate::player::Player;
use crate::engine_device::spaces::xr_rs_seen_size;
use crate::game_settings::{IK_ALWAYS_CALC_DIST, IK_CALC_SSA};
use crate::math::crt::tanf;
use crate::math::random::Shared;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Vec3};
use crate::stalkers::parts::Parts;
use crate::object::{Kind as Of, Object as Thing};
use crate::physics::figure::Kind as Borders;
use crate::physics::{hands as bodies, made};
use crate::physics::mover::{xr_rs_mover_hit, Mover};
use crate::materials::Meeting;
use crate::sound::held::Held as Sound;
use crate::solids::pieces::{self, Pieces};
use crate::solids::skeleton::{self, Skeleton};
use crate::net_packet::NetPacket;
use crate::weather_config::Section;
use crate::whole::{self, everybody};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of, MaybeUninit};
use core::ptr::null_mut;

/// `XrRsSupport`
#[repr(C)]
pub struct Support {
    pub(crate) body: Body,
    pub(crate) mover: *mut Mover,
    own: *mut Own,
}
const _: () = assert!(size_of::<Support>() == 352 && offset_of!(Support, mover) == 336);

/// What C++ does not see
/// It is to go with its object.
pub(crate) unsafe fn is_removed(s: *const Support) -> bool {
    (*s).body.state == State::Removed
}

struct Own {
    object: Thing,
    splitting: Skeleton,
    pieces: Pieces,
    /// A shell that waits for its turn
    skeleton: bodies::Shell,
    feet: Option<Feet>,
    lead: Option<Box<Lead>>,
    pusher: Option<Follower>,
    last_hit: Option<Blow>,
    flown: made::Flown,
    /// Of what it has run into
    sound: Option<Sound>,
}

/// The animation of a death, and the `IUpdateTracksCallback` that the model has of it
#[repr(C)]
struct Lead {
    calls: &'static unsafe extern "C-unwind" fn(*mut Lead, f32, *mut c_void) -> bool,
    death: *mut Death,
}

unsafe extern "C-unwind" fn go_on(lead: *mut Lead, frame: f32, _model: *mut c_void) -> bool {
    lead::xr_rs_death_go_on(&*(*lead).death, frame)
}
static GO_ON: unsafe extern "C-unwind" fn(*mut Lead, f32, *mut c_void) -> bool = go_on;

impl Drop for Lead {
    fn drop(&mut self) {
        unsafe { lead::xr_rs_death_delete(self.death) }
    }
}

/// The object that a shell belongs to
unsafe fn whose(shell: bodies::Shell) -> Thing {
    Thing::of_holder(bodies::part_holder(bodies::part(shell, 0))).expect("a dying body belongs to somebody")
}
unsafe extern "C-unwind" fn lead_works(shell: bodies::Shell, on: bool) {
    whose(shell).work(on);
}
unsafe extern "C" fn lead_place(shell: bodies::Shell) -> *mut Matrix {
    &raw mut (*whose(shell).form()).place
}
static LEADS: lead::Game = lead::Game { work: lead_works, place: lead_place, held: hold };

/// `anim_bone_fix`: a bone stays as it is in the bone above.
struct Held {
    model: Bones,
    who: Thing,
    bone: u16,
    above: u16,
    place: Matrix,
}

unsafe extern "C-unwind" fn hold(bone: *mut Instance) {
    let held = &*(*bone).callback_param().cast::<Held>();
    let place = (*models::bone_now(held.model, held.above)).mul_43(&held.place);
    assert!(place.is_valid(), "a bone that is held still has no place");
    *Instance::matrices(bone).0 = place;
}

// ---- what a body asks ----

fn own<'a>(b: *mut Body) -> &'a mut Own {
    // SAFETY: every body is the first part of a support, and nobody keeps what this gives while he asks others.
    unsafe { &mut *(*b.cast::<Support>()).own }
}
fn mover(b: *mut Body) -> *mut Mover {
    unsafe { (*b.cast::<Support>()).mover }
}
/// Null if it has none
unsafe fn model_of(object: Thing) -> Bones {
    let look = object.visual();
    if look.is_null() { null_mut() } else { models::bones(look.cast()) }
}
unsafe fn model(b: *mut Body) -> Bones {
    model_of(own(b).object)
}
unsafe fn moves(b: *mut Body) -> Moves {
    models::moves(model(b))
}
unsafe fn shell(b: *mut Body) -> bodies::Shell {
    (*own(b).object.solid()).shell()
}
unsafe fn let_go_of(shell: bodies::Shell) {
    if !shell.is_null() {
        made::free(shell);
    }
}

/// Doors of a [`Body`]: one that takes it, and what else it is given
macro_rules! asks {
    ($($(#[$note:meta])* fn $name:ident($($arg:ident: $kind:ty),*) $(-> $answer:ty)? $body:block)*) => {
        $($(#[$note])* unsafe extern "C-unwind" fn $name($($arg: $kind),*) $(-> $answer)? $body)*
    };
}

asks! {
    fn now(b: *mut Body, to: &mut Now) {
        let (object, time) = (own(b).object, (*crate::engine_device::data()).time);
        *to = Now {
            time: time.global_ms,
            seconds: time.global,
            step: bodies::step_time(),
            died: crews::being(object).level_death,
            is_alive: crews::is_alive(object),
            is_simple: false,
        };
    }
    fn sleep(b: *mut Body) { own(b).object.work(false) }
    fn check_place(b: *mut Body) {
        let object = own(b).object;
        let at = object.position();
        if !(at.x.is_finite() && at.y.is_finite() && at.z.is_finite()) {
            panic!("the body of {:?} ({}) has no place in the world: {at:?}", object.section().c_str(), object.id());
        }
    }

    // ---- the model
    fn has_model(b: *mut Body) -> bool { !own(b).object.visual().is_null() }
    fn is_animated(b: *mut Body) -> bool { let model = model(b); !model.is_null() && !models::moves(model).is_null() }
    fn root(b: *mut Body) -> u16 { models::root(model(b)) }
    fn set_root(b: *mut Body, bone: u16) { models::set_root(model(b), bone) }
    fn bone_count(b: *mut Body) -> u16 { models::bone_count(model(b)) }
    fn bone(b: *mut Body, name: *const c_char) -> u16 { models::find(model(b), name) }
    fn parent(b: *mut Body, bone: u16) -> u16 { models::parent(model(b), bone) }
    fn bone_place(b: *mut Body, bone: u16) -> *const Matrix { models::bone(model(b), bone) }
    fn free_bone(b: *mut Body, bone: u16) { models::untie(model(b), bone) }
    fn overwrite(b: *mut Body, bone: u16) { models::hold(model(b), bone, true) }
    fn pose(b: *mut Body, all: bool) {
        let model = model(b);
        if all {
            models::forget(model);
        }
        models::calculate(model, all);
    }
    fn fix_bone(b: *mut Body, bone: u16) -> Fix {
        let model = model(b);
        let mut tie = models::Tie { kind: 0, call: None, whom: null_mut(), overwrites: false };
        models::tie_of(model, bone, &mut tie);
        if tie.call.is_some_and(|call| call as usize == hold as Callback as usize) {
            return null_mut();
        }
        let above = models::parent(model, bone);
        let place = (*models::bone_now(model, above)).invert().mul_43(&*models::bone_now(model, bone));
        let held: *mut c_void = Box::into_raw(Box::new(Held { model, who: own(b).object, bone, above, place })).cast();
        models::tie(model, bone, CUSTOM, hold, held, true);
        held
    }
    fn unfix(fix: Fix) {
        let held = Box::from_raw(fix.cast::<Held>());
        // Its model may have been changed since.
        if model_of(held.who) == held.model {
            models::untie(held.model, held.bone);
        }
    }

    // ---- animations
    fn motion(b: *mut Body, name: *const c_char) -> Motion {
        match models::any_motion(moves(b), name) {
            u32::MAX => Motion::NONE,
            motion => Motion(motion),
        }
    }
    fn cycle(b: *mut Body, name: *const c_char) { models::play_needed(moves(b), name) }
    fn flinch(b: *mut Body, motion: Motion, channel: u32, power: f32) -> Blend {
        let blend = if motion == Motion::NONE { null_mut() } else { models::play_in_channel(moves(b), motion.0, channel as u8) };
        if blend.is_null() {
            crate::engine_cpp::say(format!("! [character_hit_animations.cpp] play_cycle failed to play motion [m.slot {}: m.idx {}]", motion.0 >> 16, motion.0 & 0xffff));
            return null_mut();
        }
        ((*blend).amount, (*blend).power) = (power, power);
        blend.cast()
    }
    fn playing(blend: Blend, to: &mut Playing) -> bool {
        let blend = &*blend.cast::<models::Blend>();
        *to = Playing { total: blend.time_total, time: blend.time_current, speed: blend.speed };
        !blend.is_free()
    }
    fn set_channel(b: *mut Body, channel: u32, factor: f32) { models::set_channel(moves(b), channel, factor) }
    fn tuning() -> *const Tuning { &TUNING }
    fn retune() {}
    fn is_moved(b: *mut Body) -> bool { own(b).object.is_led() }
    fn stop_moving(b: *mut Body) { own(b).object.stop_leading() }

    // ---- somebody who walks
    fn has_character(b: *mut Body) -> bool { Mover::is_there(mover(b)) }
    fn make_character(b: *mut Body) {
        Mover::appear(mover(b));
        Mover::belong_to(mover(b), own(b).object);
        put_character(b);
    }
    fn drop_character(b: *mut Body) { Mover::vanish(mover(b)) }
    fn wake_character(b: *mut Body) { Mover::wake(mover(b)) }
    fn put_character(b: *mut Body) { Mover::put(mover(b), own(b).object.position()) }
    fn halt_character(b: *mut Body) { Mover::set_speed(mover(b), Vec3::ZERO) }
    fn character_speed(b: *mut Body, to: &mut Vec3) { *to = Mover::own_speed(mover(b)) }
    fn hit_character(b: *mut Body, dir: &Vec3, impulse: f32, kind: u32) { xr_rs_mover_hit(&mut *mover(b), dir, impulse, kind) }
    fn update_character(b: *mut Body, _time: u32) { Mover::think(mover(b)) }
    fn speed(b: *mut Body, to: &mut Vec3) { *to = Mover::speed(mover(b)) }
    fn bounds(b: *mut Body, walks: bool, least: &mut Vec3, most: &mut Vec3) {
        if walks {
            [*least, *most] = Mover::bounds(mover(b));
        } else if let Some(bounds) = own(b).object.bounds() {
            (*least, *most) = (bounds.min, bounds.max);
        }
    }
    fn find_room(b: *mut Body, size: &Vec3, center: &Vec3, passes_people: bool, turns: bool, found: &mut Vec3) {
        *found = made::room_for_character(own(b).object, size, center, passes_people, turns);
    }

    // ---- people
    fn is_wounded(b: *mut Body) -> bool { crews::is_wounded(own(b).object) }
    fn is_in_cover(b: *mut Body) -> bool { Parts::of(own(b).object).is_some_and(|him| him.moves.now().cover().is_some()) }
    fn is_seated(b: *mut Body) -> bool { Player::of(own(b).object).is_some_and(|player| player.rides()) }
    fn killer(_b: *mut Body, hit: &Hit, killer: &mut Killer) { *killer = doors::killer(hit.who, hit.weapon) }
    fn is_zone(who: Object) -> bool { Thing::new(who).is_some_and(|who| who.is(Of::CustomZone)) }
    fn is_ground(from: &Vec3, range: f32) -> bool { area::test(*from, Vec3::new(0.0, -1.0, 0.0), range, target::STATIC, None, null_mut()) != 0 }
    fn hit_again(b: *mut Body) {
        if let Some(hit) = own(b).last_hit.as_mut().map(|hit| &raw mut *hit) {
            be_hit(b.cast(), hit, true);
        }
    }
    fn has_last_hit(b: *mut Body) -> bool { own(b).last_hit.is_some() }
    fn init_pieces(b: *mut Body) { own(b).pieces.wait_for_none() }
    fn break_up(b: *mut Body) { pieces::destroy(&raw mut own(b).pieces, own(b).object.solid(), u16::MAX, c"ph_skeleton_object") }
    fn update_pieces(b: *mut Body, _time: u32) { pieces::think(&raw mut own(b).pieces, own(b).object.solid()) }
    fn forget(b: *mut Body) {
        skeleton::forget(&raw mut own(b).splitting, own(b).object.solid());
        pieces::forget(&raw mut own(b).pieces);
    }

    // ---- feet, and animations that touch things
    fn make_feet(b: *mut Body) { own(b).feet = Some(Feet::new(own(b).object)) }
    fn drop_feet(b: *mut Body) { drop(own(b).feet.take()) }
    fn update_feet(b: *mut Body) { models::go_on(moves(b)) }
    fn view(b: *mut Body, to: &mut View) { view_of(own(b).object, to) }
    fn is_seen(b: *mut Body) -> bool {
        let ball = (*own(b).object.in_tree()).ball();
        everybody().is_ball_seen(ball.p, ball.r)
    }
    fn make_pusher(b: *mut Body) { own(b).pusher = Some(Follower::new(own(b).object)) }
    fn update_pusher(b: *mut Body) {
        if let Some(it) = &own(b).pusher {
            it.push((*crate::engine_device::data()).time.delta);
            it.follow(own(b).object, model(b));
        }
    }
    fn drop_pusher(b: *mut Body) { drop(own(b).pusher.take()) }
    fn lead(b: *mut Body, motion: Motion, angle: f32) {
        drop_lead(b);
        let death = Box::into_raw(lead::xr_rs_death_new(&LEADS));
        lead::xr_rs_death_set_up(&*death, shell(b), model(b), motion.0, angle);
        own(b).lead = Some(Box::new(Lead { calls: &GO_ON, death }));
    }
    fn play_lead(b: *mut Body) {
        if let Some(lead) = own(b).lead.as_mut().map(|lead| &raw mut **lead) {
            lead::xr_rs_death_play(&*(*lead).death, (*crate::engine_device::data()).time.delta_ms as f32 / 1000.0, lead.cast());
        }
    }
    fn is_led(b: *mut Body) -> bool { own(b).lead.as_ref().is_some_and(|lead| lead::xr_rs_death_is_led(unsafe { &*lead.death })) }
    fn update_lead(b: *mut Body) {
        if let Some(death) = own(b).lead.as_ref().map(|lead| lead.death) {
            lead::xr_rs_death_update(&*death);
        }
    }
    fn drop_lead(b: *mut Body) { drop(own(b).lead.take()) }

    // ---- the shell of the body
    fn make_skeleton(b: *mut Body) {
        let object = own(b).object;
        assert!(own(b).skeleton.is_null(), "{:?} has a skeleton already", object.section().c_str());
        if !object.visual().is_null() {
            own(b).skeleton = made::skeleton(object);
        }
    }
    fn has_skeleton(b: *mut Body) -> bool { !own(b).skeleton.is_null() }
    fn drop_skeleton(b: *mut Body) { let_go_of(core::mem::replace(&mut own(b).skeleton, null_mut())) }
    fn wear_skeleton(b: *mut Body) {
        let object = own(b).object;
        let shell = core::mem::replace(&mut own(b).skeleton, null_mut());
        assert!(!shell.is_null(), "{:?} has no skeleton", object.section().c_str());
        (*object.solid()).set_shell(shell);
        made::wear(shell, object);
        bodies::run(shell);
        *bodies::frame(shell) = object.place();
        bodies::tell_bones(shell);
    }
    /// Only of a model without bones, which nobody has any more
    fn make_shell(_b: *mut Body) {}
    fn has_shell(b: *mut Body) -> bool { !shell(b).is_null() }
    fn drop_shell(b: *mut Body) {
        let shell = shell(b);
        if !shell.is_null() {
            // C++ lets go of the pointer last too: whoever hears of its end may ask for it.
            made::free(shell);
            (*own(b).object.solid()).set_shell(null_mut());
        }
    }
    fn is_active(b: *mut Body) -> bool { bodies::is_active(shell(b)) }
    fn is_awake(b: *mut Body) -> bool { bodies::is_awake(shell(b)) }
    fn lies_still(_b: *mut Body) -> bool { false }
    fn rest(_b: *mut Body) {}
    fn wake(b: *mut Body) { bodies::wake(shell(b), true) }
    fn set_dead(b: *mut Body) { bodies::be_dead(shell(b)) }
    fn ignore(b: *mut Body) {
        bodies::be_exact(shell(b));
        bodies::be_dead(shell(b));
        bodies::ignore_small(shell(b));
    }
    fn collide(b: *mut Body, on: bool) { bodies::collide(shell(b), on) }
    fn body_box(b: *mut Body, size: &mut Vec3, center: &mut Vec3) { bodies::bounds(shell(b), &own(b).object.place(), size, center) }
    fn shell_to_body(b: *mut Body) { bodies::put(shell(b), &own(b).object.place()) }
    fn body_to_shell(b: *mut Body) {
        let mut place = own(b).object.place();
        bodies::place(shell(b), &mut place);
        own(b).object.set_place(place);
        *bodies::frame(shell(b)) = place;
    }
    fn set_ragdoll(b: *mut Body) { bodies::be_ragdoll(shell(b)) }
    fn follow_shell(b: *mut Body) {
        let mut place = own(b).object.place();
        bodies::shown(shell(b), &mut place);
        own(b).object.set_place(place);
    }
    fn set_speed(b: *mut Body, speed: &Vec3) { bodies::set_speed(shell(b), speed) }
    fn resist(b: *mut Body, force: f32) { bodies::resist(shell(b), force) }
    fn hit_shell(b: *mut Body, hit: &Hit) { bodies::take_hit(shell(b), &hit.point, &hit.dir, hit.impulse, hit.bone, hit.kind == kind::EXPLOSION) }
    fn freeze_others(b: *mut Body) { own(b).flown = made::freeze_others(shell(b)) }
    fn step_world() { made::step_world() }
    fn thaw_others(b: *mut Body) { made::thaw_others(shell(b), &own(b).flown) }
    fn part_of(b: *mut Body, bone: u16) -> Part { bodies::part_above(shell(b), bone) }

    // ---- the weapon in the hand
    fn grip(b: *mut Body, bones: &mut [i32; 3]) -> bool { Item::in_hands(own(b).object).inspect(|_| *bones = Item::hands_of(own(b).object)).is_some() }
    fn weapon(b: *mut Body) -> Object { Item::in_hands(own(b).object).map_or(null_mut(), |it| {
        Item::goes_to_hands(it);
        (*it).object.address()
    }) }
    fn weapon_shell(_b: *mut Body, weapon: Object) -> Shell {
        let shell = made::follower(Thing::new(weapon).expect("the hands hold a weapon"));
        crate::solids::scale(crate::object::Object::new(weapon).expect("the hands hold a weapon").solid(), shell);
        shell
    }
    fn shell_of(thing: Object) -> Shell { Thing::new(thing).and_then(Thing::body).unwrap_or(null_mut()) }
    fn drop_weapon_shell(shell: Shell) { let_go_of(shell) }
    fn first_part(shell: Shell) -> Part { bodies::part(shell, 0) }
    fn part_bone(part: Part) -> u16 { bodies::bone_of(part) }
    fn shape_count(part: Part) -> u16 { bodies::solid_count(part) }
    fn shape(part: Part, i: u16) -> Geometry { bodies::solid(part, i).cast() }
    fn move_shape(shape: Geometry, from: Part, to: Part) {
        let solid: bodies::Solid = shape.cast();
        bodies::take_solid(from, solid);
        if to.is_null() {
            made::free_solid(solid);
        } else {
            bodies::give_solid(to, solid, bodies::bone_of(to));
        }
    }
    fn shape_place(shape: Geometry, to: &mut Matrix) { *to = bodies::solid_place(shape.cast()) }
    fn part_place(part: Part, to: &mut Matrix) { *to = bodies::part_place(part) }
    fn put_part(part: Part, to: &Matrix) { bodies::put_part(part, to) }
    fn go_along(hand: Part, part: Part) {
        let (mut speed, mut spin) = (Vec3::ZERO, Vec3::ZERO);
        bodies::speed_at(hand, bodies::center(part), &mut speed);
        bodies::part_spin(hand, &mut spin);
        bodies::set_part_spin(part, &spin);
        bodies::set_part_speed(part, &speed);
    }
}

/// `hit_animation_global_params`
const TUNING: Tuning = Tuning { power: 2.0, turn_power: 3.0, least_side: 0.2, channel: 3.0, block: 0.5, weaken: 0.8, weaker: 0.5 };

fn game(random: *const Shared) -> Game {
    Game {
        random,
        now, sleep, check_place,
        has_model, is_animated, root, set_root, bone_count, bone, parent, bone_place, free_bone, overwrite, pose, fix_bone, unfix,
        motion, cycle, flinch, playing, set_channel, tuning, retune, is_moved, stop_moving,
        has_character, make_character, drop_character, wake_character, put_character, halt_character, character_speed, hit_character,
        update_character, speed, bounds, find_room,
        is_wounded, is_in_cover, is_seated, killer, is_zone, is_ground, hit_again, has_last_hit, init_pieces, break_up, update_pieces,
        forget,
        make_feet, drop_feet, update_feet, view, is_seen, make_pusher,
        update_pusher, drop_pusher, lead, play_lead, is_led, update_lead, drop_lead,
        make_skeleton, has_skeleton, drop_skeleton, wear_skeleton, make_shell, has_shell, drop_shell, is_active, is_awake, lies_still,
        rest, wake, set_dead, ignore, collide, body_box, shell_to_body, body_to_shell, set_ragdoll, follow_shell, set_speed, resist,
        hit_shell, freeze_others, step_world, thaw_others, part_of,
        grip, weapon, weapon_shell, shell_of, drop_weapon_shell, first_part, part_bone, shape_count, shape, move_shape, shape_place,
        part_place, put_part, go_along,
    }
}

/// How large and how far away it looks
unsafe fn view_of(object: Thing, to: &mut View) {
    let numbers = &(*crate::engine_device::data()).numbers;
    let ball = (*object.in_tree()).ball();
    let at = object.center().expect("somebody with a body has a model");
    *to = View {
        size: xr_rs_seen_size(&numbers.full, &numbers.right, &ball.p, ball.r),
        least_size: IK_CALC_SSA.get(),
        distance: numbers.position.sub(at).magnitude() * tanf(deg2rad(numbers.fov) * 0.5),
        always_within: IK_ALWAYS_CALC_DIST.get(),
    };
}

// ---- C interface: src/xrGame/xr_rs_body.h ------------------------------------------------------

/// Every object with a body in the world has one of these for as long as it lives.
///
/// # Safety
/// Of all that follow: `s` is there. The object has its other parts as long as it has this, and [`xr_rs_support_delete`] ends it.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_new(object: Thing, kind: Kind) {
    static GAME: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    /// Only numbers and the game's generator, which has a lock
    struct Table(Game);
    unsafe impl Send for Table {}
    unsafe impl Sync for Table {}

    let s: *mut Support = Box::into_raw(Box::<Support>::new_uninit()).cast();
    let game = &GAME.get_or_init(|| Table(game(crate::engine_core::program::random()))).0;
    let own = Own {
        object,
        splitting: Skeleton::default(),
        pieces: Pieces::default(),
        skeleton: null_mut(),
        feet: None,
        lead: None,
        pusher: None,
        last_hit: None,
        flown: made::Flown::default(),
        sound: None,
    };
    let borders = match kind {
        Kind::Player => Borders::Player,
        Kind::Person => Borders::Stalker,
        Kind::Mutant => Borders::Monster,
    };
    let mover = Box::into_raw(Mover::new(object, borders));
    if kind == Kind::Person {
        Mover::let_player_push(mover, false);
    }
    (&raw mut (*s).mover).write(mover);
    (&raw mut (*s).own).write(Box::into_raw(Box::new(own)));
    (*object.solid()).set_shell(null_mut());
    set(object, s);
    xr_rs_body_make(&raw mut (*s).body, game, &raw mut (*object.form()).place, kind);
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_delete(s: *mut Support) {
    xr_rs_body_drop(s.cast());
    let object = (*(*s).own).object;
    if let Some(sound) = (*(*s).own).sound.take() {
        sound.stop();
    }
    drop(Box::from_raw((*s).own));
    set(object, null_mut());
    Mover::free((*s).mover);
    drop(Box::from_raw(s.cast::<MaybeUninit<Support>>()));
}

/// `in_Load`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_load(s: *mut Support, ini: *mut c_void, section: *const c_char) {
    xr_rs_body_load(s.cast(), &crate::whole::config(), section);
    pieces::load(&raw mut (*(*s).own).pieces, ini.cast(), CStr::from_ptr(section), false);
}

/// `in_NetSpawn`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_appear(s: *mut Support, entity: *mut c_void, record: *mut AbstractFields) {
    let own = (*s).own;
    let object = (*own).object;
    (*own).last_hit = None;
    if let Some(section) = (*record).name.c_str() {
        xr_rs_body_learn(s.cast(), &crate::whole::config(), section.as_ptr());
    }
    if !xr_rs_body_appear(s.cast()) {
        return;
    }
    skeleton::appear(&raw mut (*own).splitting, object.solid(), entity, Entity::new(record));
    xr_rs_body_appeared(s.cast());
    let ini = (*object.life()).ini;
    if !ini.is_null() {
        const LINE: &CStr = c"controller_can_be_moved_by_player";
        let config = crate::whole::config_of(ini);
        if let Some(may) = Section::new(&config, c"physics").ask_text(LINE, false) {
            Mover::let_player_push((*s).mover, crate::materials::is_true(may.to_bytes()));
        }
    }
}

/// `SpawnInitPhysics`
pub(crate) unsafe fn begin(s: *mut Support, record: *mut AbstractFields) {
    const LEFT: &CStr = c"hack_terrible_donot_collide_on_spawn";
    let object = (*(*s).own).object;
    let settings = models::settings(model_of(object));
    let has_feet = !settings.is_null() && crate::whole::has_section_in(settings, c"ik");
    let config = crate::whole::config();
    let is_left = object.section().c_str().and_then(|name| Section::new(&config, name).ask_text(LEFT, false).map(|line| crate::materials::is_true(line.to_bytes())));
    xr_rs_body_begin(s.cast(), has_feet, is_left == Some(true));

    // Bones that do not fit the body as it is now
    use crate::solids::skeleton::flags::SAVED_DATA as SAVED;
    let saved = Entity::new(record).of::<PHSkeletonFields>();
    if saved.flags & SAVED != 0 && saved.bones.bones.all().len() != state_count(s) {
        saved.flags &= !SAVED;
        saved.bones.bones.resize(0);
    }
}

/// `PHGetSyncItemsNumber`: how many places a saved game has of it
unsafe fn state_count(s: *mut Support) -> usize {
    if Mover::is_there((*s).mover) {
        return 1;
    }
    let shell = (*(*(*s).own).object.solid()).shell();
    if shell.is_null() { 0 } else { bodies::part_count(shell).into() }
}

/// `in_ChangeVisual`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_change(s: *mut Support) {
    let object = (*(*s).own).object;
    if is_animated(s.cast()) {
        if let Some(section) = object.section().c_str() {
            xr_rs_body_learn(s.cast(), &crate::whole::config(), section.as_ptr());
        }
    }
    xr_rs_body_change(s.cast());
}

/// `in_Hit`. The body changes where the hit goes and how hard.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_hit(s: *mut Support, blow: *mut Blow, kills: bool) {
    (*(*s).own).last_hit = ((*blow).kind != kind::COUNT as u32).then_some(*blow);
    be_hit(s, blow, kills);
}

unsafe fn be_hit(s: *mut Support, blow: *mut Blow, kills: bool) {
    let b = *blow;
    let PackedPlace(point) = b.place;
    let mut hit = Hit {
        who: b.who.map_or(null_mut(), Thing::address),
        dir: b.dir,
        point,
        power: b.power,
        impulse: b.impulse,
        kind: b.kind,
        bone: b.bone,
        weapon: b.weapon_id,
    };
    xr_rs_body_hit(s.cast(), &mut hit, kills);
    ((*blow).dir, (*blow).impulse) = (hit.dir, hit.impulse);
}

/// `in_NetRelcase`: an object goes.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_forget(s: *mut Support, object: Thing) {
    Mover::forget((*s).mover, object);
    let last = &mut (*(*s).own).last_hit;
    if last.as_ref().is_some_and(|hit| hit.who == Some(object)) {
        *last = None;
    }
}

/// `destroy_imotion`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_stop_dying(s: *mut Support) {
    drop_lead(s.cast());
}

/// `interactive_motion`: its death is an animation still.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_is_dying(s: *mut Support) -> bool {
    is_led(s.cast())
}

/// `on_create_anim_mov_ctrl`, `on_destroy_anim_mov_ctrl`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_is_moved(s: *mut Support, on: bool) {
    Mover::only_show((*s).mover, on);
}

pub(crate) unsafe fn how_fast(s: *mut Support) -> Vec3 {
    let shell = (*(*(*s).own).object.solid()).shell();
    if shell.is_null() || !bodies::is_active(shell) {
        return Mover::own_speed((*s).mover);
    }
    let mut speed = Vec3::ZERO;
    bodies::speed(shell, &mut speed);
    speed
}

/// `physics_shell` of the renderer: what pushes its surroundings while an animation moves it. Null if nothing does
#[no_mangle]
pub unsafe extern "C" fn xr_rs_support_pusher(s: *const Support) -> bodies::Shell {
    (*(*s).own).pusher.as_ref().map_or(null_mut(), Follower::shell)
}

/// `PlayLegs`: an animation that its feet follow. For any thread
#[no_mangle]
pub unsafe extern "C" fn xr_rs_support_walk_as(s: *const Support, blend: *const models::Blend) {
    if let Some(feet) = &(*(*s).own).feet {
        feet.walk_as(blend);
    }
}

/// The feet of somebody whose bones are being calculated. For any thread
pub(crate) unsafe fn feet_of<'a>(s: *const Support) -> Option<&'a Feet> {
    s.as_ref().and_then(|s| (*s.own).feet.as_ref())
}

/// Its object finds it from now on.
unsafe fn set(object: Thing, s: *mut Support) {
    (&raw mut (*object.solid()).support).write_unaligned(s);
}

/// What it holds in the hand while it dies
pub(crate) unsafe fn in_hand(s: *const Support) -> Object {
    (*s).body.weapon
}

/// How much of a blow by it hurts, if that is its own
pub(crate) unsafe fn softens(s: *const Support) -> Option<f32> {
    (*s).body.has_fall_damage.then(|| (*s).body.fall_damage)
}

/// Null if it has no body
pub(crate) unsafe fn of(object: Thing) -> *mut Support {
    if object.is(Of::PhysicsShellHolder) { object.support() } else { null_mut() }
}

impl Support {
    /// Whether it has this in its hand and sees to its place: `has_shell_collision_place`
    pub(crate) fn holds(&self, thing: Thing) -> bool {
        self.body.weapon == thing.address()
    }

    /// What is left of it if it is torn. None for null
    pub(crate) unsafe fn pieces(s: *mut Support) -> Option<*mut Pieces> {
        (!s.is_null()).then(|| &raw mut (*(*s).own).pieces)
    }
}

/// `in_NetSave`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_support_saves(s: *mut Support, packet: &mut NetPacket) {
    let own = (*s).own;
    skeleton::save(&raw mut (*own).splitting, (*own).object.solid(), packet);
}

/// `CPHSoundPlayer::Play`: what it sounds like when it runs into something
pub(crate) unsafe fn sound_at(s: *mut Support, pair: &Meeting, at: &Vec3) {
    if s.is_null() {
        return;
    }
    let own = &mut *(*s).own;
    if own.sound.as_ref().is_some_and(Sound::is_playing) || !(how_fast(s).square_magnitude() > 0.01) {
        return;
    }
    let sound = Sound::like(whole::any(pair.collision_sounds()));
    sound.play_by_at(own.object.address(), at);
    own.sound = Some(sound);
}
