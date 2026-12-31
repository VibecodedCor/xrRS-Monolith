//! Which animations the player's body plays: legs, torso and head for a movement, a weapon and what is
//! being done with it; and how far the bones of the back, shoulders and head turn to where the player
//! looks. Was `src/xrGame/ActorAnimation.cpp`, which now says what is in the hands and plays what is chosen here.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_movement::{
    ACCEL, ANY_MOVE, BACK, CLIMB, CROUCH, FALL, FWD, JUMP, L_STRAFE as LEFT, LANDING, LANDING_2, R_STRAFE as RIGHT, SPRINT, TURN,
};
use crate::graphics::hands as models;
use crate::math::{angle, Matrix, Vec3};
use core::ffi::{c_char, c_void};
use std::ffi::CString;

/// `MotionID`: which animation; only compared and passed on.
pub(crate) type Motion = u32;
/// `MotionID::invalidate`
pub(crate) const NONE: Motion = u16::MAX as u32;

/// Walking or running
#[repr(C)]
#[derive(Clone, Copy)]
struct Ways {
    fwd: Motion,
    back: Motion,
    left: Motion,
    right: Motion,
}

impl Ways {
    /// The animation for the way that `moves` go
    fn pick(&self, moves: u32) -> Option<Motion> {
        [(FWD, self.fwd), (BACK, self.back), (LEFT, self.left), (RIGHT, self.right)]
            .into_iter()
            .find(|&(way, _)| moves & way != 0)
            .map(|(_, motion)| motion)
    }
}

/// What the torso does with one kind of weapon
#[repr(C)]
#[derive(Clone, Copy)]
struct Torso {
    /// By [`IDLE`], [`WALK`], [`RUN`], [`SPRINTING`]
    moving: [Motion; 4],
    zoom: Motion,
    holster: Motion,
    draw: Motion,
    drop: Motion,
    reload: [Motion; 3],
    attack: Motion,
    attack_zoom: Motion,
    fire_idle: Motion,
    fire_end: Motion,
    /// With the whole body
    all_attack: [Motion; 3],
    safemode: Motion,
}

const SLOTS: usize = 13;

/// Animations for standing, crouching or climbing
#[repr(C)]
#[derive(Clone, Copy)]
struct State {
    legs_idle: Motion,
    jump_begin: Motion,
    jump_idle: Motion,
    landing: [Motion; 2],
    legs_turn: Motion,
    death: Motion,
    walk: Ways,
    run: Ways,
    /// By `animation_slot() - 1`
    torso: [Torso; SLOTS],
    torso_idle: Motion,
    head_idle: Motion,
    /// Flinching from a hit, by bone and side
    damage: [Motion; 12],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Sprint {
    /// Forward, left, right
    legs: [Motion; 3],
    jump: [Motion; 3],
}

/// All animations that the body can play
#[repr(C)]
#[derive(Clone, Copy)]
struct Motions {
    dead_stop: Motion,
    normal: State,
    crouch: State,
    climb: State,
    sprint: Sprint,
}

impl Motions {
    fn state(&self, moves: u32) -> &State {
        if moves & CROUCH != 0 {
            &self.crouch
        } else if moves & CLIMB != 0 {
            &self.climb
        } else {
            &self.normal
        }
    }
}

impl State {
    /// The animations of the item for this slot, from 1 on. With a wrong slot the C++ reads somewhere
    /// else and crashes; here there is no animation then.
    fn torso(&self, slot: u32) -> &Torso {
        const NO_TORSO: Torso = Torso {
            moving: [NONE; 4],
            zoom: NONE,
            holster: NONE,
            draw: NONE,
            drop: NONE,
            reload: [NONE; 3],
            attack: NONE,
            attack_zoom: NONE,
            fire_idle: NONE,
            fire_end: NONE,
            all_attack: [NONE; 3],
            safemode: NONE,
        };
        self.torso.get((slot as usize).wrapping_sub(1)).unwrap_or(&NO_TORSO)
    }
}

/// A driver, by `CCar::DriverAnimationType`
#[repr(C)]
#[derive(Clone, Copy)]
struct Driver {
    left: Motion,
    right: Motion,
    idle: Motion,
}

// ---- the names of the animations ----

/// How C++ looks for an animation of the model by its name
type Find = unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char, kind: u32) -> Motion;

