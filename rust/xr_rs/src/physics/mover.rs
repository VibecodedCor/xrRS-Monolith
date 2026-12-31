//! Who walks in the game: `CPHMovementControl`, what moves the [`Figure`] of the player, of a stalker or of a mutant in each frame. It follows
//! the keys or a path, jumps, is pushed and hit, falls, changes its size and finds out whether it has left the level.
//!
//! The game has a [`Mover`] in each of its `CPHMovementControl`, and reads it. Where a path leads is in [`super::way`].
//! The C interface is `src/xrGame/xr_rs_mover.h`.
//!
//! What it asks the game may come back here, so nothing keeps a reference to a mover while it asks.

#![allow(clippy::missing_safety_doc)] // All of it works on characters of C++ and on the one world.

use super::contacts::{material, Material, Meeting};
use super::figure::*;
use super::holders::holders;
use super::islands;
use super::kinds::object_of;
use super::objects::xr_rs_ph_object_step;
use super::ode::bodies::{attach, dBodySetGravityMode};
use super::ode::joints::dJointCreateContact;
use super::ode::shapes::dGeomGetBody;
use super::room::{fit, Fit};
use super::shapes::data_of;
use super::walker::{Carried, Character};
use super::way::{Point, Way};
use super::world::world;
use crate::cdb::{ray_query, LevelModel};
use crate::leftovers::rules::is_tried_again;
use crate::math::scalar::{i_ceil, is_zero};
use crate::math::{Vec3, EPS_S};
use crate::mutants::settings::needed;
use crate::object::Object;
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use std::ffi::{c_char, c_void, CStr, CString};
use std::mem::{offset_of, size_of};
use std::ptr::{addr_of_mut, null_mut};

/// `CPHMovementControl::EEnvironment`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ground {
    Below = 0,
    /// On a ladder
    Wall = 1,
    Air = 2,
}

type Box3 = [Vec3; 2];

/// A mutant that jumps at its enemy
#[repr(C)]
pub struct Enemy {
    pub(super) from: Vec3,
    pub(super) enemy: Vec3,
    /// How much of the jump is over
    pub(super) share: f32,
    /// Where both are in the graph of the level
    pub(super) vertex: u32,
    pub(super) enemy_vertex: u32,
}

/// `XrRsMoverGame`: what the game knows
#[repr(C)]
pub struct Game {
    /// `CreateCharacter`, `DestroyCharacter`
    pub(super) make: unsafe extern "C-unwind" fn(*mut Mover),
    pub(super) destroy: unsafe extern "C-unwind" fn(*mut Mover),
    /// Tells the figure what kind of hit it is to fall on this material.
    pub(super) harms: unsafe extern "C-unwind" fn(*mut Mover, u16),
    /// Tells what it has hit, which may change what that costs.
    pub(super) crashed: unsafe extern "C-unwind" fn(*mut Mover),
    /// False: this is no mutant that aims at an enemy.
    pub(super) enemy: unsafe extern "C-unwind" fn(*mut Mover, *mut Enemy) -> bool,
}

const BOXES: usize = 4;

/// `XrRsMover`: the fields of `CPHMovementControl`
#[repr(C)]
pub struct Mover {
    pub(super) figure: *mut Figure,
    game: *const Game,
    /// `gcontact_Initiator`
    pub(super) by: *mut c_void,
    /// The step until which nothing hurts, or all bits set
    safe_until: u64,
    /// `eOldEnvironment`, `eEnvironment`
    ground_before: Ground,
    ground: Ground,
    /// The box of now, and all it can have
    pub(super) size: Box3,
    sizes: [Box3; BOXES],
    which: u32,
    /// When a box did not fit, or all bits set, and where that was
    tried_at: [u32; BOXES],
    tried_in: [Vec3; BOXES],

    pub(crate) mass: f32,
    pub(super) least_crash: f32,
    deadly_crash: f32,
    pub(super) damage_factor: f32,
    pub(super) air_control: f32,

