//! What scripts order people and monsters to do: go there, look there, use this, play that. From
//! `script_entity_action_inline.h`, `ai/stalker/ai_stalker_script_entity.cpp` and
//! `ai/monsters/basemonster/base_monster_script.cpp`. And, from `ai/stalker/ai_stalker.cpp`,
//! `ai_stalker_feel.cpp` and `ai_stalker_events.cpp`, how stalkers turn their heads to the player and
//! what they do with things that they touch.
//!
//! An order has parts: moving, looking, a motion, a sound, particles, a thing to use, and what a monster
//! should do in general. Each says when it is done, and scripts hear of that.

use super::{questions, Game};
use crate::math::scalar::{clamp, deg2rad};
use crate::math::{angle, crt, Matrix, Vec3, EPS_L, PI_MUL_2};

questions! {
    /// What the rules ask of the game.
    pub enum Ask {
        IsControlled,
        IsDead,
        /// (error) See [`Error`].
        Complain,

        // ---- where to ----
        /// (number; 0, axis) Where he is.
        Place,
        Patrol,
        HasPreviousPoint,
        SetPreviousPoint,
        /// (cell)
        IsCell,
        IsWayActual,
        IsWayDone,

        // ---- what a stalker looks at ----
        LookAtObject,
        Look,
        LookAhead,
        /// (number; 0: where the head turns to, 1: where it is)
        HeadYaw,
        /// (number; the same)
        HeadPitch,

        // ---- what a stalker does with a thing ----
        IsWanted,
        HasThing,
        IsItem,
        HasActiveItem,
        /// (`EObjectAction`, thing) See [`Hand`].
        SetGoal,
        IsGoalReached,
        IsCarried,
        IsMagazined,
        SetQueue,
        HasWeapon,
        LoadedAmmo,
        SpareAmmo,
        IsActiveItem,
        IsReloading,
        IsTorch,
        /// (whether on)
        SwitchTorch,
        HasInInventory,
        Take,
        Drop,

        // ---- monsters ----
        IsWayNew,
        /// (number) How far from the end of the way it is enough.
        EndDistance,
        /// (number)
        IsNearEnd,
        /// (`EAction`)
        Animate,
        /// (whether)
        ForceSpeed,
        /// Does it have to go by the map? To the thing of the order.
        GoesByMapToObject,
        /// The same for the place of the order.
        GoesByMapToPlace,
        /// The same for the cell of the order.
        GoesByMapToCell,
        HeadForObject,
        HeadForPlace,
        HeadForCell,
        HasGroup,
        HasLeader,
        /// (number)
        LeastOffset,
        /// (number)
        MostOffset,
        /// (number) At random, up to 1.
        Random,
        /// (x, y as numbers) First part of the next two questions.
        Offset,
        /// (z as a number) The cell there, seen from the leader.
        CellBesideLeader,
        /// (z as a number)
        FollowLeader,
        Jump,

        // ---- by the map ----
        IsPlace,
        CellAt,
        /// (number; axis) Where it was going to before.
        PathTarget,
        PathCell,
        IsPathActual,
        /// (cell) The point of the map there.
        MapPointOf,
        /// (point)
        IsMapPoint,
        OwnMapPoint,
        /// (point)
        GoByMap,

        // ---- what a monster looks at and does ----
        /// (x, y as numbers) First part of the next question.
        Aim,
        /// (z as a number)
        LookAt,
        IsTurning,
        HasTarget,
        IsTargetGone,
        IsTargetAlive,
        TakeCorpse,
        TakeEnemy,
        /// (state) See [`State`].
        TakeState,

        // ---- touching things ----
        IsCriticallyWounded,
        IsUseful,
        CanTake,
        DoesScriptForbid,
        Receive,
        HoldsNothing,
        IsShooter,
        Hold,
        AfterTake,
        Refuse,
    }
}

// ---- one order after the other ----