/// Kinds of [`Find`]: one that must be there, one that may be missing, and a flinch, which must be there. The game
/// stops if one is missing that must be there.
const NEEDED: u32 = 0;
const OPTIONAL: u32 = 1;
const FLINCH: u32 = 2;

struct Model {
    find: Find,
    ctx: *mut c_void,
}

impl Model {
    fn find(&self, name: &str, kind: u32) -> Motion {
        let name = CString::new(name).unwrap_or_default();
        // SAFETY: the C++ gave the function and its context.
        unsafe { (self.find)(self.ctx, name.as_ptr(), kind) }
    }

    fn needed(&self, name: &str) -> Motion {
        self.find(name, NEEDED)
    }

    fn ways(&self, base: &str) -> Ways {
        let way = |name| self.needed(&format!("{base}_{name}_0"));
        Ways { fwd: way("fwd"), back: way("back"), left: way("ls"), right: way("rs") }
    }

    fn torso(&self, base: &str, slot: usize) -> Torso {
        let torso = |name| self.find(&format!("{base}_torso_{slot}_{name}"), OPTIONAL);
        let all = |name| self.find(&format!("{base}_all_{slot}_{name}"), OPTIONAL);
        Torso {
            moving: ["aim_1", "aim_2", "aim_3", "escape_0"].map(torso),
            zoom: torso("aim_0"),
            holster: torso("holster_0"),
            draw: torso("draw_0"),
            drop: torso("drop_0"),
            reload: ["reload_0", "reload_1", "reload_2"].map(torso),
            attack: torso("attack_1"),
            attack_zoom: torso("attack_0"),
            fire_idle: torso("attack_1"),
            fire_end: torso("attack_2"),
            all_attack: ["attack_0", "attack_1", "attack_2"].map(all),
            safemode: torso("idle_1"),
        }
    }

    /// `base`: of the name of all but the ways to climb. `climbs` has ways of its own, and for the rest the
    /// animations of standing.
    fn state(&self, base: &str, climbs: bool) -> State {
        let needed = |name| self.needed(&format!("{base}_{name}"));
        State {
            legs_idle: if climbs { self.needed("cl_idle_1") } else { needed("idle_0") },
            jump_begin: needed("jump_begin"),
            jump_idle: needed("jump_idle"),
            landing: ["jump_end", "jump_end_1"].map(needed),
            legs_turn: needed("turn"),
            death: needed("death_0"),
            walk: if climbs { self.ways("cl_run") } else { self.ways(&format!("{base}_walk")) },
            run: if climbs { self.ways("cl_run") } else { self.ways(&format!("{base}_run")) },
            torso: std::array::from_fn(|i| self.torso(base, i + 1)),
            torso_idle: if climbs { self.needed("cl_torso_0_aim_0") } else { needed("torso_0_aim_0") },
            head_idle: if climbs { NONE } else { self.needed("head_idle_0") },
            damage: std::array::from_fn(|i| self.find(&format!("{base}_damage_{i}"), FLINCH)),
        }
    }

    fn driver(&self, kind: usize) -> Driver {
        Driver {
            left: self.needed(&format!("steering_idle_{kind}_ls")),
            right: self.needed(&format!("steering_idle_{kind}_rs")),
            idle: self.find(&format!("steering_idle_{kind}_0"), OPTIONAL),
        }
    }
}