    pub(super) speed: Vec3,
    pub(super) place: Vec3,
    /// Of the path: the nearest place on it, where it leads there, how far away it is, and the point before it
    path_place: Vec3,
    path_dir: Vec3,
    path_distance: f32,
    path_start: i32,

    /// `fActualVelocity`, `fContactSpeed`
    pub(super) actual_speed: f32,
    pub(super) crash_speed: f32,
    /// `vExternalImpulse`
    push: Vec3,
    /// `gcontact_Power`, `gcontact_HealthLost`
    crash_power: f32,
    pub(super) crash_cost: f32,
    /// How many borders of the level it has crossed to the outside
    outside: i32,
    /// `bSleep`, `gcontact_Was`
    sleeps: i32,
    has_landed: i32,
    is_pushed: bool,
    /// `bNonInteractiveMode`: it is only put where its object is.
    pub(super) only_shown: bool,
    /// `b_exect_position`: it is to be exactly on the path.
    exact: bool,

    // What only `walker.rs` knows about
    /// `ALife::EHitType` of the last crash
    pub(super) harm: u32,
    pub(crate) character: Character,
    /// Null if it carries nothing
    pub(crate) carried: Carried,
    pub(super) object: Option<Object>,
    pub(super) is_player: bool,
}

const _: () = assert!(
    offset_of!(Mover, safe_until) == 24 && offset_of!(Mover, mass) == 228 && offset_of!(Mover, outside) == 332 && offset_of!(Mover, harm) == 348 && offset_of!(Mover, character) == 352 && size_of::<Mover>() == 384 && size_of::<Game>() == 40
);

fn size(b: &Box3) -> Vec3 {
    b[1].sub(b[0])
}

/// `Fbox::getradius`
fn radius(b: &Box3) -> f32 {
    size(b).mul(0.5).magnitude()
}

/// `ALife::EHitType`
mod hit {
    pub const BURN: u32 = 0;
    pub const SHOCK: u32 = 1;
    pub const WOUND: u32 = 5;
    pub const STRIKE: u32 = 7;
    pub const EXPLOSION: u32 = 8;
}

impl Mover {
    pub(crate) fn ground(&self) -> Ground {
        self.ground
    }
    /// It has met something hard in the last step.
    pub(crate) fn has_landed(&self) -> bool {
        self.has_landed != 0
    }
    pub(crate) fn crash_speed(&self) -> f32 {
        self.crash_speed
    }
    pub(crate) fn crash_power(&self) -> f32 {
        self.crash_power
    }
    /// What the last crash takes from the health
    pub(crate) fn crash_cost(&self) -> f32 {
        self.crash_cost
    }
    pub(crate) fn speed_now(&self) -> f32 {
        self.actual_speed
    }
    pub(crate) fn velocity(&self) -> Vec3 {
        self.speed
    }
    pub(crate) fn where_it_is(&self) -> Vec3 {
        self.place
    }
    pub(crate) fn is_asleep(&self) -> bool {
        self.sleeps != 0
    }
    pub(crate) fn does_not_sleep(&mut self) {
        self.sleeps = 0;
    }
    /// Beyond the borders of the level
    pub(crate) fn is_outside(&self) -> bool {
        self.outside > 0
    }
    /// The player was there when the game was saved.
    pub(crate) fn begins_outside(&mut self) {
        self.outside = 1;
    }
    pub(crate) fn set_air_control(&mut self, control: f32) {
        self.air_control = control;
    }
    /// The figure, if it is in the world
    pub(super) unsafe fn body<'a>(m: *const Mover) -> Option<&'a mut Figure> {
        (*m).figure.as_mut().filter(|f| f.exists)
    }

    // ---- for whoever is on a way ----

    /// `CharacterExist`
    pub(crate) unsafe fn is_there(m: *const Mover) -> bool {
        Mover::body(m).is_some()
    }

    /// `Environment`: nothing is under it.
    pub(crate) unsafe fn is_in_air(m: *const Mover) -> bool {
        (*m).ground == Ground::Air
    }

