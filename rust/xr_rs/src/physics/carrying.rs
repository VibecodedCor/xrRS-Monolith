//! `CPHCapture`: somebody pulls a thing towards their hand and carries it.
//!
//! What the hand holds is a body of its own, which is always where the bone is, with two joints to the thing. While somebody carries it,
//! both are one island. Rust makes and frees all of it; `CPHCapture` in C++ is what the game holds. The C interface is
//! `src/xrPhysics/xr_rs_ph_holders.h`.

#![allow(clippy::missing_safety_doc)] // All of it works on characters, objects and the one world.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::bodies::second_axis;
use super::contacts::Meeting;
use super::figure::{xr_rs_ph_figure_add_force, xr_rs_ph_figure_set_callback, xr_rs_ph_figure_wake, Figure};
use super::holders::{holders, Holder};
use super::islands::{self, Island};
use super::objects::{xr_rs_ph_updated_set, Own, Updated};
use super::ode::bodies::*;
use super::ode::joints::{
    dJointCreateAMotor, dJointCreateBall, dJointSetAMotorAxis, dJointSetAMotorMode, dJointSetAMotorNumAxes, dJointSetAMotorParam,
    dJointSetBallAnchor, dJointSetFeedback, AngularMotor, Ball,
};
use super::ode::making::{dBodyCreate, dBodyDestroy, dJointDestroy};
use super::ode::mass;
use super::ode::objects::{Body, Feedback, Joint};
use super::ode::step::vector;
use super::parts::{push, xr_rs_ph_part_enable, xr_rs_ph_part_push, xr_rs_ph_part_set_speed, Part, MOST_SPEED, MOST_TURN};
use super::shapes::{data_of, Callback};
use super::shells::{flag, xr_rs_ph_shell_mass};
use super::world::world;
use crate::math::{Matrix, Vec3};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null_mut};

/// `XrRsPhCarrying`: the numbers of whoever carries, from the config of their model
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Skill {
    /// Further away than this a thing is lost, closer than `close` it is in the hand.
    pub(super) reach: f32,
    pub(super) close: f32,
    /// A thing that pulls harder is lost.
    pub(super) force: f32,
    /// For pulling it
    pub(super) most_pull: f32,
    /// How fast it may get, as a share of what is usual
    pub(super) speed_scale: f32,
    /// Milliseconds until it has to be in the hand
    pub(super) time: u32,
}

impl Skill {
    pub(super) const NONE: Skill = Skill { reach: 0.0, close: 0.0, force: 0.0, most_pull: 0.0, speed_scale: 0.0, time: 0 };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Pulls,
    Holds,
    /// It has let go, but the two still touch and may not push each other away.
    LetGo,
    Free,
}

/// `CPHCapture`
pub struct Capture {
    updated: Updated,
    state: State,
    /// These three are null when it is over.
    who: *mut Figure,
    thing: *mut Holder,
    part: *mut Part,
    /// The bone that holds it, in the model
    hand: *const Matrix,
    now: unsafe extern "C-unwind" fn() -> u32,
    skill: Skill,
    pull: f32,
    started: u32,

    body: *mut Body,
    ball: *mut Ball,
    motor: *mut AngularMotor,
    /// Of the last step. Both joints write to it.
    feedback: Feedback,
    island: Island,
    /// They have touched since the last step.
    touches: bool,
    /// Both sleep.
    sleeps: bool,
}

/// `dParamVel` and others. The next axis has them 0x100 further on.
mod parameter {
    pub const SPEED: i32 = 2;
    pub const MOST_FORCE: i32 = 3;
    pub const CFM: i32 = 6;
    pub const STOP_ERP: i32 = 7;
    pub const STOP_CFM: i32 = 8;
}
/// `dAMotorEuler`
const EULER: i32 = 1;

static OWN: Own =
    Own { tune: |c| unsafe { tune(c.cast()) }, update: |c| unsafe { update(c.cast()) }, forget: |c, shell| unsafe { forget(c.cast(), shell) } };

// The game may ask something of a capture whenever it is asked something, so these hold no references to it while they ask.

unsafe fn is_awake(who: *const Figure) -> bool {
    (*(*who).object).is_awake()
}

impl Capture {
    /// Where the hand is in the world
    unsafe fn place(&self) -> Vec3 {
        let pose = (holders().pose)((*self.who).owner.cast());
        (*pose).transform_tiny((*self.hand).c)
    }

    unsafe fn is_thing_there(&self) -> bool {
        !(holders().leaves)(self.thing) && (holders().shell)(self.thing).as_ref().is_some_and(|s| s.is(flag::ACTIVE))
    }
}

