//! Where stalkers look and how fast they turn there, from `sight_manager.cpp`,
//! `sight_manager_target.cpp` and `sight_action.cpp`.
//!
//! Yaw and pitch of body and head have the opposite sign of heading and pitch of a [`Vec3`].

use super::{questions, Game};
use crate::math::{angle, crt, Matrix, Quat, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_8};
use crate::math::scalar::{clamp, is_zero, similar};

questions! {
    /// What looking and aiming ask of the game. Numbers with a fraction are given and answered as
    /// their bits.
    pub enum Ask {
        /// (from, to) A random number.
        Random,

        // ---- looking out of cover, and at an enemy ----
        /// Does the head look where it should?
        IsReached,
        /// Looks where there is the least cover.
        LookOut,
        /// (yaw) Where the head is to turn.
        TurnHead,
        /// Is there anything in the hands?
        IsArmed,
        CanKillEnemy,
        CanKillMember,
        /// (1: at the point that is visible) Looks where the enemy will be.
        Predict,
        /// Looks where the enemy is.
        LookAtEnemy,

        // ---- where somebody will be ----
        /// How many of the last places are known.
        MomentCount,
        /// (moment, 0 being the last) When.
        MomentTime,
        /// (moment, x y or z) Where.
        MomentPlace,
        /// How far ahead, in seconds.
        PredictTime,

        // ---- cover ----
        /// (yaw, 0: here, 1: at the next place) How open it is in that direction.
        Openness,

        // ---- shooting ----
        /// (yaw, pitch) Follows a shot in that direction. 1: it could hit an enemy, 2: a friend.
        Shoot,
        /// The same straight ahead.
        ShootAhead,
        /// (1 or 0) Remembers whether an enemy could be hit.
        SetCanKillEnemy,
        /// Is it an enemy that the shot meets?
        IsEnemy,

        // ---- wounds ----
        IsReady,
        IsFighting,
        IsInGroup,
        /// What the stalker is doing in the fight.
        FightAction,
    }
}