/// `CScriptActionCondition`: when an order is over.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Condition {
    /// Which parts have to be done: 1 moving, 2 watching, 4 motion, 8 sound, 16 particles, 32 thing, 64
    /// time, 128 monster.
    pub flags: u32,
    /// Which parts are done, by the same numbers.
    pub done: u32,
    /// Milliseconds. The C++ means -1 to be for ever, but has it in a number without a sign, so such an order
    /// is late from its start.
    pub life: u64,
    pub start: u64,
}

const TIME: u32 = 64;
const ALL: u32 = 0xff;

/// `CScriptEntityAction::CheckIfActionCompleted`, but for the first time that it is asked: then nothing is
/// done yet.
pub fn is_over(when: &Condition, now: u32) -> bool {
    let is_late = when.start.wrapping_add(when.life) < now as u64;
    let done = when.done & !TIME | if is_late { TIME } else { 0 };
    when.flags & !(done & ALL) == 0
}

/// `CScriptEntity::SetScriptControl`: may a script take or leave somebody like this?
pub fn may_control(is_controlled: bool, wants: bool, has_name: bool, is_same_name: bool) -> bool {
    is_controlled != wants && (wants || has_name && is_same_name)
}

/// `CScriptEntity::GetUpdatedMatrix`: a place at a bone, in the world. Without a bone it is one of the world.
pub fn attach(offset: Vec3, angles: Vec3, bone: Option<(&Matrix, &Matrix)>) -> Matrix {
    let mut form = Matrix::from_hpb(angles.x, angles.y, angles.z);
    form.c = offset;
    match bone {
        Some((bone, body)) => body.mul_43(&bone.mul_43(&form)),
        None => form,
    }
}

/// `CScriptMovementAction::EGoalType`
pub mod goal {
    pub const OBJECT: u32 = 0;
    pub const PATROL_PATH: u32 = 1;
    pub const PATH_POSITION: u32 = 2;
    pub const NO_PATH_POSITION: u32 = 3;
    pub const PATH_NODE_POSITION: u32 = 4;
    pub const JUMP: u32 = 6;
    pub const FOLLOW_LEADER: u32 = 7;
}

/// What scripts are told in the log.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Error {
    NotSelected,
    HasIt,
    HasItNot,
}

fn place(game: Game<Ask>) -> Vec3 {
    let at = |axis| game.float_of(Ask::Place, 0, axis);
    Vec3::new(at(0), at(1), at(2))
}

fn patrol(game: Game<Ask>) {
    game.act(Ask::Patrol, 0);
    if game.is(Ask::HasPreviousPoint) {
        game.act(Ask::SetPreviousPoint, 0);
    }
}

// ---- what a stalker looks at ----

/// `CScriptWatchAction::EGoalType`
mod watch {
    pub const OBJECT: u32 = 0;
    pub const WATCH_TYPE: u32 = 1;
    pub const DIRECTION: u32 = 2;
    pub const CURRENT: u32 = 3;
}

/// `CAI_Stalker::bfAssignWatch`. Returns whether there is more to come.
pub fn look(is_done: &mut bool, goal: u32, game: Game<Ask>) -> bool {
    match goal {
        watch::OBJECT => game.act(Ask::LookAtObject, 0),
        watch::DIRECTION => game.act(Ask::Look, 0),
        watch::CURRENT => {
            game.act(Ask::LookAhead, 0);
            *is_done = true;
            return false;
        }
        _ => {}
    }
    let is_there = |what| angle::difference(game.float_of(what, 0, 0), game.float_of(what, 1, 0)) < EPS_L;
    *is_done = goal != watch::WATCH_TYPE && is_there(Ask::HeadYaw) && is_there(Ask::HeadPitch);
    !*is_done
}

// ---- what a stalker does with a thing ----

/// `EObjectAction`
pub(crate) mod object {
    pub const RELOAD: u32 = 2;
    pub const RELOAD_2: u32 = 3;
    pub const FIRE: u32 = 6;
    pub const FIRE_2: u32 = 8;
    pub const FIRE_NO_RELOAD: u32 = 7;
    pub const IDLE: u32 = 9;
    pub const AIM_FORCE_FULL: u32 = 14;
    pub const DROP: u32 = 11;
    pub const ACTIVATE: u32 = 16;
    pub const DEACTIVATE: u32 = 17;
    pub const USE: u32 = 18;
    pub const TAKE: u32 = 23;
}