impl Motions {
    fn load(model: &Model) -> Self {
        Self {
            dead_stop: model.needed("norm_dead_stop_0"),
            normal: model.state("norm", false),
            crouch: model.state("cr", false),
            climb: model.state("norm", true),
            sprint: Sprint {
                legs: ["norm_escape_00", "norm_escape_ls_00", "norm_escape_rs_00"].map(|name| model.needed(name)),
                jump: ["norm_escape_jump_00", "norm_escape_ls_jump_00", "norm_escape_rs_jump_00"].map(|name| model.needed(name)),
            },
        }
    }
}

// ---- the body ----

/// `SActorPose`: what the player's body plays. C++ sees what is before `motions`.
#[repr(C)]
pub struct Body {
    legs: Motion,
    torso: Motion,
    head: Motion,
    /// The torso plays its animation to the end.
    busy: i32,
    all: Box<All>,
}

const _: () = assert!(size_of::<Body>() == 24 && std::mem::offset_of!(Body, all) == 16);

/// All animations of the body. C++ does not see them.
#[repr(C)] // for its rig
struct All {
    motions: Motions,
    drivers: [Driver; 2],
    /// Legs of a crouching player who does nothing and is slow, `NONE` if the model has none
    slow_crouch: Motion,
}

impl All {
    fn load(model: &Model) -> Box<Self> {
        Box::new(Self {
            motions: Motions::load(model),
            drivers: std::array::from_fn(|kind| model.driver(kind)),
            slow_crouch: model.find("cr_idle_1", OPTIONAL),
        })
    }
}

impl Body {
    fn new() -> Self {
        let model = {
            unsafe extern "C" fn nothing(_: *mut c_void, _: *const c_char, _: u32) -> Motion {
                NONE
            }
            Model { find: nothing, ctx: std::ptr::null_mut() }
        };
        Self { legs: NONE, torso: NONE, head: NONE, busy: 0, all: All::load(&model) }
    }

    fn load(&mut self, model: &Model) {
        self.all = All::load(model);
    }

    /// From the model of the player
    pub(crate) fn reads(&mut self, moves: models::Moves) {
        unsafe extern "C" fn find(moves: *mut c_void, name: *const c_char, kind: u32) -> Motion {
            let moves = moves.cast();
            match kind {
                FLINCH => models::needed_effect(moves, name),
                OPTIONAL => models::motion(moves, name),
                _ => models::needed_motion(moves, name),
            }
        }
        self.load(&Model { find, ctx: moves.cast() });
    }
    pub(crate) fn legs_are_free(&mut self) {
        self.legs = NONE;
    }
    /// What the legs or the torso play now
    pub(crate) fn plays(&mut self, legs: bool) -> &mut Motion {
        if legs { &mut self.legs } else { &mut self.torso }
    }
    pub(crate) fn torso_is_free(&mut self) {
        self.busy = 0;
    }
    /// No motion of them goes on.
    pub(crate) fn forgets_motions(&mut self) {
        (self.legs, self.torso, self.head) = (NONE, NONE, NONE);
    }
    pub(crate) fn forgets(&mut self) {
        self.busy = 0;
        self.forgets_motions();
    }
    /// Once the player is dead. False if it was so before.
    fn die(&mut self) -> bool {
        let first = self.legs != NONE || self.torso != NONE;
        if first {
            self.legs = NONE;
            self.torso = NONE;
        }
        first
    }

    /// Torso, head and what is left, once the hands know of the movement
    fn choose(&mut self, held: &Held, pose: &mut Pose) {
        torso(&self.all.motions, self.busy != 0, self.torso, held, pose);
        if pose.dropping != 0 {
            self.busy = 1;
        }
        if pose.legs == NONE {
            let slow = pose.moves & CROUCH != 0 && !held.accelerated;
            pose.legs = if slow { self.all.slow_crouch } else { self.all.motions.state(pose.moves).legs_idle };
        }
    }
}

/// The choice so far
pub struct Pose {
    legs: Motion,
    torso: Motion,
    head: Motion,
    /// What the hands are told about the movement, or 0
    tell: [u32; 2],
    /// 1 when throwing the item away, which keeps the torso busy; 2 if there is no animation for it
    dropping: u32,
    // From here on for the second half
    moves: u32,
    /// [`IDLE`], [`WALK`], [`RUN`] or [`SPRINTING`]
    moving: u32,
    accelerated: bool,
    /// Does not move at all
    standing: bool,
}