    /// `IsCharacterEnabled`
    pub(crate) unsafe fn is_awake(m: *const Mover) -> bool {
        (*(*m).figure).is_awake() || (*m).is_pushed || (*m).only_shown
    }

    /// `PhysicsOnlyMode`: nobody else moves it now
    pub(crate) unsafe fn is_on_its_own(m: *const Mover) -> bool {
        Mover::body(m).is_some_and(|f| f.is_awake() && (f.state.jumping || f.state.jumps || f.only_moves))
    }

    /// `GetPosition`
    pub(crate) unsafe fn at(m: *const Mover) -> Vec3 {
        (*m).place
    }

    /// `SetPosition` and `DisableCharacter`: it is exactly there, and nothing moves it.
    pub(crate) unsafe fn put_to_rest(m: *mut Mover, place: Vec3) {
        (*m).place = place;
        (*(*m).figure).put(place);
        (*(*m).figure).sleep();
        (*m).exact = true;
    }

    pub(crate) unsafe fn keep_exact(m: *mut Mover) {
        (*m).exact = true;
    }

    /// `SetCharacterVelocity`
    pub(crate) unsafe fn push_on(m: *mut Mover, speed: Vec3) {
        if let Some(f) = (*m).figure.as_ref() {
            f.set_speed(speed);
        }
    }

    /// `SetVelocity` to nothing
    pub(crate) unsafe fn stop(m: *mut Mover) {
        (*m).speed = Vec3::ZERO;
        Mover::push_on(m, Vec3::ZERO);
    }

    /// `GetXZActVelInGoingDir`: how fast it comes ahead on its path
    pub(crate) unsafe fn speed_ahead(m: *const Mover) -> f32 {
        let (dir, speed) = ((*m).path_dir, (*m).speed);
        let ahead = dir.x * speed.x + dir.z * speed.z;
        if ahead > crate::math::EPS_L { ahead } else { 0.0 }
    }

    unsafe fn change_box(m: *mut Mover, which: u32, unless_same: bool) {
        if unless_same && (*m).which == which {
            return;
        }
        (*m).which = which;
        if let Some(size) = (&(*m).sizes).get(which as usize) {
            (*m).size = *size;
        }
        if let Some(f) = Mover::body(m) {
            f.resize(size(&(*m).size));
        }
    }

    /// `InterpolateBox`: `share` of the way to another box
    unsafe fn grow(m: *mut Mover, which: u32, share: f32) {
        if (*m).which == which {
            return;
        }
        if let Some(f) = Mover::body(m) {
            f.resize(size(&(*m).size).mul(1.0 - share).add(size(&(&(*m).sizes)[which as usize]).mul(share)));
        }
    }

    /// What pushes it from outside becomes a force.
    unsafe fn let_push(m: *mut Mover) {
        if (*m).is_pushed {
            (*(*m).figure).add_force((*m).push);
            (*m).push = Vec3::ZERO;
            (*m).is_pushed = false;
        }
    }

    unsafe fn push_with(m: *mut Mover, push: Vec3) {
        (*m).push = (*m).push.add(push);
        (*m).is_pushed = true;
    }

    /// `ApplyImpulse`
    unsafe fn give_impulse(m: *mut Mover, dir: Vec3, impulse: f32) {
        if !is_zero(impulse, EPS_S) {
            Mover::push_with(m, dir.mul(impulse / step_time()));
            (*(*m).figure).push(dir, impulse);
        }
    }

    /// `UpdateCollisionDamage`
    unsafe fn feel_crash(m: *mut Mover) {
        (*m).by = null_mut();
        let f = (*m).figure;
        let speed = (*f).crash();
        ((*m).crash_speed, (*m).crash_power, (*m).crash_cost) = (0.0, 0.0, 0.0);
        if (*m).safe_until != u64::MAX {
            if (*world()).steps < (*m).safe_until {
                return;
            }
            (*m).safe_until = u64::MAX;
        }
        let (least, deadly) = ((*m).least_crash, (*m).deadly_crash);
        ((*m).crash_speed, (*m).crash_power) = (speed, speed / deadly);
        if speed > least {
            (*m).crash_cost = (speed - least) / (deadly - least);
            ((*(*m).game).harms)(m, *(*f).ground);
        }
    }