/// What [`Ask::SetGoal`] is about.
#[repr(u32)]
#[derive(Clone, Copy)]
enum Hand {
    Empty,
    /// The thing of the order.
    Ordered,
    /// What he has in his hands.
    Active,
}

/// `CAI_Stalker::bfAssignObject`. Returns whether there is more to come.
pub fn handle(is_done: &mut bool, goal: u32, game: Game<Ask>) -> bool {
    let set = |goal: u32, hand: Hand| game.act_on(Ask::SetGoal, goal, hand as u32);
    let mut end = |done: bool| {
        *is_done = done;
        !done
    };
    if !game.is(Ask::IsWanted) || !game.is(Ask::HasThing) || !game.is(Ask::IsItem) {
        set(object::IDLE, if game.is(Ask::HasActiveItem) { Hand::Active } else { Hand::Empty });
        return end(game.is(Ask::IsGoalReached));
    }
    if !game.is(Ask::IsCarried) {
        return true;
    }
    if game.is(Ask::IsMagazined) {
        game.act(Ask::SetQueue, 0);
    }
    match goal {
        object::IDLE => {
            if !game.is(Ask::HasWeapon) {
                return end(true);
            }
            set(object::IDLE, Hand::Ordered);
            return end(game.is(Ask::IsGoalReached));
        }
        object::FIRE => {
            set(object::FIRE, Hand::Ordered);
            if game.is(Ask::HasActiveItem) && game.is(Ask::HasWeapon) && !game.is(Ask::LoadedAmmo) && !game.is(Ask::SpareAmmo) {
                end(true);
            }
        }
        object::FIRE_2 => {
            set(object::FIRE_2, Hand::Ordered);
            // Like the C++, without asking whether it is a weapon
            if game.is(Ask::HasActiveItem) && !game.is(Ask::LoadedAmmo) && !game.is(Ask::SpareAmmo) {
                end(true);
            }
        }
        object::RELOAD | object::RELOAD_2 => {
            if !game.is(Ask::HasWeapon) {
                return end(true);
            }
            set(object::RELOAD, Hand::Ordered);
            if !game.is(Ask::IsActiveItem) {
                game.act(Ask::Complain, Error::NotSelected as u32);
            } else if game.is(Ask::IsReloading) {
                end(true);
            }
        }
        object::ACTIVATE | object::DEACTIVATE => {
            let is_on = goal == object::ACTIVATE;
            if game.is(Ask::IsTorch) {
                game.act(Ask::SwitchTorch, is_on as u32);
                return true;
            }
            set(object::IDLE, if is_on { Hand::Ordered } else { Hand::Empty });
            return end(game.is(Ask::IsGoalReached));
        }
        object::USE => {
            set(object::USE, Hand::Empty);
            return end(game.is(Ask::IsGoalReached));
        }
        object::TAKE => {
            if game.is(Ask::HasInInventory) {
                game.act(Ask::Complain, Error::HasIt as u32);
                return end(true);
            }
            game.act(Ask::Take, 0);
            end(true);
        }
        object::DROP => {
            if !game.is(Ask::HasInInventory) {
                game.act(Ask::Complain, Error::HasItNot as u32);
                return end(true);
            }
            game.act(Ask::Drop, 0);
        }
        _ => {}
    }
    true
}

// ---- monsters ----

/// `EAction`
mod motion {
    pub const STAND_IDLE: u32 = 0;
    pub const SIT_IDLE: u32 = 1;
    pub const LIE_IDLE: u32 = 2;
    pub const WALK_FWD: u32 = 3;
    pub const WALK_BKWD: u32 = 4;
    pub const RUN: u32 = 5;
    pub const CAPTURE_PREPARE: u32 = 6;
    pub const EAT: u32 = 7;
    pub const SLEEP: u32 = 8;
    pub const REST: u32 = 9;
    pub const DRAG: u32 = 10;
    pub const ATTACK: u32 = 11;
    pub const STEAL: u32 = 12;
    pub const LOOK_AROUND: u32 = 13;
}