const IDLE: u32 = 0;
const WALK: u32 = 1;
const RUN: u32 = 2;
const SPRINTING: u32 = 3;

/// `XrRsPlayerMoves`
#[repr(C)]
pub struct Moves {
    pub(crate) now: u32,
    /// `mstate_old`
    pub(crate) before: u32,
    /// `isActorAccelerated`
    pub(crate) accelerated: bool,
    /// The game moves the legs that one sees in first person, so standing counts as moving.
    pub(crate) own_legs: bool,
    /// The player is the one on the screen; `zooms`: and aims
    pub(crate) seen: bool,
    pub(crate) zooms: bool,
}

/// The first half of `g_SetAnimation`: legs, and what the hands have to know. `None` for "as before".
fn legs(a: &Motions, m: &Moves) -> Pose {
    let moves = m.now;
    let state = a.state(moves);
    let ways = if m.accelerated { &state.run } else { &state.walk };
    let any = |what: u32| moves & what != 0;

    let way = if any(LANDING) {
        Some(state.landing[0])
    } else if any(LANDING_2) {
        Some(state.landing[1])
    } else if any(TURN) && !any(CLIMB) {
        Some(state.legs_turn)
    } else if any(FALL) {
        Some(state.jump_idle)
    } else if any(JUMP) {
        Some(state.jump_begin)
    } else {
        ways.pick(moves)
    };
    let mut pose = Pose {
        legs: way.unwrap_or(NONE),
        torso: NONE,
        head: NONE,
        moving: match (any(ANY_MOVE), m.accelerated) {
            (false, _) => IDLE,
            (true, false) => WALK,
            (true, true) => RUN,
        },
        standing: way.is_none() && !m.own_legs,
        tell: [0; 2],
        dropping: 0,
        moves,
        accelerated: m.accelerated,
    };
    if any(SPRINT) {
        pose.moving = SPRINTING;
        let legs = if any(FALL | LANDING | LANDING_2 | JUMP) { &a.sprint.jump } else { &a.sprint.legs };
        if let Some(i) = [FWD, LEFT, RIGHT].iter().position(|&way| any(way)) {
            pose.legs = legs[i];
        }
    }
    if m.seen {
        let changed = |what: u32| (moves ^ m.before) & what != 0;
        if any(ANY_MOVE) {
            pose.tell[0] = if changed(SPRINT) {
                SPRINT
            } else if changed(CROUCH) {
                CROUCH
            } else if changed(ACCEL) && !m.zooms {
                ACCEL
            } else {
                0
            };
        }
        if any(ANY_MOVE) != (m.before & ANY_MOVE != 0) {
            pose.tell[1] = ANY_MOVE;
        }
    }
    pose
}

// `XrRsHeld::kind`
const NOTHING: u32 = 0;
pub(crate) const OTHER: u32 = 1;
pub(crate) const WEAPON: u32 = 2;
pub(crate) const KNIFE: u32 = 3;
pub(crate) const MISSILE: u32 = 4;
pub(crate) const ARTEFACT: u32 = 5;
pub(crate) const PDA: u32 = 6;

// `CHudItem::EHudStates`, `CWeapon::EWeaponStates`, `CMissile::EMissileStates`, `CArtefact::EAFHudStates`
const ITEM_IDLE: u32 = 0;
const SHOWING: u32 = 1;
const HIDING: u32 = 2;
const FIRE: u32 = 5;
const FIRE_2: u32 = 6;
const RELOAD: u32 = 7;
const THROW_START: u32 = 5;
const READY: u32 = 6;
const THROW: u32 = 7;
const THROW_END: u32 = 8;
const ACTIVATING: u32 = 5;