/// `Init`
unsafe fn begin(c: *mut Capture) {
    let ask = holders();
    let (who, part, skill) = ((*c).who, (*c).part, (*c).skill);
    if !(*part).is_active() {
        return;
    }
    let way = (*c).place().sub(vector(&(*(*part).body).pos));
    if way.magnitude() > skill.reach {
        return;
    }
    (*c).started = ((*c).now)();
    let mut pull = 4.0 * (*world()).gravity * xr_rs_ph_shell_mass(&*(*part).shell);
    if pull > skill.most_pull {
        pull = skill.most_pull;
    }
    (*c).pull = pull;
    (*part).limit_speed(MOST_SPEED * skill.speed_scale, MOST_TURN * skill.speed_scale);
    xr_rs_ph_figure_set_callback(&mut *who, Some(touches as Callback));
    let owner = (*who).owner.cast();
    if (ask.is_player)(owner) {
        (ask.hide_weapons)(owner, true);
    }
    xr_rs_ph_updated_set(addr_of_mut!((*c).updated), true);
    (*c).state = State::Pulls;
}

/// `PhTune`: whoever carries and what is carried keep each other awake.
unsafe fn tune(c: *mut Capture) {
    if (*c).state == State::Free {
        return;
    }
    let (who, part) = ((*c).who, (*c).part);
    let is_carrier_awake = is_awake(who);
    let is_thing_awake = (holders().shell)((*c).thing).as_ref().is_some_and(|s| (*s.object).is_awake());
    (*c).sleeps = !is_carrier_awake && !is_thing_awake;
    if is_carrier_awake {
        xr_rs_ph_part_enable(&*part);
    }
    if is_thing_awake {
        xr_rs_ph_figure_wake(&*who);
    }
    if (*c).state == State::Holds {
        if (*c).sleeps {
            dBodyDisable((*c).body);
        } else {
            let island = addr_of_mut!((*c).island);
            islands::merge(addr_of_mut!((*(*who).object).island), island);
            islands::merge((*(*part).shell).island(), island);
        }
    }
}

/// `PhDataUpdate`
unsafe fn update(c: *mut Capture) {
    match (*c).state {
        State::Free => {}
        State::Pulls => pulls(c),
        State::Holds => holds(c),
        State::LetGo if (*c).sleeps => {}
        State::LetGo => {
            if !(*c).touches {
                (*c).state = State::Free;
                xr_rs_ph_part_enable(&*(*c).part);
            }
            (*c).touches = false;
        }
    }
}

/// `PullingUpdate`
unsafe fn pulls(c: *mut Capture) {
    let (part, skill) = ((*c).part, (*c).skill);
    if !(*part).is_active() {
        return let_go(c);
    }
    let hand = (*c).place();
    if ((*c).now)().wrapping_sub((*c).started) > skill.time {
        return let_go(c);
    }
    let way = hand.sub(vector(&(*(*part).body).pos));
    let distance = way.magnitude();
    if distance > skill.reach {
        return let_go(c);
    }
    let dir = way.mul(1.0 / distance);
    if distance < skill.close {
        grab(c, hand, dir);
    } else {
        xr_rs_ph_part_push(&*part, push::FORCE, &dir.mul((*c).pull));
    }
}

/// Into the hand
unsafe fn grab(c: *mut Capture, hand: Vec3, dir: Vec3) {
    let island = addr_of_mut!((*c).island);
    let (ball, motor) = (dJointCreateBall(null_mut(), null_mut()), dJointCreateAMotor(null_mut(), null_mut()));
    islands::add_joint(island, ball.cast());
    islands::add_joint(island, motor.cast());
    dJointSetAMotorMode(motor, EULER);
    dJointSetAMotorNumAxes(motor, 3);

    let body = dBodyCreate(null_mut());
    islands::add_body(island, body);
    let mut m = mass::sphere(1.0, 1_000_000.0);
    mass::adjust(&mut m, 100_000.0);
    dBodySetMass(body, &m);
    dBodySetGravityMode(body, 0);
    dBodySetPosition(body, hand.x, hand.y, hand.z);
    ((*c).ball, (*c).motor, (*c).body) = (ball, motor, body);

    let part = (*c).part;
    for joint in [ball.cast(), motor.cast()] {
        attach(joint, body, (*part).body);
        dJointSetFeedback(joint, addr_of_mut!((*c).feedback));
    }
    dJointSetBallAnchor(ball, hand.x, hand.y, hand.z);
    dJointSetAMotorAxis(motor, 0, 1, dir.x, dir.y, dir.z);
    let across = second_axis(dir);
    dJointSetAMotorAxis(motor, 2, 2, across.x, across.y, across.z);

    let settings = &*(*world()).settings;
    let (spring, damping) = (*settings.spring * 0.1, *settings.damping * 10.0);
    let hard = *settings.step * spring;
    let (erp, cfm) = (hard / (hard + damping), 1.0 / (hard + damping));
    for axis in [0, 0x100, 0x200] {
        let set = |what, value| dJointSetAMotorParam(motor, axis + what, value);
        set(parameter::MOST_FORCE, (*c).skill.force * 0.2);
        set(parameter::SPEED, 0.0);
        set(parameter::STOP_ERP, erp);
        set(parameter::STOP_CFM, cfm);
        set(parameter::CFM, cfm);
    }
    xr_rs_ph_part_set_speed(&*part, false, &Vec3::ZERO);
    xr_rs_ph_part_set_speed(&*part, true, &Vec3::ZERO);
    (*part).limit_speed(MOST_SPEED, MOST_TURN);
    (*c).state = State::Holds;
}