/// For an `EScriptMonsterMoveAction`. There is none for jumping.
fn motion_of_move(action: u32) -> Option<u32> {
    Some(match action {
        0 | 6 => motion::WALK_FWD, // also with the leader
        1 => motion::WALK_BKWD,
        2 | 7 => motion::RUN,
        3 => motion::DRAG,
        5 => motion::STEAL,
        _ => return None,
    })
}

/// For an `EScriptMonsterAnimAction`, of `CBaseMonster::bfAssignAnimation`. -1 if there is none.
pub fn motion_of(action: u32) -> i32 {
    const MOTIONS: [u32; 9] = [
        motion::STAND_IDLE,
        motion::CAPTURE_PREPARE,
        motion::SIT_IDLE,
        motion::LIE_IDLE,
        motion::EAT,
        motion::SLEEP,
        motion::REST,
        motion::ATTACK,
        motion::LOOK_AROUND,
    ];
    MOTIONS.get(action as usize).map_or(-1, |&motion| motion as i32)
}

/// What of a monster changes when it goes after somebody.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Follower {
    /// Where it walks beside its leader.
    pub offset: Vec3,
    /// When it chose that.
    pub chosen: u32,
}

/// How long a monster stays at the same side of its leader.
const OFFSET_TIME: u32 = 5000;

/// `CBaseMonster::GenerateNewOffsetFromLeader`
fn choose_offset(follower: &mut Follower, now: u32, game: Game<Ask>) {
    let least = game.float(Ask::LeastOffset);
    let most = game.float(Ask::MostOffset);
    let far = least + (most - least) * game.float(Ask::Random);
    let side = deg2rad(360.0) * game.float(Ask::Random);
    // `rotate_point` of (far, 0, 0)
    let (sin, cos) = (crt::sinf(side), crt::cosf(side));
    follower.offset = Vec3::new(far * cos - 0.0 * sin, 0.0, far * sin + 0.0 * cos);
    follower.chosen = now;
}

fn follow_leader(follower: &mut Follower, now: u32, game: Game<Ask>) {
    if now > follower.chosen.wrapping_add(OFFSET_TIME) {
        choose_offset(follower, now, game);
    }
    let offset = |ask, by: Vec3| {
        game.act_on(Ask::Offset, by.x.to_bits(), by.y.to_bits());
        game.number_of(ask, by.z.to_bits())
    };
    let mut has_cell = false;
    for _ in 0..3 {
        let cell = offset(Ask::CellBesideLeader, follower.offset);
        has_cell = game.of(Ask::IsCell, cell);
        if has_cell {
            break;
        }
        choose_offset(follower, now, game);
    }
    if !has_cell {
        follower.offset = Vec3::ZERO;
    }
    offset(Ask::FollowLeader, follower.offset);
}

/// `CBaseMonster::bfAssignMovement`. `action`: `EScriptMonsterMoveAction`. Returns whether there is more to
/// come.
pub fn send_monster(is_done: &mut bool, goal: u32, action: u32, is_fast: bool, follower: &mut Follower, now: u32, game: Game<Ask>) -> bool {
    if *is_done {
        return false;
    }
    if game.is(Ask::IsDead) {
        *is_done = true;
        return false;
    }
    if game.is(Ask::IsWayNew) {
        let enough = game.float(Ask::EndDistance);
        if enough > 0.0 && game.of(Ask::IsNearEnd, enough.to_bits()) {
            *is_done = true;
        }
        if game.is(Ask::IsWayActual) && game.is(Ask::IsWayDone) {
            *is_done = true;
            return false;
        }
    }
    if let Some(motion) = motion_of_move(action) {
        game.act(Ask::Animate, motion);
    }
    game.act(Ask::ForceSpeed, is_fast as u32);
    match goal {
        goal::OBJECT => {
            if !game.is(Ask::GoesByMapToObject) {
                game.act(Ask::HeadForObject, 0);
            }
        }
        goal::PATROL_PATH => patrol(game),
        goal::PATH_POSITION | goal::NO_PATH_POSITION => head_for_place(game),
        goal::FOLLOW_LEADER => {
            if game.is(Ask::HasGroup) {
                if game.is(Ask::HasLeader) {
                    follow_leader(follower, now, game);
                } else {
                    head_for_place(game);
                }
            }
        }
        goal::PATH_NODE_POSITION => {
            if !game.is(Ask::GoesByMapToCell) {
                game.act(Ask::HeadForCell, 0);
            }
        }
        goal::JUMP => game.act(Ask::Jump, 0),
        _ => {}
    }
    true
}