/// `XrRsPoseHeld`: what the player holds and does with it
#[repr(C)]
pub struct Held {
    pub(crate) kind: u32,
    /// `animation_slot()`
    pub(crate) slot: u32,
    /// `GetState()`
    pub(crate) state: u32,
    /// `GetReloadState()` of a weapon that is loaded cartridge by cartridge, or -1
    pub(crate) reload: i32,
    pub(crate) zoomed: bool,
    /// `m_bSafemode`
    pub(crate) safe: bool,
    /// Is throwing it away
    pub(crate) drops: bool,
    /// `isActorAccelerated` now, after the hands were told of the movement
    pub(crate) accelerated: bool,
}

impl Held {
    pub(crate) const NOTHING: Held =
        Held { kind: 0, slot: 0, state: 0, reload: -1, zoomed: false, safe: false, drops: false, accelerated: false };
}

/// Slots for hands without a weapon
const EMPTY_SPRINT: usize = 0;
const EMPTY: usize = 4;

/// The second half: torso and head. The torso is `busy` with `current`, or not.
fn torso(a: &Motions, mut busy: bool, current: Motion, held: &Held, pose: &mut Pose) {
    let moves = pose.moves;
    let state = a.state(moves);
    let moving = pose.moving as usize;
    if moves & CLIMB != 0 {
        let ways = if pose.accelerated { &state.run } else { &state.walk };
        pose.torso = ways.pick(moves).unwrap_or(pose.torso);
    }
    if pose.torso == NONE {
        if held.kind == NOTHING {
            if !busy {
                let slot = if pose.moving == SPRINTING { EMPTY_SPRINT } else { EMPTY };
                pose.torso = state.torso[slot].moving[moving];
            }
        } else if held.drops {
            pose.dropping = 1;
            pose.torso = state.torso(held.slot).drop;
            if pose.torso == NONE {
                pose.dropping = 2;
                pose.torso = state.torso_idle;
            }
            busy = true;
        } else if !busy {
            with_item(state, held, pose);
        }
    }
    if pose.head == NONE {
        pose.head = state.head_idle;
    }
    if pose.torso == NONE {
        pose.torso = if busy { current } else { state.torso_idle };
    }
}

fn with_item(state: &State, held: &Held, pose: &mut Pose) {
    let t = state.torso(held.slot);
    let moving = pose.moving as usize;
    let whole_body = |pose: &mut Pose, i: usize, otherwise: Motion| {
        if pose.standing {
            pose.legs = t.all_attack[i];
            pose.head = t.all_attack[i];
            t.all_attack[i]
        } else {
            otherwise
        }
    };
    match held.kind {
        WEAPON | KNIFE => {
            pose.torso = match held.state {
                FIRE if held.kind == KNIFE => whole_body(pose, 0, t.attack_zoom),
                FIRE_2 if held.kind == KNIFE => whole_body(pose, 1, t.fire_idle),
                FIRE | FIRE_2 if held.zoomed => t.attack_zoom,
                FIRE | FIRE_2 => t.attack,
                ITEM_IDLE if held.kind == WEAPON && held.zoomed => t.zoom,
                ITEM_IDLE if held.kind == WEAPON && held.safe && pose.moving != SPRINTING => t.safemode,
                RELOAD if held.kind == WEAPON => t.reload[if matches!(held.reload, 1 | 2) { held.reload as usize } else { 0 }],
                RELOAD => t.reload[0],
                SHOWING => t.draw,
                HIDING => t.holster,
                _ => t.moving[moving],
            };
            if pose.torso == NONE {
                // Binoculars
                pose.torso = state.torso[EMPTY].moving[moving];
            }
        }
        MISSILE => {
            pose.torso = match held.state {
                HIDING => t.holster,
                ITEM_IDLE => t.moving[moving],
                THROW_START => whole_body(pose, 0, t.attack_zoom),
                READY => whole_body(pose, 1, t.fire_idle),
                THROW | THROW_END => whole_body(pose, 2, t.fire_end),
                _ => t.draw,
            }
        }
        ARTEFACT => {
            pose.torso = match held.state {
                SHOWING => t.draw,
                HIDING => t.holster,
                ACTIVATING => t.zoom,
                _ => t.moving[moving],
            }
        }
        PDA => {
            let slot = if held.state == ITEM_IDLE && pose.moving == SPRINTING { EMPTY_SPRINT } else { EMPTY };
            pose.torso = match held.state {
                ITEM_IDLE if held.zoomed => t.zoom,
                SHOWING => t.draw,
                HIDING => t.holster,
                _ => state.torso[slot].moving[moving],
            }
        }
        _ => {}
    }
}