/// `SRotation`
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rotation {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// `SBoneRotation`
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Turn {
    pub current: Rotation,
    pub target: Rotation,
    pub speed: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Gaze {
    pub body: Turn,
    pub head: Turn,
}

/// How fast it turns: slower at the end.
#[repr(C)]
pub struct Speeds {
    pub body: f32,
    pub head: f32,
    pub min: f32,
    /// Closer than this it turns at `min`, ...
    pub min_angle: f32,
    /// ... and at full speed when it is further away than this.
    pub max_angle: f32,
    pub time_delta: f32,
    /// An animation moves the body.
    pub is_body_held: u32,
}

impl Speeds {
    fn at(&self, distance: f32, speed: f32) -> f32 {
        if speed <= self.min {
            return speed;
        }
        if distance < self.min_angle {
            return self.min;
        }
        if distance >= self.max_angle {
            return speed;
        }
        let factor = (distance - self.min_angle) / (self.max_angle - self.min_angle);
        self.min + factor * (speed - self.min)
    }

    fn turn(&self, current: &mut f32, target: f32, speed: f32) {
        let away = angle::difference(*current, target);
        let speed = self.at(away, speed);
        if speed * self.time_delta >= away {
            *current = target;
        } else {
            angle::turn(current, target, speed, self.time_delta);
        }
    }
}

/// `CSightManager::vfValidateAngleDependency`: the body must not turn to its target through the
/// back of the head.
fn not_past_the_head(from: f32, target: f32, head: f32) -> f32 {
    let to_target = angle::normalize_signed(target - from);
    let to_head = angle::normalize_signed(head - from);
    if to_target * to_head >= 0.0 || to_target.abs() + to_head.abs() <= PI {
        target
    } else {
        head
    }
}

/// `CSightManager::Exec_Look`: turns body and head for one frame.
pub fn turn(gaze: &mut Gaze, speeds: &Speeds) {
    let Gaze { body, head } = gaze;
    if speeds.is_body_held != 0 {
        body.target = body.current;
    }
    for r in [&mut body.current, &mut body.target, &mut head.current, &mut head.target] {
        r.yaw = angle::normalize_signed(r.yaw);
        r.pitch = angle::normalize_signed(r.pitch);
    }
    body.target.yaw = not_past_the_head(body.current.yaw, body.target.yaw, head.current.yaw);
    for (part, speed) in [(body, speeds.body), (head, speeds.head)] {
        speeds.turn(&mut part.current.yaw, part.target.yaw, speed);
        speeds.turn(&mut part.current.pitch, part.target.pitch, speed);
    }
}

/// `left_angle`
fn is_left(y1: f32, y2: f32) -> bool {
    crt::sinf(y1) * crt::cosf(y2) - crt::sinf(y2) * crt::cosf(y1) <= 0.0
}

/// `CSightManager::update` of somebody who stands: the body only follows the head when that has
/// turned too far. Returns whether the body is turning.
pub fn turn_in_place(gaze: &mut Gaze, is_turning: bool, max_left: f32, max_right: f32) -> bool {
    let (body, head) = (&mut gaze.body, &gaze.head);
    if !is_turning {
        let limit = if is_left(-head.current.yaw, -body.current.yaw) { max_left } else { max_right };
        let too_far = angle::difference(body.current.yaw, head.current.yaw) > limit;
        body.target.yaw = if too_far { head.current.yaw } else { body.current.yaw };
        return too_far;
    }
    let goes_on = angle::difference(body.current.yaw, head.target.yaw) > EPS_L;
    body.target.yaw = if goes_on { head.target.yaw } else { body.current.yaw };
    goes_on
}

/// How much each of spine, shoulders and head bends towards where the head looks.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bend {
    /// Head, shoulders, spine.
    pub factors: [f32; 3],
    pub rotations: [Matrix; 3],
}

/// `lerp` of `sight_manager.cpp`: goes on by `step`.
fn approach(from: f32, to: f32, step: f32) -> f32 {
    let (low, high, value) = if from > to { (to, from, from - step) } else { (from, to, from + step) };
    if value >= high {
        high
    } else if value <= low {
        low
    } else {
        value
    }
}

/// `CSightManager::process_action`
pub fn bend(bend: &mut Bend, gaze: &Gaze, uses_torso: bool, time_delta: f32) {
    let factors = if uses_torso { [0.0, 0.5, 0.5] } else { [0.25, 0.25, 0.5] };
    let (head, body) = (&gaze.head.current, &gaze.body.current);
    let angles = Vec3::new(
        angle::normalize_signed(-(head.pitch - body.pitch)),
        angle::normalize_signed(-(head.yaw - body.yaw)),
        angle::normalize_signed(head.roll - body.roll),
    );
    for ((now, rotation), factor) in bend.factors.iter_mut().zip(&mut bend.rotations).zip(factors) {
        *now = approach(*now, factor, time_delta);
        *rotation = Matrix::from_xyz(angles.mul(*now));
    }
}

/// `slerp_rotations`: turns a bone towards its target.
pub fn turn_bone(current: &mut Matrix, target: &Matrix, time_delta: f32, angular_speed: f32) {
    let left = Quat::from_matrix(current).unwrap_or_default();
    let right = Quat::from_matrix(target).unwrap_or_default();
    let angle = right.mul(left.inverse()).axis_angle().map_or(0.0, |(_, angle)| angle);
    if is_zero(angle, EPS_S) {
        *current = *target;
        return;
    }

    const FAST: f32 = PI / 36.0;
    const SLOWEST: f32 = PI / 180.0;
    let away = clamp(angle.abs(), EPS_L, PI);
    let mut speed = angular_speed;
    if angular_speed > FAST && away < FAST {
        speed = away;
        if speed < angular_speed && speed < SLOWEST {
            speed = SLOWEST;
        }
    }
    let factor = clamp(time_delta / (angle / speed), 0.0, 1.0);
    *current = if similar(1.0, factor, EPS) { *target } else { Matrix::from_quat(left.slerp(right, factor)) };
}

/// `SightManager::ESightType`, those that differ here
const PATH_DIRECTION: u32 = 1;
const DIRECTION: u32 = 2;
const POSITION: u32 = 3;
const FIRE_OBJECT: u32 = 9;
const FIRE_POSITION: u32 = 10;
const ANIMATION_DIRECTION: u32 = 11;

/// `CSightManager::aiming_position`, all but looking at an object. `vector` goes with the kind of
/// sight.
pub fn aiming_position(sight: u32, gaze: &Gaze, position: Vec3, vector: Vec3) -> Vec3 {
    let r = match sight {
        POSITION | FIRE_OBJECT | FIRE_POSITION => return vector,
        DIRECTION => return position.mad(vector, 10000.0),
        PATH_DIRECTION => gaze.head.target,
        ANIMATION_DIRECTION => gaze.body.current,
        _ => gaze.head.current,
    };
    position.mad(Vec3::from_hp(-r.yaw, -r.pitch), 10000.0)
}

/// `SetPointLookAngles` and, if there has to be a direction, `SetFirePointLookAngles`: yaw and
/// pitch from `eye` to `target`.
pub fn angles_to(target: Vec3, eye: Vec3, needs_direction: bool) -> [f32; 2] {
    let mut way = target.sub(eye);
    if needs_direction && is_zero(way.square_magnitude(), EPS_S) {
        way = Vec3::new(0.0, 0.0, 1.0);
    }
    let (h, p) = way.hp();
    [-h, -p]
}

/// `GetDirectionAngles`: heading and pitch of a piece of the path or, if `may_be_short`, between
/// the last two places. `None` if they are the same.
pub fn direction(from: Vec3, to: Vec3, may_be_short: bool) -> Option<(f32, f32)> {
    let way = to.sub(from);
    if may_be_short && way.magnitude() < EPS_L {
        return None;
    }
    Some(way.hp())
}

/// `SetDirectionLook`: looks along `direction`, but not up or down.
pub fn look_along(gaze: &mut Gaze, direction: Option<(f32, f32)>) {
    let Gaze { body, head } = gaze;
    match direction {
        Some((h, p)) => {
            head.target.yaw = -h;
            head.target.pitch = p * 0.0;
        }
        None => head.target = head.current,
    }
    body.target = head.target;
}

/// `SetLessCoverLook`: the yaw, up to `max_turn` from the body, with the least cover here, or with
/// the most cover lost by going on to the next place.
pub fn least_cover(body: f32, head: f32, max_turn: f32, has_next: bool, game: Game<Ask>) -> f32 {
    let openness = |yaw: f32, place| f32::from_bits(game.ask(Ask::Openness, yaw.to_bits(), place));
    let step = if has_next { 2.0 * max_turn / 60.0 } else { max_turn / 18.0 };
    let (mut best, mut best_yaw) = (-1.0, head);
    let mut yaw = body - max_turn;
    while yaw <= body + max_turn {
        let here = openness(yaw, 0);
        if has_next {
            let gain = openness(yaw, 1) - here;
            if gain > best || (similar(gain, best, EPS_L) && (yaw - body).abs() < (best_yaw - body).abs()) {
                (best, best_yaw) = (gain, yaw);
            }
        } else if here > best {
            (best, best_yaw) = (here, yaw);
        }
        yaw += step;
    }
    angle::normalize_signed(best_yaw)
}

/// Looking out of cover, `CSightAction::execute_cover_look_over`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LookOver {
    /// 0: where there is the least cover, 1: a bit to the side, 2: the first look.
    pub state: u32,
    pub since: u32,
    pub time: u32,
    pub cover_yaw: f32,
}