    /// `CheckEnvironment`
    unsafe fn look_down(m: *mut Mover) {
        let f = &*(*m).figure;
        (*m).ground_before = (*m).ground;
        (*m).ground = if f.state.lost_control {
            Ground::Air
        } else if f.is_climbing() {
            Ground::Wall
        } else {
            Ground::Below
        };
    }

    /// `TraceBorder`: walls of harmful material are the end of the level. Has it gone through one?
    unsafe fn cross_borders(m: *mut Mover, before: Vec3) {
        let way = (*m).place.sub(before);
        let sqr = way.square_magnitude();
        if sqr == 0.0 {
            return;
        }
        let length = sqr.sqrt();
        let dir = way.mul(1.0 / length);
        let game = &*(*world()).game;
        let Some(level) = (game.level)().as_ref().and_then(LevelModel::view) else { return };
        ray_query(level, before, dir, length, 0, &mut |hit| {
            if (*(game.material)((hit.dummy & 0x3fff) as u16)).is(material::HARMFUL) {
                let [a, b, c] = hit.verts;
                let normal = b.sub(a).cross(c.sub(b));
                (*m).outside += if dir.dot(normal) < 0.0 { 1 } else { -1 };
            }
        });
    }

    /// `Calculate`, by keys
    unsafe fn walk(m: *mut Mover, accel: &mut Vec3, camera: Vec3, jump: f32) {
        let f = (*m).figure;
        let before = (*m).place;
        (*m).place = (*f).shown();
        if (*m).is_pushed {
            *accel = accel.add((*m).push);
        }
        Mover::let_push(m);

        (*f).camera = camera;
        (*f).state.max_speed = accel.magnitude() / 10.0;
        (*f).accelerate(*accel);
        if !is_zero(jump, EPS_S) {
            (*f).jump(*accel);
        }
        (*m).speed = (*f).speed_of_step();
        (*m).actual_speed = (*m).speed.magnitude();
        (*m).has_landed = (*f).has_landed().into();

        Mover::feel_crash(m);
        ((*(*m).game).crashed)(m);
        Mover::cross_borders(m, before);
        Mover::look_down(m);
        (*m).sleeps = 0;
        (*f).forget_crash();
    }

    /// `MakeJumpPath`: a mutant in the air has a path to its enemy, and is drawn aside to it.
    unsafe fn aim(m: *mut Mover) -> Option<(Vec3, [Point; 2])> {
        let f = (*m).figure;
        if !(*f).state.jumping && !(*f).state.jumps {
            return None;
        }
        let mut e = Enemy { from: Vec3::ZERO, enemy: Vec3::ZERO, share: 0.0, vertex: 0, enemy_vertex: 0 };
        if !((*(*m).game).enemy)(m, &mut e) {
            return None;
        }
        let (speed, to_enemy) = ((*f).speed(), e.enemy.sub(e.from));
        if speed.magnitude() < 0.00001 || speed.angle_to(to_enemy) > 90.0 * std::f32::consts::PI / 180.0 {
            return None;
        }
        let ahead = speed.normalize();
        let mut aside = to_enemy.sub(ahead.mul(to_enemy.dot(ahead))).mul(8.0).mul(e.share);
        aside.y = 0.0;
        let point = |position, vertex| Point { position, vertex, velocity: 0 };
        Some((aside, [point(e.from, e.vertex), point(e.enemy, e.enemy_vertex)]))
    }