/// Where new legs start, as a part of their animation. `playing`: time and length of the old ones
fn legs_start(now: u32, before: u32, playing: Option<(f32, f32)>) -> f32 {
    match (now & ANY_MOVE != 0, before & ANY_MOVE != 0) {
        (true, true) => playing.map_or(0.0, |(time, length)| time % length / length),
        (true, false) => 0.5,
        _ => 0.0,
    }
}

/// `XrRsPoseGame`: what the game does for the animations of a `CActor`
#[repr(C)]
pub struct Stage {
    /// Tells the hands how they move from now on.
    pub(crate) tell: unsafe extern "C-unwind" fn(Player, u32),
    /// What is in the hands of one who moves like this
    pub(crate) look: unsafe extern "C-unwind" fn(Player, u32, &mut Held),
    /// There is no animation for the legs, and the game stops.
    pub(crate) no_legs: unsafe extern "C-unwind" fn(Player) -> Motion,
    /// Plays an animation with one of [`part`] and keeps it. That of the legs starts at this part of its length.
    pub(crate) play: unsafe extern "C-unwind" fn(Player, u32, Motion, f32),
    /// Time and length of what the legs or the torso play, null if they do not
    pub(crate) playing: unsafe extern "C-unwind" fn(Player, u32) -> *mut [f32; 2],
    /// Whether an animation goes in step with others
    pub(crate) in_step: unsafe extern "C-unwind" fn(Player, Motion) -> bool,
    pub(crate) cannot_drop: unsafe extern "C-unwind" fn(Player),
}

/// Whose animations play
pub(crate) type Player = *mut c_void;

/// What an animation is for
pub(crate) mod part {
    pub const LEGS: u32 = 0;
    pub const TORSO: u32 = 1;
    /// To the end
    pub const BUSY_TORSO: u32 = 2;
    pub const HEAD: u32 = 3;
}

/// `g_SetAnimation` of a player who lives. `real` is the movement that there really is.
///
/// # Safety
/// `body` is from [`xr_rs_pose_new`] and `player` has it. Nothing of it is borrowed while the game is asked, because items
/// can do anything then.
unsafe fn play(body: *mut Body, player: Player, stage: &Stage, moves: &Moves, real: u32) {
    let mut pose = legs(unsafe { &(*body).all.motions }, moves);
    for told in pose.tell {
        if told != 0 {
            unsafe { (stage.tell)(player, told) };
        }
    }
    let mut held = Held::NOTHING;
    unsafe { (stage.look)(player, moves.now, &mut held) };
    unsafe { &mut *body }.choose(&held, &mut pose);
    if pose.dropping == 2 {
        unsafe { (stage.cannot_drop)(player) };
    }
    if pose.legs == NONE {
        pose.legs = unsafe { (stage.no_legs)(player) };
    }

    if unsafe { (*body).torso } != pose.torso {
        let part = if unsafe { (*body).busy } != 0 { part::BUSY_TORSO } else { part::TORSO };
        unsafe { (stage.play)(player, part, pose.torso, 0.0) };
        unsafe { (*body).torso = pose.torso };
    }
    if unsafe { (*body).head } != pose.head {
        if pose.head != NONE {
            unsafe { (stage.play)(player, part::HEAD, pose.head, 0.0) };
        }
        unsafe { (*body).head = pose.head };
    }
    let playing = |part| unsafe { (stage.playing)(player, part).as_mut() };
    if unsafe { (*body).legs } != pose.legs {
        let from = legs_start(real, moves.before, playing(part::LEGS).map(|&mut [time, length]| (time, length)));
        unsafe { (stage.play)(player, part::LEGS, pose.legs, from) };
        unsafe { (*body).legs = pose.legs };
    }

    // The torso goes in step with the legs
    let steps = |motion| unsafe { (stage.in_step)(player, motion) };
    if playing(part::TORSO).is_none() || !steps(unsafe { (*body).torso }) {
        return;
    }
    let Some(&mut [time, length]) = playing(part::LEGS) else { return };
    if steps(unsafe { (*body).legs }) {
        if let Some([own, whole]) = playing(part::TORSO) {
            *own = time / length * *whole;
        }
    }
}