/// `CapturedUpdate`
unsafe fn holds(c: *mut Capture) {
    let (who, part, force) = ((*c).who, (*c).part, (*c).skill.force);
    islands::unmerge(addr_of_mut!((*c).island));
    if is_awake(who) {
        xr_rs_ph_part_enable(&*part);
    }
    let (on_hand, on_thing) = (vector(&(*c).feedback.force1), vector(&(*c).feedback.force2));
    if !(*part).is_active() || on_thing.dot(on_thing) > force * force {
        return let_go(c);
    }
    let size = on_hand.dot(on_hand).sqrt();
    if size > force / 2.2 {
        xr_rs_ph_figure_add_force(&*who, &on_hand.div(size / (force / 15.0)));
    }
    let hand = (*c).place();
    dBodySetPosition((*c).body, hand.x, hand.y, hand.z);
}

/// `Release`
unsafe fn let_go(c: *mut Capture) {
    if matches!((*c).state, State::LetGo | State::Free) {
        return;
    }
    let island = addr_of_mut!((*c).island);
    for joint in [(*c).ball.cast::<Joint>(), (*c).motor.cast()] {
        if !joint.is_null() {
            islands::remove_joint(island, joint);
            dJointDestroy(joint);
        }
    }
    if !(*c).body.is_null() {
        islands::remove_body(island, (*c).body);
        dBodyDestroy((*c).body);
    }
    ((*c).ball, (*c).motor, (*c).body) = (null_mut(), null_mut(), null_mut());
    if (*c).state == State::Pulls && (*c).is_thing_there() {
        (*(*c).part).limit_speed(MOST_SPEED, MOST_TURN);
    }
    (*c).touches = true;
    let owner: *mut Holder = (*(*c).who).owner.cast();
    if !owner.is_null() {
        (holders().hide_weapons)(owner, false);
    }
    (*c).state = State::LetGo;
}

/// `Deactivate`
unsafe fn end(c: *mut Capture) {
    let_go(c);
    if let Some(part) = (*c).part.as_ref() {
        xr_rs_ph_part_enable(part);
    }
    if let Some(who) = (*c).who.as_mut() {
        xr_rs_ph_figure_set_callback(who, None);
    }
    xr_rs_ph_updated_set(addr_of_mut!((*c).updated), false);
    (*c).state = State::Free;
    ((*c).who, (*c).thing, (*c).part) = (null_mut(), null_mut(), null_mut());
}

/// `NetRelcase`: a shell goes away.
unsafe fn forget(c: *mut Capture, shell: *mut c_void) {
    xr_rs_ph_capture_forget(c, (holders().owner)(shell));
}

/// `object_contactCallbackFun`: whoever carries something does not collide with it.
unsafe extern "C-unwind" fn touches(collides: *mut bool, _: bool, c: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    let data = (*c).geom.shapes.map(|shape| data_of(shape));
    if data[0].is_null() || data[1].is_null() {
        return;
    }
    let [first, second] = data.map(|d| (*d).others[0]);
    for (who, other) in [(first, second), (second, first)] {
        let capture = if who.is_null() { null_mut() } else { (holders().capture)(who.cast()) };
        // It may have let go already.
        if capture.is_null() || (*capture).part.is_null() || (*(*(*capture).part).shapes).holder != other {
            continue;
        }
        *collides = false;
        xr_rs_ph_part_enable(&*(*capture).part);
        if (*capture).state == State::LetGo {
            (*capture).touches = true;
        }
    }
}

/// `hand`: null if `who` cannot carry anything. `part`: null if there is nothing to carry.
pub(crate) unsafe fn xr_rs_ph_capture_new(
    who: *mut Figure,
    thing: *mut Holder,
    part: *mut Part,
    hand: *const Matrix,
    skill: &Skill,
    now: unsafe extern "C-unwind" fn() -> u32,
) -> *mut Capture {
    let c = Box::into_raw(Box::new(Capture {
        updated: Updated::of(&OWN),
        state: State::Free,
        who,
        thing,
        part,
        hand,
        now,
        skill: *skill,
        pull: 0.0,
        started: 0,
        body: null_mut(),
        ball: null_mut(),
        motor: null_mut(),
        feedback: Feedback::default(),
        island: std::mem::zeroed(),
        touches: false,
        sleeps: false,
    }));
    (*c).updated.game = c.cast();
    islands::init(addr_of_mut!((*c).island));
    if !part.is_null() {
        begin(c);
    }
    c
}

pub(crate) unsafe fn xr_rs_ph_capture_drop(c: *mut Capture) {
    end(c);
    drop(Box::from_raw(c));
}

pub(crate) unsafe fn xr_rs_ph_capture_let_go(c: *mut Capture) {
    let_go(c);
}

/// `Failed`: it is over.
pub(crate) unsafe fn xr_rs_ph_capture_is_over(c: *const Capture) -> bool {
    (*c).state == State::Free
}

/// `RemoveConnection`: somebody goes away.
pub(crate) unsafe fn xr_rs_ph_capture_forget(c: *mut Capture, holder: *mut Holder) {
    if (*c).thing == holder {
        end(c);
    }
}