    /// `Calculate`, along a path. `travel`: the point that it has come to. `back`: how strongly it is drawn back to the path
    unsafe fn follow(m: *mut Mover, path: &[Point], speed: f32, travel: &mut u32, back: f32, at: Vec3) {
        let aimed = Mover::aim(m);
        let path = match &aimed {
            Some((_, path)) => {
                *travel = 0;
                path
            }
            None => path,
        };
        if (*m).only_shown {
            (*m).place = at;
        }
        let Some(f) = Mover::body(m).map(|f| f as *mut Figure) else { return };
        if (*m).only_shown {
            (*f).put(at);
            return;
        }
        (*m).place = (*f).shown();
        let mut q = Way {
            at: (*m).place,
            back,
            foot: (*f).state.radius,
            is_exact: (*m).exact,
            push: (*m).is_pushed.then_some((*m).push),
            point: (*m).path_place,
            along: (*m).path_dir,
            distance: (*m).path_distance,
            start: (*m).path_start,
            travel: *travel,
            speed,
            dir: Vec3::ZERO,
            is_lost: false,
        };
        q.decide(path);
        assert!(!q.is_lost, "Must be after line");
        ((*m).path_place, (*m).path_dir, (*m).path_distance, (*m).path_start) = (q.point, q.along, q.distance, q.start);
        *travel = q.travel;
        Mover::let_push(m);

        (*f).state.max_speed = q.speed;
        (*f).accelerate(aimed.map_or(q.dir, |(aside, _)| aside));
        (*m).speed = (*f).last_move;
        (*m).actual_speed = (*m).speed.magnitude();
        (*m).has_landed = (*f).has_landed().into();
        Mover::feel_crash(m);
        Mover::look_down(m);
        (*m).sleeps = 0;
        (*m).exact = false;
    }

    /// `ActivateBoxDynamic`: gets another box, if there is room for it. One that did not fit is not tried again at once.
    unsafe fn change_box_if_it_fits(m: *mut Mover, which: u32, tries: i32, steps: i32, deep: f32) -> bool {
        let i = which as usize;
        let f = (*m).figure;
        let exists = !f.is_null() && (*f).exists;
        if exists && (&(*m).tried_at)[i] != u32::MAX && !is_tried_again((*f).now(), (&(*m).tried_at)[i], (*f).place(), (&(*m).tried_in)[i]) {
            return false;
        }
        if f.is_null() || !(*f).owner.is_null() && !(holders().shell)((*f).owner.cast()).is_null() {
            return false;
        }
        let old = (*m).which;
        let slept = exists && !(*f).is_awake();
        if exists && which == old {
            return true;
        }
        if !exists {
            ((*(*m).game).make)(m);
        }
        let (speed, place) = ((*f).speed(), (*f).feet());

        let new = radius(&(&(*m).sizes)[i]);
        let on_level = (*f).on_level();
        let q = if exists {
            Fit { size: (radius(&(*m).size) - new).abs(), deep, tries, steps, on_level }
        } else {
            Fit { size: new, deep: 0.1, tries: 20, steps: 1, on_level }
        };
        let stands = || Mover::walk(m, &mut { Vec3::ZERO }, Vec3::new(1.0, 0.0, 0.0), 0.0);
        let fits = fit(f, &q, &stands, &|share| Mover::grow(m, which, share));
        if fits {
            Mover::change_box(m, which, false);
        } else {
            if !exists {
                ((*(*m).game).destroy)(m);
            } else if slept {
                (*f).sleep();
            }
            Mover::change_box(m, old, false);
            Mover::set_speed(m, speed);
            xr_rs_ph_figure_straighten(&*f);
            (*m).place = place;
            (*f).put(place);
        }
        Mover::set_speed(m, speed);
        if !fits && exists {
            (&mut (*m).tried_at)[i] = (*f).now();
            (&mut (*m).tried_in)[i] = (*f).place();
        } else {
            (&mut (*m).tried_at)[i] = u32::MAX;
        }
        fits
    }

    /// `SetVelocity`
    pub(crate) unsafe fn set_speed(m: *mut Mover, speed: Vec3) {
        (*m).speed = speed;
        if let Some(f) = (*m).figure.as_ref() {
            f.set_speed(speed);
        }
    }