// ---- bones that turn to where the player looks ----

/// `XrRsTurn`: `yaw` is that of the torso, or of the eye in free look
#[repr(C)]
pub struct Look {
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) roll: f32,
    /// `r_model_yaw`, `r_model_yaw_delta`
    pub(crate) model: f32,
    pub(crate) model_delta: f32,
}

/// Shares of yaw, pitch and roll by bone: `Spin0Callback`, `Spin1Callback`, `ShoulderCallback`,
/// `HeadCallback`, the same in free look
const SHARES: [Vec3; 5] = [
    Vec3::new(0.0, 0.0, 0.3),
    Vec3::new(0.4, 0.2, 0.3),
    Vec3::new(0.4, 0.7, 0.2),
    Vec3::new(0.2, 0.1, 0.2),
    Vec3::new(0.35, 0.1, 0.2),
];

fn turn_bone(bone: &mut Matrix, which: usize, look: &Look) {
    let share = &SHARES[which];
    let pitch = angle::normalize_signed(look.pitch) * share.y;
    let roll = angle::normalize_signed(look.roll) * share.z;
    let yaw = angle::normalize_signed(look.yaw - look.model - look.model_delta) * share.x;
    let spin = Matrix::from_xyz(Vec3::new(-pitch, yaw, roll));
    let at = bone.c;
    *bone = spin.mul_43(bone);
    bone.c = at;
}

// ---- C interface: xr_rs_player_animation.h ----

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_pose_new(body: &mut std::mem::MaybeUninit<Body>) {
    body.write(Body::new());
}

/// # Safety
/// See [`xr_rs_pose_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_pose_die(body: *mut Body) -> bool {
    // SAFETY: as above
    unsafe { &mut *body }.die()
}

/// # Safety
/// See [`play`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_pose_play(body: *mut Body, player: Player, stage: &Stage, moves: &Moves, real: u32) {
    unsafe { play(body, player, stage, moves, real) }
}

/// The animation of a hit, by the number of the bone and the side. There is none for a wrong number.
///
/// # Safety
/// See [`xr_rs_pose_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_pose_flinch(body: *const Body, which: i32) -> Motion {
    // SAFETY: as above
    let damage = &unsafe { &*body }.all.motions.normal.damage;
    usize::try_from(which).ok().and_then(|i| damage.get(i)).copied().unwrap_or(NONE)
}

/// Legs and torso of one who stands and does nothing
///
/// # Safety
/// See [`xr_rs_pose_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_pose_stand(body: *const Body, legs: &mut Motion, torso: &mut Motion) {
    // SAFETY: as above
    let state = &unsafe { &*body }.all.motions.normal;
    (*legs, *torso) = (state.legs_idle, state.torso_idle);
}