pub fn look_over(look: &mut LookOver, now: u32, game: Game<Ask>) {
    if look.state > 2 {
        look.state = 0;
    }
    if look.since.wrapping_add(look.time) >= now || !game.is(Ask::IsReached) {
        return;
    }
    look.since = now;
    if look.state == 1 {
        game.act(Ask::LookOut, 0);
        look.state = 0;
        return;
    }
    look.time = 3500;
    look.state = 1;
    let aside = f32::from_bits(game.ask(Ask::Random, (-PI_DIV_8).to_bits(), PI_DIV_8.to_bits()));
    game.act(Ask::TurnHead, (look.cover_yaw + aside).to_bits());
}

/// Looking at an enemy to shoot, `CSightAction::execute_fire_object`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FireLook {
    /// 0: at the middle, 1: at a point that is visible.
    pub state: u32,
    pub switched: u32,
    pub has_switched_back: u32,
    /// Where the two were when it switched.
    pub holder: Vec3,
    pub enemy: Vec3,
}

pub fn look_to_fire(look: &mut FireLook, now: u32, holder: Vec3, enemy: Vec3, game: Game<Ask>) {
    const NEAR: f32 = 5.0 * 5.0;
    let distance = enemy.distance_to_sqr(holder);
    if look.state == 0 {
        game.act(Ask::Predict, 0);
        if !game.is(Ask::IsReached)
            || !game.is(Ask::IsArmed)
            || (game.is(Ask::CanKillEnemy) && !game.is(Ask::CanKillMember))
            || distance < NEAR
        {
            return;
        }
        *look = FireLook { state: 1, switched: now, holder, enemy, ..*look };
        return;
    }

    if now >= look.switched.wrapping_add(1500) {
        let has_moved = distance > NEAR && !(look.holder.similar(holder, 0.05) && look.enemy.similar(enemy, 0.05));
        if has_moved || look.has_switched_back == 0 {
            game.act(Ask::LookAtEnemy, 0);
            look.has_switched_back = !has_moved as u32;
            look.state = 0;
            return;
        }
    }
    game.act(Ask::Predict, 1);
}