fn head_for_place(game: Game<Ask>) {
    if !game.is(Ask::GoesByMapToPlace) {
        game.act(Ask::HeadForPlace, 0);
    }
}

/// Where a monster was sent by the map, and to which cell.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MapGoal {
    pub place: Vec3,
    pub cell: u32,
}

const NONE: u32 = u32::MAX;

/// `CBaseMonster::AssignGamePathIfNeeded`: to another point of the map it goes by the map. `cell` may be
/// none.
pub fn go_by_map(goal: &mut MapGoal, place: Vec3, cell: u32, game: Game<Ask>) -> bool {
    // `operator ==` of the C++ for places
    let is_there = |other: Vec3| place.similar(other, EPS_L);
    let mut target = if game.of(Ask::IsCell, cell) {
        cell
    } else if game.is(Ask::IsPlace) {
        game.number(Ask::CellAt)
    } else {
        return false;
    };
    let mut is_cell = game.of(Ask::IsCell, target);
    if !is_cell {
        if goal.place.similar(place, EPS_L) && goal.cell != NONE {
            target = goal.cell;
            is_cell = true;
        } else {
            let path_cell = game.number(Ask::PathCell);
            let path_target = || Vec3::new(game.float_of(Ask::PathTarget, 0, 0), game.float_of(Ask::PathTarget, 1, 0), game.float_of(Ask::PathTarget, 2, 0));
            if game.is(Ask::IsPathActual) && is_there(path_target()) && path_cell != NONE {
                target = path_cell;
                is_cell = game.of(Ask::IsCell, target);
            }
        }
    }
    if is_cell {
        *goal = MapGoal { place, cell: target };
        let point = game.number_of(Ask::MapPointOf, target);
        if game.of(Ask::IsMapPoint, point) && game.number(Ask::OwnMapPoint) != point {
            game.act(Ask::GoByMap, point);
            return true;
        }
    }
    goal.cell = NONE;
    false
}

/// `SightManager::ESightType`
mod sight {
    pub const DIRECTION: u32 = 2;
    pub const POSITION: u32 = 3;
}

/// `CBaseMonster::bfAssignWatch`. Returns whether there is more to come.
pub fn turn_monster(is_done: &mut bool, sight: u32, vector: Vec3, game: Game<Ask>) -> bool {
    game.act(Ask::Animate, motion::STAND_IDLE);
    if *is_done {
        return false;
    }
    let look_at = |at: Vec3| {
        game.act_on(Ask::Aim, at.x.to_bits(), at.y.to_bits());
        game.act(Ask::LookAt, at.z.to_bits());
    };
    match sight {
        sight::POSITION => look_at(vector),
        sight::DIRECTION => look_at(place(game).mad(vector, 2.0)),
        _ => {}
    }
    *is_done = !game.is(Ask::IsTurning);
    !*is_done
}

/// Which delay a monster has after a sound, if the script did not say.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delay {
    /// It does not make this sound for scripts.
    Silent = -1,
    None,
    Idle,
    Eat,
    Attack,
}