/// A driver who steers to the right (above 0), to the left, or not. There is no animation for a wrong kind of car.
///
/// # Safety
/// See [`xr_rs_pose_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_pose_drive(body: *const Body, kind: u32, angle: f32) -> Motion {
    // SAFETY: as above
    match unsafe { &*body }.all.drivers.get(kind as usize) {
        None => NONE,
        Some(driver) if angle == 0.0 => driver.idle,
        Some(driver) if angle > 0.0 => driver.right,
        Some(driver) => driver.left,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_pose_bone(bone: &mut Matrix, which: u32, look: &Look) {
    turn_bone(bone, (which as usize).min(SHARES.len() - 1), look)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOTIONS: usize = size_of::<Motions>() / size_of::<Motion>();

    /// Every animation has its own number.
    fn motions() -> Motions {
        let all: [Motion; MOTIONS] = std::array::from_fn(|i| 100 + i as u32);
        // SAFETY: numbers only
        unsafe { std::mem::transmute(all) }
    }

    fn moves(now: u32, before: u32) -> Moves {
        Moves { now, before, accelerated: now & ACCEL == 0, own_legs: false, seen: true, zooms: false }
    }

    fn held(kind: u32, state: u32) -> Held {
        Held { kind, slot: 3, state, reload: -1, zoomed: false, safe: false, drops: false, accelerated: true }
    }

    fn body(motions: Motions) -> Body {
        Body { all: Box::new(All { motions, slow_crouch: 99, drivers: [Driver { left: NONE, right: NONE, idle: NONE }; 2] }), ..Body::new() }
    }

    fn choose(a: &Motions, m: &Moves, h: &Held) -> Pose {
        let mut pose = legs(a, m);
        body(*a).choose(h, &mut pose);
        pose
    }

    #[test]
    fn runs_with_a_weapon() {
        let a = motions();
        let pose = choose(&a, &moves(FWD, 0), &held(WEAPON, ITEM_IDLE));
        assert_eq!((pose.legs, pose.torso, pose.head), (a.normal.run.fwd, a.normal.torso[2].moving[2], a.normal.head_idle));
        assert_eq!(pose.tell, [0, ANY_MOVE]);
        let pose = choose(&a, &moves(FWD | SPRINT | JUMP, FWD), &held(WEAPON, ITEM_IDLE));
        assert_eq!((pose.legs, pose.torso, pose.tell), (a.sprint.jump[0], a.normal.torso[2].moving[3], [SPRINT, 0]));
    }

    #[test]
    fn stabs_with_the_whole_body_when_standing() {
        let a = motions();
        let pose = choose(&a, &moves(CROUCH, CROUCH), &held(KNIFE, FIRE));
        let all = a.crouch.torso[2].all_attack[0];
        assert_eq!((pose.legs, pose.torso, pose.head), (all, all, all));
        let pose = choose(&a, &moves(BACK, BACK), &held(KNIFE, FIRE));
        assert_eq!((pose.legs, pose.torso), (a.normal.run.back, a.normal.torso[2].attack_zoom));
    }

    #[test]
    fn a_busy_torso_goes_on() {
        let a = motions();
        let mut body = Body { torso: 7, busy: 1, ..body(a) };
        let mut pose = legs(&a, &moves(0, 0));
        body.choose(&held(WEAPON, FIRE), &mut pose);
        assert_eq!((pose.legs, pose.torso), (a.normal.legs_idle, 7));
    }

    #[test]
    fn crouches_slowly() {
        let a = motions();
        let slow = Held { accelerated: false, ..held(WEAPON, ITEM_IDLE) };
        assert_eq!(choose(&a, &moves(CROUCH, 0), &slow).legs, 99);
        assert_eq!(choose(&a, &moves(CROUCH, 0), &held(WEAPON, ITEM_IDLE)).legs, a.crouch.legs_idle);
        assert_eq!(choose(&a, &moves(0, 0), &slow).legs, a.normal.legs_idle);
    }

    #[test]
    fn dies_once() {
        let mut body = Body { torso: 7, ..body(motions()) };
        assert_eq!([body.die(), body.die()], [true, false]);
    }

    #[test]
    fn a_wrong_slot_is_no_animation() {
        let a = motions();
        assert_eq!([0, 1, 13, 14].map(|slot| a.crouch.torso(slot).draw != NONE), [false, true, true, false]);
        assert_eq!(MOTIONS, 835);
    }
}