    /// `VirtualMoveTo`: how far it would get to a place, alone in the world. It stays where it is.
    unsafe fn would_get(m: *mut Mover, to: Vec3) -> Vec3 {
        let f = (*m).figure;
        let saved = (*f).moment();
        let callback = (*f).callback;
        (*f).set_callback(Some(moves_alone));
        xr_rs_ph_figure_set_callback_data(&mut *f, (*(*f).object).game.cast());
        xr_rs_ph_figure_look_at_contacts(&mut *f, false);
        dBodySetGravityMode((*f).body, 0);

        const MOST_STEPS: u32 = 20;
        let way = to.sub((*m).place);
        let distance = way.magnitude();
        let mut end = to;
        if !is_zero(distance, EPS_S) {
            // At one metre a second, or faster if that takes too long
            let steps = distance / step_time();
            let whole = steps.ceil();
            let whole = if whole > MOST_STEPS as f32 { MOST_STEPS as f32 } else { whole };
            let speed = distance / (step_time() * whole);
            let force = way.mul(speed * (*f).mass / step_time() / distance);
            (*f).wake();
            for _ in 0..(i_ceil(steps) as u32).min(MOST_STEPS) {
                (*f).set_speed(Vec3::ZERO);
                (*f).set_force(force);
                xr_rs_ph_object_step((*f).object);
            }
            end = (*f).feet();
        }

        (*f).set_callback(callback);
        xr_rs_ph_figure_look_at_contacts(&mut *f, true);
        dBodySetGravityMode((*f).body, 1);
        xr_rs_ph_figure_set_callback_data(&mut *f, null_mut());
        (*f).go_back(&saved);
        end
    }
}

unsafe fn step_time() -> f32 {
    *(*(*world()).settings).step
}

/// `virtual_move_collide_callback`: what it touches stops it, and is not moved itself.
unsafe extern "C-unwind" fn moves_alone(collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    if !*collides {
        return;
    }
    *collides = false;
    let (own, other) = if is_first { (0, 1) } else { (1, 0) };
    // The material of its own shape: a mistake of the C++
    if (*[first, second][own].cast::<Material>()).is(material::PASSABLE) {
        return;
    }
    let shapes = (*c).geom.shapes;
    let mine = data_of(shapes[own]);
    if data_of(shapes[other]).as_ref().is_some_and(|data| data.others[0] == (*mine).others[0]) {
        return;
    }
    (*c).friction = 0.0;
    (*c).soft_cfm = 0.01;
    let w = world();
    let joint = dJointCreateContact(null_mut(), (*w).contacts, c.cast()).cast();
    let object = object_of((*mine).callback_data.cast());
    islands::connect_joint(islands::active(addr_of_mut!((*object).island)), joint);
    let mut bodies = [null_mut(); 2];
    bodies[own] = dGeomGetBody(shapes[own]);
    attach(joint, bodies[0], bodies[1]);
}

// ---- C interface: src/xrGame/xr_rs_mover.h -----------------------------------------------------

/// The memory of a mover. `game` must stay.
pub(crate) unsafe fn xr_rs_mover_init(m: *mut Mover, game: *const Game) {
    m.cast::<u8>().write_bytes(0, size_of::<Mover>());
    let m = &mut *m;
    m.game = game;
    m.safe_until = u64::MAX;
    (m.ground_before, m.ground) = (Ground::Air, Ground::Air);
    m.size = [Vec3::new(-0.35, 0.0, -0.35), Vec3::new(0.35, 1.6, 0.35)];
    m.which = u32::MAX;
    m.mass = 100.0;
    (m.least_crash, m.deadly_crash) = (12.0, 25.0);
    m.damage_factor = 1.0;
    m.path_dir = Vec3::new(0.0, 0.0, 1.0);
    m.exact = true;
}

/// `ph_box<which>_center` and `_size`, half of it. A player can be told another height of its middle, and is taller by
/// `taller`.
fn read_box(from: &Section, which: u32, taller: f32, height: Option<f32>) -> Box3 {
    let line = |what| {
        let [x, y, z] = needed(from, &CString::new(format!("ph_box{which}_{what}")).unwrap());
        Vec3::new(x, y, z)
    };
    let (mut center, mut half) = (line("center"), line("size"));
    half.y += taller;
    if let Some(height) = height {
        center.y = height;
        half.y += height;
    }
    [center.sub(half), center.add(half)]
}