/// `CBaseMonster::bfAssignSound`. `sound`: `MonsterSound::EType`.
pub fn delay_of_sound(sound: u32) -> Delay {
    match sound {
        1 => Delay::Idle,
        2 => Delay::Eat,
        3 | 9..=11 => Delay::Attack, // aggressive, threaten, steal, panic
        4 | 5 | 7 => Delay::None,    // hits somebody, is hurt, dies
        _ => Delay::Silent,
    }
}

/// What [`Ask::TakeState`] is about.
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum State {
    Rest,
    Eat,
    Attack,
    Panic,
}

/// `CBaseMonster::bfAssignMonsterAction`. `action`: `EScriptMonsterGlobalAction`.
pub fn do_with_monster(action: u32, game: Game<Ask>) {
    let is_there = |alive: bool| game.is(Ask::HasTarget) && !game.is(Ask::IsTargetGone) && game.is(Ask::IsTargetAlive) == alive;
    let state = match action {
        0 => State::Rest,
        1 if is_there(false) => {
            game.act(Ask::TakeCorpse, 0);
            State::Eat
        }
        2 | 3 if is_there(true) => {
            game.act(Ask::TakeEnemy, 0);
            if action == 2 { State::Attack } else { State::Panic }
        }
        1..=3 => State::Rest,
        _ => return,
    };
    game.act(Ask::TakeState, state as u32);
}

/// `CBaseMonster::get_enemy_strength`: 1 weak to 4 very strong. `danger`: `EDangerType`.
pub fn enemy_strength(danger: u32) -> u32 {
    if danger < 4 { danger + 1 } else { 0 }
}

// ---- turning the head to the player ----

/// How a stalker's head is turned, and when he may look again.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HeadTurn {
    /// Heading, pitch, bank, of the bone.
    pub angles: Vec3,
    /// He does not turn away before.
    pub seen: u32,
    /// He does not turn to the player before.
    pub lost: u32,
}

/// First half of `CAI_Stalker::LookAtActor`: does he turn his head to the player? `range`: from how near they look.
pub fn watches(distance: f32, range: f32, sees_player: bool, does_script_allow: bool) -> bool {
    let is_far = distance > range;
    !is_far && sees_player && does_script_allow
}

/// `CAI_Stalker::AdjustHeadOrientation`
fn turn_head(head: &mut HeadTurn, to: Vec3, dt: f32) {
    let turn = |from: f32, to: f32| angle::inertion(from, to, angle::difference(from, to), PI_MUL_2, dt);
    let from = head.angles;
    head.angles = Vec3::new(turn(from.x, to.x), turn(from.y, to.y), turn(from.z, to.z));
}

fn put_head(head: &HeadTurn, bone: &mut Matrix) {
    let Vec3 { x, y, z } = head.angles;
    *bone = bone.mul_43(&Matrix::from_hpb(x, y, z));
}

/// `CAI_Stalker::LookAtActorSoftReset`
pub fn turn_head_back(head: &mut HeadTurn, bone: &mut Matrix, dt: f32) {
    turn_head(head, Vec3::ZERO, dt);
    put_head(head, bone);
}

/// For how long a head stays as it is when the player comes into view or goes out of it.
const HEAD_TIME: u32 = 1000;

/// Second half of `CAI_Stalker::LookAtActor`. `eyes`: of the player.
pub fn turn_head_to(head: &mut HeadTurn, bone: &mut Matrix, body: &Matrix, eyes: Vec3, now: u32, dt: f32) {
    let own = body.mul_43(bone);
    let ahead = eyes.sub(own.c.mad(own.i, 0.15)).normalize();
    let (k, i, j) = ahead.orthonormal_basis_normalized();
    let wanted = own.invert().mul_43(&Matrix::from_axes(i, j.neg(), k, Vec3::ZERO));

    let (x, y, z) = wanted.hpb();
    let to = Vec3::new(clamp(x, -0.75, 0.7), clamp(y, -1.0, 1.0), clamp(z, -0.4, 0.4));
    let within = |v: f32, low: f32, high: f32| v > low && v < high;

    let is_in_view = within(to.x, -0.7, 0.65) && within(to.y, -0.9, 0.9) && within(to.z, -0.35, 0.35);
    if is_in_view && head.lost < now {
        head.seen = now.wrapping_add(HEAD_TIME);
        turn_head(head, to, dt);
    }
    // Never so: the angles were cut to less than that, and `hpb` has no bank if the others are no numbers. So
    // nobody looks away while the player is near and seen, he only stops following with his head.
    let is_out_of_view = !within(to.x, -0.75, 0.7) && !within(to.y, -1.2, 1.2) && !within(to.z, -0.5, 0.5);
    if is_out_of_view && head.seen < now {
        head.lost = now.wrapping_add(HEAD_TIME);
        turn_head(head, Vec3::ZERO, dt);
    }
    put_head(head, bone);
}