/// `CSightAction::predict_object_position`: where somebody who is at `position` now will be, if
/// there are two known places and the last but one is not too old.
pub fn predict(position: Vec3, now: u32, game: Game<Ask>) -> Vec3 {
    let count = game.number(Ask::MomentCount);
    if count <= 1 {
        return position;
    }
    let time = |moment| game.number_of(Ask::MomentTime, moment);
    let place = |moment| {
        let [x, y, z] = [0, 1, 2].map(|i| f32::from_bits(game.ask(Ask::MomentPlace, moment, i)));
        Vec3::new(x, y, z)
    };
    let last = time(0);
    let mut moment = 1;
    let mut before = time(moment);
    while before == last && moment + 1 < count {
        moment += 1;
        before = time(moment);
    }
    if now.wrapping_sub(before) >= 300 || last <= before {
        return position;
    }
    let mut way = place(0).sub(place(moment));
    way.y = 0.0;
    let velocity = way.div((last - before) as f32 / 1000.0);
    position.mad(velocity, game.float(Ask::PredictTime))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const SPEEDS: Speeds =
        Speeds { body: 3.0, head: 3.0, min: 0.24, min_angle: 0.2, max_angle: 0.8, time_delta: 0.1, is_body_held: 0 };

    #[test]
    fn turns_slower_at_the_end() {
        assert_eq!(SPEEDS.at(1.0, 3.0), 3.0);
        assert_eq!(SPEEDS.at(0.1, 3.0), 0.24);
        assert_eq!(SPEEDS.at(0.1, 0.1), 0.1);
        let mut gaze = Gaze::default();
        gaze.head.target.yaw = 1.0;
        turn(&mut gaze, &SPEEDS);
        assert_eq!(gaze.head.current.yaw, 0.3);
        assert_eq!(gaze.body.current.yaw, 0.0);
    }

    #[test]
    fn the_body_does_not_turn_through_the_back() {
        assert_eq!(not_past_the_head(0.0, -3.0, 1.0), 1.0);
        assert_eq!(not_past_the_head(0.0, -1.0, 1.0), -1.0);
    }

    #[test]
    fn the_body_follows_when_the_head_has_turned_too_far() {
        let mut gaze = Gaze::default();
        gaze.head.current.yaw = 0.5;
        assert!(!turn_in_place(&mut gaze, false, 1.0, 1.0));
        assert_eq!(gaze.body.target.yaw, 0.0);
        assert!(turn_in_place(&mut gaze, false, 0.4, 0.4));
        assert_eq!(gaze.body.target.yaw, 0.5);
        assert!(!turn_in_place(&mut gaze, true, 0.4, 0.4)); // the head looks to 0 again
    }

    #[test]
    fn looks_where_it_is_open() {
        let game = |_: Ask, yaw: u32, _: u32| (1.0 - (f32::from_bits(yaw) - 0.5).abs()).to_bits();
        let yaw = least_cover(0.0, 0.0, 0.9, false, Game(&game));
        assert!((yaw - 0.5).abs() < 0.03, "{yaw}");
    }

    #[test]
    fn looks_aside_and_back() {
        let log = RefCell::new(vec![]);
        let game = |what: Ask, _: u32, _: u32| {
            log.borrow_mut().push(what);
            (what == Ask::IsReached) as u32
        };
        let mut look = LookOver { state: 2, since: 0, time: 3500, cover_yaw: 1.0 };
        look_over(&mut look, 3500, Game(&game));
        assert_eq!(look.state, 2);
        look_over(&mut look, 3501, Game(&game));
        assert_eq!((look.state, look.since), (1, 3501));
        look_over(&mut look, 8000, Game(&game));
        assert_eq!(look.state, 0);
        assert_eq!(*log.borrow(), [Ask::IsReached, Ask::Random, Ask::TurnHead, Ask::IsReached, Ask::LookOut]);
    }

    #[test]
    fn predicts_where_it_goes() {
        let game = |what: Ask, a: u32, b: u32| match what {
            Ask::MomentCount => 3,
            Ask::MomentTime => [1000, 1000, 900][a as usize],
            Ask::MomentPlace => [[1.0f32, 5.0, 0.0], [9.0; 3], [0.0; 3]][a as usize][b as usize].to_bits(),
            _ => 0.5f32.to_bits(),
        };
        assert_eq!(predict(Vec3::ZERO, 1100, Game(&game)), Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(predict(Vec3::ZERO, 1200, Game(&game)), Vec3::ZERO);
    }
}