impl Mover {
    /// `SetBox`
    fn set_box(&mut self, which: u32, size: Box3) {
        self.sizes[which as usize] = size;
        self.size = size;
    }
}

/// `CPHMovementControl::Load`. Returns which borders stop it, an `ERestrictionType`, or -1 if the config does not say.
///
/// # Safety
/// `config` keeps to `xr_rs_config.h`, and `section` is a text with a zero byte at its end.
pub(crate) unsafe fn xr_rs_mover_read(m: &mut Mover, config: *const Config, section: *const c_char) -> i32 {
    let mut borders = -1;
    until_thrown(|| {
        let from = Section::new(&*config, CStr::from_ptr(section));
        for which in [1, 0] {
            m.set_box(which, read_box(&from, which, 0.0, None));
        }
        m.least_crash = from.float(c"ph_crash_speed_min");
        m.deadly_crash = from.float(c"ph_crash_speed_max");
        m.mass = from.float(c"ph_mass");
        if let Some(name) = from.ask_text(c"actor_restrictor", false) {
            let all = [("actor", 4), ("medium_monster", 2), ("stalker", 0), ("none", 3)];
            borders = all.iter().find(|(own, _)| name.to_bytes().eq_ignore_ascii_case(own.as_bytes())).map_or(0, |&(_, id)| id);
        }
        m.damage_factor = from.float_if(c"ph_collision_damage_factor").unwrap_or(m.damage_factor);
    });
    borders
}

/// One of the player's boxes. `height` may be null.
///
/// # Safety
/// See above.
pub(crate) unsafe fn xr_rs_mover_read_box(m: &mut Mover, config: *const Config, section: *const c_char, which: u32, taller: f32, height: Option<&f32>) {
    until_thrown(|| m.set_box(which, read_box(&Section::new(&*config, CStr::from_ptr(section)), which, taller, height.copied())));
}

/// It is in the world now: no box has been tried yet.
pub(crate) unsafe fn xr_rs_mover_begin(m: &mut Mover) {
    m.tried_at = [u32::MAX; BOXES];
    m.tried_in = [m.place; BOXES];
}

/// The size of its box
pub(crate) fn xr_rs_mover_size(m: &Mover, out: &mut Vec3) {
    *out = size(&m.size);
}

pub(crate) unsafe fn xr_rs_mover_change_box(m: *mut Mover, which: u32, unless_same: bool) {
    Mover::change_box(m, which, unless_same);
}

pub(crate) unsafe fn xr_rs_mover_change_box_if_it_fits(m: *mut Mover, which: u32, tries: i32, steps: i32, deep: f32) -> bool {
    Mover::change_box_if_it_fits(m, which, tries, steps, deep)
}

/// By keys. `accel` gets what pushes it from outside too.
pub(crate) unsafe fn xr_rs_mover_walk(m: *mut Mover, accel: &mut Vec3, camera: &Vec3, jump: f32) {
    Mover::walk(m, accel, *camera, jump);
}

/// Along a path. `at`: where its object is
pub(crate) unsafe fn xr_rs_mover_follow(
    m: *mut Mover,
    path: *const Point,
    count: usize,
    speed: f32,
    travel: &mut u32,
    back: f32,
    at: &Vec3,
) {
    let path = if count == 0 { &[] } else { std::slice::from_raw_parts(path, count) };
    Mover::follow(m, path, speed, travel, back, *at);
}

pub(crate) unsafe fn xr_rs_mover_push(m: *mut Mover, push: &Vec3) {
    Mover::push_with(m, *push);
}

/// `GetVelocityActual`
pub(crate) unsafe fn actual_speed(m: *const Mover) -> f32 {
    (*m).actual_speed
}