// ---- touching things ----

/// `XrRsStalkerTouch`: what a stalker touches, or what touches him.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub is_self: bool,
    pub is_item: bool,
    pub is_anomaly: bool,
    /// People and monsters can notice it
    pub is_visible: bool,
    /// A setting of the console: they do not see anomalies
    pub die_in_anomalies: bool,
}

/// `CAI_Stalker::feel_touch_contact`: would he notice this if he touches it?
pub fn notices_touch(touch: &Touch, takes_items: bool, minds_anomalies: bool) -> bool {
    let is_left_alone = !takes_items && touch.is_item || touch.is_self;
    let is_anomaly_known = !(touch.die_in_anomalies || minds_anomalies) && touch.is_anomaly && touch.is_visible;
    !is_left_alone && !is_anomaly_known
}

/// `CAI_Stalker::feel_touch_on_contact`: could this touch him?
pub fn is_touched(touch: &Touch, is_hurt_by_anomalies: bool) -> bool {
    touch.is_visible && (touch.die_in_anomalies || is_hurt_by_anomalies || !touch.is_anomaly)
}

/// `CAI_Stalker::feel_touch_new`: he takes what he can use. Returns whether he leaves it, but may take it later.
pub fn touch(touch: &Touch, minds_anomalies: bool, is_wounded: bool, game: Game<Ask>) -> bool {
    if !touch.is_visible || !(touch.die_in_anomalies || minds_anomalies) && touch.is_anomaly {
        return false;
    }
    let is_wanted = !is_wounded && !game.is(Ask::IsCriticallyWounded) && touch.is_item && game.is(Ask::IsUseful) && game.is(Ask::CanTake);
    if is_wanted && !game.is(Ask::DoesScriptForbid) {
        game.act(Ask::Take, 0);
    }
    !is_wanted
}

/// `CAI_Stalker::OnEvent`: he gets a thing.
pub fn get(game: Game<Ask>) {
    if !game.is(Ask::CanTake) {
        game.act(Ask::Refuse, 0);
        return;
    }
    game.act(Ask::Receive, 0);
    if game.is(Ask::HoldsNothing) && game.is(Ask::IsControlled) && game.is(Ask::IsShooter) {
        game.act(Ask::Hold, 0);
    }
    game.act(Ask::AfterTake, 0);
}

/// How a script made an order to go somewhere, or changed one: `CScriptMovementAction`.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Made {
    /// `SetObjectToGo`
    Object,
    /// `SetPatrolPath`
    Patrol,
    /// `SetPosition`
    Place,
    /// `SetInputKeys`
    Keys,
    /// A place and a speed.
    Straight,
    /// A place for a monster.
    MonsterPlace,
    /// A cell for a monster.
    Cell,
}

/// What kind of goal an order has after `made`. `action` is `EScriptMonsterMoveAction`, which only counts for
/// [`Made::MonsterPlace`].
pub fn goal_of(made: Made, action: u32) -> u32 {
    match made {
        Made::Object => 0,
        Made::Patrol => 1,
        Made::Place => 2,
        Made::Straight => 3,
        Made::Cell => 4,
        Made::Keys => 5,
        Made::MonsterPlace => match action {
            4 => 6,     // jumps
            6 | 7 => 7, // walks or runs with the leader
            _ => 2,
        },
    }
}