/// `Environment() == peOnGround`, and what it weighs
pub(crate) unsafe fn stands(m: *const Mover) -> (bool, f32) {
    ((*m).ground == Ground::Below, (*m).mass)
}

pub(crate) unsafe fn xr_rs_mover_impulse(m: *mut Mover, dir: &Vec3, impulse: f32) {
    Mover::give_impulse(m, *dir, impulse);
}

/// `ApplyHit`. `kind`: an `ALife::EHitType`
pub(crate) unsafe fn xr_rs_mover_hit(m: *mut Mover, dir: &Vec3, impulse: f32, kind: u32) {
    if !(*(*m).figure).is_player {
        return;
    }
    if matches!(kind, hit::BURN | hit::SHOCK | hit::STRIKE | hit::WOUND) && (*m).ground != Ground::Air {
        Mover::set_speed(m, Vec3::ZERO);
    }
    if matches!(kind, hit::EXPLOSION | hit::WOUND) {
        Mover::give_impulse(m, *dir, impulse);
    }
}

/// `JumpV`
pub(crate) unsafe fn xr_rs_mover_jump(m: *mut Mover, speed: &Vec3) {
    let f = (*m).figure;
    (*f).wake();
    (*f).jump(*speed);
}

/// Jumps from one place to another in this time.
pub(crate) unsafe fn xr_rs_mover_leap(m: *mut Mover, from: &Vec3, to: &Vec3, time: f32) {
    let mut speed = to.sub(*from).mul(1.0 / time);
    speed.y += time * (*world()).gravity / 2.0;
    xr_rs_mover_jump(m, &speed);
}

/// The time of the jump that needs the least speed
pub(crate) unsafe fn xr_rs_mover_leap_time(from: &Vec3, to: &Vec3) -> f32 {
    (2.0 * to.sub(*from).magnitude() / (*world()).gravity).sqrt()
}

/// `TryPosition`: somebody who is not the player goes there at once, if nothing is in the way. `frame`: seconds
pub(crate) unsafe fn xr_rs_mover_try(m: *mut Mover, to: &Vec3, frame: f32) -> bool {
    let Some(f) = Mover::body(m).map(|f| f as *mut Figure) else {
        (*m).place = *to;
        return true;
    };
    let is_there = !(*f).is_player && !(*f).only_moves && Figure::go(f, *to, frame) && !(*m).is_pushed;
    (*m).place = (*f).feet();
    is_there
}

pub(crate) unsafe fn xr_rs_mover_would_get(m: *mut Mover, to: &Vec3, out: *mut Vec3) {
    *out = Mover::would_get(m, *to);
}

/// `UpdateObjectBox`: a stalker keeps the player further away on the side from which they are seen. `half`: of the box around the stalker
pub(crate) unsafe fn xr_rs_mover_meet_player(m: *mut Mover, player: *mut Figure, half: &Vec3, right: &Vec3, ahead: &Vec3, camera: &Vec3) {
    let Some(f) = Mover::body(m).map(|f| f as *mut Figure) else { return };
    if player.is_null() || !(*player).exists {
        return;
    }
    let dot = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
    let flat = |v: &Vec3| [v.x, v.z];
    let mut to = flat(&(*f).place().sub((*player).place()));
    let distance = dot(to, to).sqrt();
    if distance > 2.0 {
        return;
    }
    if distance > EPS_S {
        to = to.map(|x| x * (1.0 / distance));
    }
    let mut camera = flat(camera);
    let length = dot(camera, camera).sqrt();
    if length != 0.0 {
        camera = camera.map(|x| x / length);
    }
    let reach = (dot(to, flat(right)) * half.x).abs() + (dot(to, flat(ahead)) * half.z).abs();

    Mover::walk(m, &mut { Vec3::ZERO }, Vec3::new(1.0, 0.0, 0.0), 0.0);
    (*f).object_radius = reach * dot(to, camera);
    if (*player).is_player {
        xr_rs_ph_figure_choose_kind(&*player, &mut *f);
    }
    xr_rs_ph_figure_change_kind(f, player);
}
