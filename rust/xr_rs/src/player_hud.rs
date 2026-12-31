//! The player's hands and what they hold: how far an animation is, how an item keeps away from a wall and
//! where its barrel points, how free look, scripts and layers of movement move the hands, how an arm
//! reaches for a target, and where the items hang. Port of the arithmetic and the rules of
//! `src/xrGame/HudItem.cpp` and `player_hud.cpp`. The sway of the hands is in [`crate::gear::hands`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::scalar::{clamp, i_floor, max, min};
use crate::math::{angle, crt, Matrix, Quat, Vec3, Vec4, EPS_L, EPS_S, PI};

const DEGREE: f32 = PI / 180.0;

/// `EMoveCommand`
const ACCEL: u32 = 1 << 5;
const CROUCH: u32 = 1 << 4;
const SPRINT: u32 = 1 << 12;
const ANY_MOVE: u32 = 0xf;
/// `script_anim_part` without an animation of a script
pub(crate) const NO_PART: u32 = 0xff;

// ---- animations of an item ----

/// `CHudItem`, from `m_fPreviousMotionTime` to `m_fCurrentMotionSpeed`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub(crate) before: f32,
    pub(crate) now: f32,
    pub(crate) length: f32,
    pub(crate) end: f32,
    pub(crate) speed: f32,
}

impl Clock {
    pub(crate) const STOPPED: Clock = Clock { before: 0.0, now: 0.0, length: 0.0, end: 0.0, speed: 0.0 };

    /// `PlayHUDMotion`: an animation begins. How long it lasts in milliseconds. `ends` is how much to cut
    /// off its end: what the caller wants, the item's settings and the console, where the last one counts.
    pub(crate) fn begin(&mut self, millis: u32, stops: bool, ends: [f32; 3]) -> u32 {
        self.before = 0.0;
        self.now = 0.0;
        self.length = millis as f32 / 1000.0;
        self.end = self.length - 0.033343;
        if !(stops && self.speed > 0.0) {
            return millis;
        }
        let duration = self.length / self.speed;
        if let Some(cut) = ends.into_iter().rev().find(|&e| e != 0.0) {
            self.end = max(0.0, duration - cut) * self.speed;
        }
        i_floor(duration * 1000.0 + 0.5) as u32
    }

    /// `UpdateCL`: whether the animation is over
    pub(crate) fn tick(&mut self, dt: f32, stops: bool) -> bool {
        self.before = self.now;
        self.now += dt * self.speed;
        let over = self.now > self.end;
        if over && !stops {
            self.now -= self.length;
        }
        over && stops
    }
}

/// `player_hud::motion_length`: milliseconds
pub(crate) fn millis(length: f32, own_speed: f32, speed: f32) -> u32 {
    i_floor(0.5 + 1000.0 * length / (own_speed * speed)) as u32
}

// ---- walls and aim ----

/// The `lerp` of HudItem.cpp
pub(crate) fn approach(from: f32, to: f32, t: f32) -> f32 {
    let t = clamp(t, 0.0, 1.0);
    from * (1.0 - t) + to * t
}

/// `UpdateNearWall`: how close the wall is, by what the camera sees or how deep the barrel is in it
pub(crate) fn near_wall(by_item: bool, range: f32, nearest: f32, farthest: f32, span: f32) -> f32 {
    if by_item {
        let deep = -range;
        if deep < 0.0 { 0.0 } else { deep }
    } else {
        1.0 - (clamp(range, nearest, farthest) - nearest) / span
    }
}

/// How the camera and the player stand, for [`Aim::turn`]
pub(crate) struct Aim {
    pub(crate) start: Vec3,
    pub(crate) dir: Vec3,
    pub(crate) range: f32,
    pub(crate) body: Vec3,
    pub(crate) view: Matrix,
    pub(crate) view_inverse: Matrix,
    pub(crate) torso_yaw: f32,
    /// Shots come from the barrel, and go where it points
    pub(crate) from_barrel: bool,
    pub(crate) along_barrel: bool,
    pub(crate) first_person: bool,
    pub(crate) free_look: bool,
}

impl Aim {
    /// `ApplyAimModifiers`
    pub(crate) fn turn(&self, m: &mut Matrix) {
        if !self.from_barrel {
            m.c = if self.first_person {
                self.start
            } else {
                self.start.mad(self.dir, self.body.sub(self.start).dot(self.dir))
            };
        }
        if self.along_barrel {
            return;
        }
        let at = m.c;
        let (mut h, mut p) = self.start.mad(self.dir, self.range).sub(at).normalize().hp();
        let (_, _, b) = self.view_inverse.hpb();
        if self.free_look {
            h -= angle::normalize_signed(self.torso_yaw) - self.view.hpb().0;
            p -= if p < 0.0 { 0.0 } else { p };
        }
        *m = Matrix { c: at, ..Matrix::from_hpb(h, p, b) };
    }
}

/// Which way a point is, and how far
fn way(from: Vec3, to: Vec3) -> (Vec3, f32) {
    let way = to.sub(from);
    (way.normalize(), way.magnitude())
}

/// Just before what a ray has hit
fn just_before(start: Vec3, dir: Vec3, range: f32) -> Vec3 {
    start.add(dir.mul((range as f64 * 0.99) as f32))
}

// ---- places ----

/// Degrees and a position
pub(crate) fn place(turn: Vec3, at: Vec3) -> Matrix {
    let a = turn.mul(DEGREE);
    Matrix { c: at, ..Matrix::from_hpb(a.x, a.y, a.z) }
}

/// Radians about each axis, one after the other
fn turn_axes(turn: Vec3) -> Matrix {
    Matrix::rotate_z(turn.z).mul_43(&Matrix::rotate_y(turn.y).mul_43(&Matrix::rotate_x(turn.x)))
}

/// The same with a position
pub(crate) fn turned(turn: Vec3, at: Vec3) -> Matrix {
    Matrix { c: at, ..turn_axes(turn) }
}

/// `FingerCallback`: a finger goes to its target.
pub(crate) fn finger(bone: &mut Matrix, current: &mut Vec3, target: Vec3, dt: f32) {
    *current = if target.similar(*current, EPS_L) { target } else { current.add(target.sub(*current).mul(dt / 0.1)) };
    *bone = bone.mul_43(&turn_axes(*current));
}

// ---- the hands in a frame ----

/// What turns the hands in free look
pub(crate) struct Look {
    pub(crate) dt: f32,
    pub(crate) fov: f32,
    pub(crate) torso_yaw: f32,
    pub(crate) camera_yaw: f32,
    pub(crate) on: bool,
}

/// The hands follow the head only in part. How far they have to come back so that nobody sees where the
/// arms end. `control` goes from 0 to 1 while free look begins.
pub(crate) fn free_look(hands: &mut Matrix, control: &mut f32, l: &Look) -> f32 {
    let mut back = 0.0;
    if *control > 0.0 {
        let pitch = hands.k.p();
        let less = if pitch > 0.0 { pitch * (1.0 - l.fov) } else { pitch * (1.0 - l.fov / 2.0) };
        let pitch = angle::lerp(pitch, less, *control);
        let body = -angle::normalize_signed(l.torso_yaw);
        let turn = angle::difference_signed(body, -angle::normalize_signed(l.camera_yaw));
        if pitch < 0.0 {
            back += pitch * 0.35;
        }
        back = clamp(back - turn.abs() * 0.1, -0.2, 0.0);
        let yaw = angle::lerp(body, hands.k.h() + turn * l.fov, *control);
        let k = hands.k.lerp(Vec3::from_hp(yaw, pitch), *control);
        (hands.k, hands.j, hands.i) = k.orthonormal_basis_normalized();
    }
    let step = l.dt / 0.3;
    *control = clamp(if l.on { *control + step } else { *control - step }, 0.0, 1.0);
    back
}

/// Moves the hands back in free look. `offsets` are the settings of the items in them.
pub(crate) fn come_back(at: [&mut Vec3; 2], back: f32, control: f32, mut offsets: [f32; 2], safe: bool, second_item: bool) {
    if safe {
        offsets[0] = offsets[0].max(0.5);
        if !second_item {
            offsets[1] = offsets[1].max(0.5);
        }
    }
    let k = back * control;
    for (at, offset) in at.into_iter().zip(offsets) {
        let z = offset * k;
        at.z += z;
        at.y += z / 2.0;
    }
}

/// The animation of a script, which brings its own offset
pub(crate) struct ScriptOffset {
    pub(crate) camera: Matrix,
    pub(crate) at: Vec3,
    pub(crate) turn: Vec3,
    pub(crate) factor: f32,
    pub(crate) part: u32,
    pub(crate) last_part: u32,
    pub(crate) keeps_look: [bool; 2],
    pub(crate) has_items: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Hand {
    base: Matrix,
    at: Vec3,
    turn: Vec3,
    /// Answers
    pub(crate) offset: Matrix,
    pub(crate) place: Matrix,
}

impl Hand {
    pub(crate) fn new(base: Matrix, at: Vec3, turn: Vec3) -> Hand {
        Hand { base, at, turn, offset: Matrix::IDENTITY, place: Matrix::IDENTITY }
    }
}

pub(crate) fn place_hands(hands: &mut [Hand; 2], s: &ScriptOffset) {
    let whole = s.part == 2 || (s.part != 0 && s.part != NO_PART && !s.has_items);
    // The part is gone already when an animation has ended, so what goes back is the part that played.
    let blends = [matches!(s.last_part, 0 | 2), s.last_part != 0];
    for (i, h) in hands.iter_mut().enumerate() {
        if whole {
            (h.at, h.turn) = (s.at, s.turn);
            if !s.keeps_look[i] {
                h.base = s.camera;
            }
        } else if s.factor != 0.0 && blends[i] {
            h.at = h.at.lerp(s.at, s.factor);
            h.turn = h.turn.lerp(s.turn, s.factor);
            if !s.keeps_look[i] {
                h.base = s.camera.inertion(&h.base, s.factor);
            }
        }
        h.offset = place(h.turn, h.at);
        h.place = h.base.mul(&h.offset);
    }
}

/// The end of a frame for the animation of a script: its offset and how much it is locked to the camera
pub(crate) fn script_goes_on(factor: &mut f32, lock: &mut f32, lock_target: f32, lock_time: f32, dt: f32, plays: bool) {
    if plays {
        *factor += dt * 2.5;
        let step = if lock_time > 0.0 { dt / lock_time } else { 1.0 };
        *lock += clamp(lock_target - *lock, -step, step);
    } else {
        *factor -= dt * 5.0;
    }
}

// ---- layers ----

/// Slow at both ends
fn eased(t: f32) -> f32 {
    10.0 * t * t * t - 15.0 * t * t * t * t + 6.0 * t * t * t * t * t
}

fn part_of(turn: Quat, at: Vec3, amount: f32, eased: f32) -> Matrix {
    Matrix::from_quat_pos(Quat::IDENTITY.slerp(turn, eased), at.mul(amount))
}

/// `XFORM` of `movement_layer` and `script_layer`
pub(crate) fn layer(animation: &Matrix, amount: f32, power: f32) -> Matrix {
    let eased = eased(amount);
    let mut turn = Quat::from_matrix(animation).unwrap_or_default();
    if let Some((axis, angle)) = turn.axis_angle() {
        turn = Quat::from_axis_angle(axis, angle * power);
    }
    part_of(turn, animation.c, power * eased, eased)
}

/// `hud_offset::XFORM`
pub(crate) fn offset(at: Vec3, turn: Vec3, amount: f32) -> Matrix {
    let eased = eased(amount);
    let a = turn.mul(DEGREE);
    let turn = Quat::from_matrix(&Matrix::from_hpb(-a.x, -a.y, -a.z)).unwrap_or_default();
    part_of(turn, at, eased, eased)
}

pub(crate) fn fade(amount: f32, on: bool, step: f32) -> f32 {
    clamp(if on { amount + step } else { amount - step }, 0.0, 1.0)
}

/// How much of a layer of movement each hand gets. A hand that holds nothing goes with the other one.
pub(crate) fn fade_movement(amounts: &mut [f32; 2], on: bool, needs: [bool; 2], items: [bool; 2], dt: f32) {
    let step = dt / 0.4;
    if on && (needs[0] || needs[1]) {
        for (me, other) in [(0, 1), (1, 0)] {
            if needs[me] {
                amounts[me] += step;
                if !items[other] {
                    amounts[other] += step;
                } else if !needs[other] {
                    amounts[other] -= step;
                }
            }
        }
    } else {
        *amounts = amounts.map(|a| a - step);
    }
    *amounts = amounts.map(|a| clamp(a, 0.0, 1.0));
}

/// Adds a layer to a hand, about a bone if there is one.
pub(crate) fn add_layer(hand: &mut Matrix, layer: &Matrix, bone: Option<&Matrix>) {
    *hand = match bone {
        Some(bone) => hand.mul_43(&about(bone, layer)),
        None => hand.mul_43(layer),
    }
}

/// Moves something about a bone instead of its middle.
fn about(bone: &Matrix, m: &Matrix) -> Matrix {
    bone.mul_43(m).mul_43(&bone.invert())
}

// ---- the sway of scripts ----

/// `hud_sway_params`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SwayParams {
    pub(crate) speed: f32,
    pub(crate) return_speed: f32,
    pub(crate) least: f32,
    pub(crate) limit: Vec4,
    pub(crate) lean_at: Vec3,
    pub(crate) lean_turn: Vec3,
    pub(crate) leans: f32,
    pub(crate) lean_time: f32,
    pub(crate) camera_limit: f32,
    pub(crate) camera_least: f32,
}

impl SwayParams {
    pub(crate) const NONE: SwayParams = SwayParams {
        speed: 0.0,
        return_speed: 0.0,
        least: 0.0,
        limit: Vec4::new(0.0, 0.0, 0.0, 0.0),
        lean_at: Vec3::ZERO,
        lean_turn: Vec3::ZERO,
        leans: 0.0,
        lean_time: 0.0,
        camera_limit: 0.0,
        camera_least: 0.0,
    };

    /// `blend`. One that does not lean adds nothing to where the hands lean.
    fn add(&mut self, p: &SwayParams, w: f32) {
        self.speed += p.speed * w;
        self.return_speed += p.return_speed * w;
        self.least += p.least * w;
        self.limit = self.limit.add(p.limit.mul(w));
        let lean = if p.leans != 0.0 { w } else { 0.0 };
        self.lean_at = self.lean_at.mad(p.lean_at, lean);
        self.lean_turn = self.lean_turn.mad(p.lean_turn, lean);
        self.leans += lean;
        self.lean_time += p.lean_time * w;
        self.camera_limit += p.camera_limit * w;
        self.camera_least += p.camera_least * w;
    }

    /// What a hand sways like: a mix of the hands, the item and what the script has set. What is missing
    /// leaves its share to the others.
    pub(crate) fn mix(weights: Vec3, hands: &SwayParams, item: Option<&SwayParams>, own: Option<&SwayParams>) -> SwayParams {
        let mut hands_part = weights.x;
        let item_part = if item.is_some() { weights.y } else { 0.0 };
        let own_part = if own.is_some() { weights.z } else { 0.0 };
        let mut total = hands_part + item_part + own_part;
        if total <= 0.0 {
            hands_part = 1.0;
            total = 1.0;
        }
        if !(item_part > 0.0 || own_part > 0.0) {
            return *hands;
        }
        let mut p = SwayParams::NONE;
        p.add(hands, hands_part / total);
        for (part, from) in [(item_part, item), (own_part, own)] {
            if let (true, Some(from)) = (part > 0.0, from) {
                p.add(from, part / total);
            }
        }
        p
    }
}

// ---- arms ----

/// `XrRsArm`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arm {
    wrist_from_forearm: Matrix,
    hand_from_forearm: Matrix,
    pole_dir: Vec3,
    /// Upper arm, forearm, and as far as the wrist
    lengths: [f32; 3],
    pole: Vec3,
    pub(crate) bones: [u16; 4],
    pub(crate) enabled: bool,
    pub(crate) initialized: bool,
    pole_dir_valid: bool,
}

pub(crate) struct Reach<'a> {
    /// Upper arm, forearm, its twist and the hand, as the animation has them
    pub(crate) animated: [Matrix; 4],
    /// Where the hand should be
    pub(crate) target: Option<&'a Matrix>,
    /// The last three bones as the model was made, if the arm is new
    pub(crate) bind: Option<&'a [Matrix; 3]>,
    /// Place of the hands and of the shoulder, if the shoulder has to stay with the body
    pub(crate) hands: Option<&'a Matrix>,
    pub(crate) shoulder: Option<&'a Matrix>,
    pub(crate) tolerance: f32,
    pub(crate) tolerance_offset: f32,
}

/// Some way across `v`
fn across(v: Vec3) -> Vec3 {
    if v.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) }
}

/// Turns `v` about an axis.
fn about_axis(v: Vec3, axis: Vec3, cos: f32, sin: f32) -> Vec3 {
    v.mul(cos).mad(axis.cross(v), sin).mad(axis, axis.dot(v) * (1.0 - cos))
}

/// `apply_ik_pos_dir`: turns a bone the short way, so that the arm does not twist.
fn point_bone(bone: &Matrix, from: Vec3, to: Vec3, at: Vec3) -> Matrix {
    let mut axis = from.cross(to);
    let cos = clamp(from.dot(to), -1.0, 1.0);
    let mut sin = axis.magnitude();
    if sin > EPS_S {
        axis = axis.div(sin);
    } else if cos < 0.0 {
        axis = from.cross(across(from)).normalize_safe();
        sin = 0.0;
    } else {
        return Matrix { c: at, ..*bone };
    }
    let turn = |v| about_axis(v, axis, cos, sin);
    Matrix { i: turn(bone.i), j: turn(bone.j), k: turn(bone.k), c: at, ..*bone }
}

impl Arm {
    pub(crate) const NEW: Arm = Arm {
        wrist_from_forearm: Matrix::IDENTITY,
        hand_from_forearm: Matrix::IDENTITY,
        pole_dir: Vec3::ZERO,
        lengths: [0.0; 3],
        pole: Vec3::ZERO,
        bones: [0; 4],
        enabled: false,
        initialized: false,
        pole_dir_valid: false,
    };

    /// `animation_ik_pole`: where the elbow of the animation points. An arm that is nearly straight does not
    /// say, then it is the way it last was.
    fn animated_pole(&mut self, a: &[Matrix; 4]) -> Option<Vec3> {
        let axis = a[3].c.sub(a[0].c);
        let distance = axis.magnitude();
        if distance < EPS_S {
            return None;
        }
        let axis = axis.div(distance);
        let upper = a[1].c.sub(a[0].c);
        let origin = a[0].c.mad(axis, upper.dot(axis));
        let mut bend = a[1].c.sub(origin);
        if bend.magnitude() > max(EPS_S, upper.magnitude() * 0.001) {
            bend = bend.normalize_safe();
            self.pole_dir = bend;
            self.pole_dir_valid = true;
        } else {
            if !self.pole_dir_valid {
                return None;
            }
            bend = self.pole_dir;
            bend = bend.mad(axis, -bend.dot(axis));
            if bend.square_magnitude() < EPS_S * EPS_S {
                return None;
            }
            bend = bend.normalize_safe();
        }
        Some(origin.mad(bend, 1.5))
    }

    /// The arm is new: what stays the same whatever it does. False if it has no length.
    fn measure(&mut self, a: &[Matrix; 4], bind: &[Matrix; 3]) -> bool {
        let inverse = bind[0].invert();
        self.wrist_from_forearm = inverse.mul_43(&bind[1]);
        self.hand_from_forearm = inverse.mul_43(&bind[2]);
        self.pole_dir_valid = false;
        self.lengths = [a[0].c.distance_to(a[1].c), a[1].c.distance_to(a[3].c), a[1].c.distance_to(a[2].c)];
        if self.lengths[0] < EPS_S || self.lengths[1] < EPS_S {
            return false;
        }
        self.pole = Vec3::new(0.0, -1.0, 0.0);
        self.initialized = true;
        true
    }

    /// The middle of `player_hud::solve_hand_ik`: the four bones of an arm whose hand reaches the target
    pub(crate) fn reach(&mut self, r: &Reach) -> Option<[Matrix; 4]> {
        let mut a = r.animated;
        let target = *r.target.unwrap_or(&r.animated[3]);
        if let Some(bind) = r.bind {
            if !self.measure(&a, bind) {
                return None;
            }
        }
        let mut animated_pole = self.animated_pole(&a);
        if let (Some(hands), Some(shoulder)) = (r.hands, r.shoulder) {
            // The hand goes with the hands, the shoulder with the camera.
            let reference = hands.invert().mul_43(shoulder);
            a = a.map(|bone| reference.mul_43(&bone));
            animated_pole = animated_pole.map(|p| reference.transform_tiny(p));
        }
        let mut shoulder = a[0].c;
        let [upper, lower, to_wrist] = self.lengths;

        let dir = target.c.sub(shoulder);
        let mut distance = dir.magnitude();
        if distance < EPS_S {
            return None;
        }
        let dir = dir.div(distance);
        if r.tolerance > 0.0 && distance + r.tolerance_offset > upper + lower {
            // Too far: the shoulder comes a bit closer.
            let reach = max(upper + lower - r.tolerance_offset, (upper - lower).abs() + EPS_S);
            let shift = min(distance - reach, r.tolerance);
            shoulder = shoulder.mad(dir, shift);
            animated_pole = animated_pole.map(|p| p.mad(dir, shift));
            distance -= shift;
        }
        let pole = animated_pole.map_or(self.pole, |p| p.sub(shoulder));
        let straight = |v: Vec3| v.square_magnitude() < EPS_S * EPS_S;
        let mut normal = dir.cross(pole);
        if straight(normal) {
            normal = dir.cross(self.pole);
            if straight(normal) {
                normal = dir.cross(across(dir));
            }
        }
        let normal = normal.normalize_safe();
        self.pole = normal.cross(dir).normalize_safe();

        let (elbow, hand);
        if distance > upper + lower - 1e-5 {
            elbow = shoulder.mad(dir, upper);
            hand = elbow.mad(dir, lower);
        } else {
            let cos = (distance * distance + upper * upper - lower * lower) / (2.0 * upper * distance);
            let angle = crt::acosf(clamp(cos, -1.0, 1.0));
            let to_elbow = about_axis(dir, normal, crt::cosf(angle), crt::sinf(angle));
            elbow = shoulder.mad(to_elbow.normalize_safe(), upper);
            hand = target.c;
        }

        let unit = |from: Vec3, to: Vec3| to.sub(from).normalize_safe();
        let forearm = unit(elbow, hand);
        let bones = [
            point_bone(&a[0], unit(a[0].c, a[1].c), unit(shoulder, elbow), shoulder),
            point_bone(&a[1], unit(a[1].c, a[3].c), forearm, elbow),
        ];
        // The forearm takes half of the hand's roll. What counts as no roll is how the model was made, not
        // what the animation does.
        let level = bones[1].mul_43(&self.hand_from_forearm);
        let (mut sin, mut cos) = (0.0, 0.0);
        for (from, to) in [(level.i, target.i), (level.j, target.j), (level.k, target.k)] {
            sin += forearm.dot(from.cross(to));
            cos += from.dot(to) - forearm.dot(from) * forearm.dot(to);
        }
        let roll = if sin * sin + cos * cos > EPS_S * EPS_S { crt::atan2f(sin, cos) * 0.5 } else { 0.0 };
        let wrist = bones[1].mul_43(&self.wrist_from_forearm);
        let rolled = |v| about_axis(v, forearm, crt::cosf(roll), crt::sinf(roll));
        let wrist = Matrix { i: rolled(wrist.i), j: rolled(wrist.j), k: rolled(wrist.k), c: elbow.mad(forearm, to_wrist), ..wrist };
        Some([bones[0], bones[1], wrist, Matrix { c: hand, ..target }])
    }
}

// ---- the hands at a wall ----

/// `apply_nearwall`: moves a hand, and its item with it.
pub(crate) fn keep_off(hand: &mut Matrix, wall: &mut Matrix, item: &mut Matrix) {
    *hand = hand.mul_43(wall);
    let delta = hand.invert().mul_43(item);
    *wall = delta.invert().mul_43(wall).mul_43(&delta);
    *item = item.mul_43(wall);
}

/// Which way an item gives way to a wall, seen from the camera
pub(crate) fn away(barrel: Vec3, view: &Matrix) -> Vec3 {
    view.transform_dir(barrel.mul(-1.0))
}

pub(crate) fn give_way(wall: &mut Matrix, dir: &mut Vec3, by: f32) {
    *dir = dir.mul(by);
    wall.c = wall.c.add(*dir);
}

/// While aiming the other hand goes with the weapon.
pub(crate) fn goes_with(m: &mut Matrix, main: &Matrix, zoom: f32) {
    for (a, b) in [(&mut m.i, main.i), (&mut m.j, main.j), (&mut m.k, main.k)] {
        *a = a.lerp(b, zoom).normalize();
    }
    m.c = m.c.lerp(main.c, zoom);
}

// ---- rules ----

/// `TryPlayAnimIdle`, `bare_hands_idle_kind`: 0 stands, 1 sprints, 2 walks, 3 crouches
pub(crate) fn idle_kind(moves: bool, sprints: bool, crouches: bool) -> u32 {
    match (moves, sprints, crouches) {
        (false, ..) => 0,
        (_, true, _) => 1,
        (_, _, false) => 2,
        _ => 3,
    }
}

/// `CHudItem::OnMovementChanged`: whether an item that rests starts its animation anew
pub(crate) fn starts_anew(stops: bool, command: u32) -> bool {
    !stops && matches!(command, SPRINT | ANY_MOVE | CROUCH | ACCEL)
}

/// `updateMovementLayerState`: a bit for each layer of `eMovementLayers`
pub(crate) fn movement_layers(zoomed: bool, moves: bool, crouches: bool, sprints: bool, runs: bool) -> u32 {
    const AIM_WALK: u32 = 1;
    const AIM_CROUCH: u32 = 1 << 1;
    const CROUCH: u32 = 1 << 2;
    const WALK: u32 = 1 << 3;
    const RUN: u32 = 1 << 4;
    const SPRINT: u32 = 1 << 5;
    const AIM_IDLE: u32 = 1 << 6;
    const IDLE: u32 = 1 << 7;
    let stands = if zoomed { AIM_IDLE } else { IDLE };
    let goes = match (zoomed, crouches) {
        _ if !moves => 0,
        (true, true) => AIM_CROUCH,
        (true, false) => AIM_WALK,
        (false, true) => CROUCH,
        _ if sprints => SPRINT,
        _ if runs => RUN,
        _ => WALK,
    };
    stands | goes
}

/// `play_blend`: the parts of the left model that get an animation, and those of the right one from bit 8.
/// `who` is 0 for both hands, 1 for the left and 2 for the right one. `posed` hands keep their pose.
pub(crate) fn parts(who: u32, by_script: bool, script_part: u32, posed: [bool; 2]) -> u32 {
    let left = if posed[0] { 0b0111 } else { 0b1111 };
    let right = if posed[1] { 0b00101 } else { 0b10101 } << 8;
    match who {
        0 if !by_script && script_part == 2 => 0,
        // The two halves do not know that they are a script's.
        0 => parts(1, false, script_part, posed) | parts(2, false, script_part, posed),
        1 if by_script || script_part != 1 => left,
        2 if by_script || script_part != 0 => right,
        _ => 0,
    }
}

/// `re_sync_anim`: whether the right (bit 0) and the left model (bit 1) take over an animation in a part.
/// `from` is the part it comes from: 1 on the left, 2 on the right model.
pub(crate) fn follows(from: u32, part: u32, posed: [bool; 2]) -> u32 {
    let source = |model: u32| from == model && part == from;
    let right = part != 1 && !source(2) && !(part == 4 && posed[1]);
    let left = !source(1) && !(part == 3 && posed[0]);
    right as u32 | (left as u32) << 1
}

/// `script_anim_blocked_reason`: for each hand 1 if its item is busy, 2 if it plays with it
pub(crate) fn blocked_reason(items: [u32; 2], script_part: u32) -> u32 {
    match items {
        [0, 0] if script_part != NO_PART => 5,
        [0, 0] => 0,
        [0, left] => left + 2,
        [right, _] => right,
    }
}

/// `hud_sway_active`
pub(crate) fn script_hand_sways(hand: u32, part: u32, last_part: u32, factor: f32) -> bool {
    let part = if part != NO_PART {
        part
    } else if factor > 0.0 {
        last_part
    } else {
        NO_PART
    };
    part == 2 || part == hand
}

// ---- what is before a barrel ----

/// Where shots begin, and where they go
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sight {
    pub(crate) start: Vec3,
    pub(crate) dir: Vec3,
    /// How far it is looked, if something is in front of the barrel
    pub(crate) range: f32,
    pub(crate) barrel_dist: f32,
    pub(crate) barrel_blocked: bool,
}

/// `CHudItem::Ray`: what the barrel of an item points at, if nothing is between it and `eye`. Otherwise it is what is in the way,
/// seen from `eye` in the first person, and from where `camera` sees that in the third. `pick` says how far a ray gets, if it
/// hits something at all.
pub(crate) fn sight(barrel: &Matrix, eye: Vec3, camera: Vec3, first_person: bool, mut pick: impl FnMut(Vec3, Vec3, f32) -> (f32, bool)) -> Sight {
    let (dir, range) = way(eye, barrel.c);
    let (hit, blocked) = pick(eye, dir, range);
    let free = Sight { start: barrel.c, dir: barrel.k, range: 0.0, barrel_dist: range, barrel_blocked: blocked };
    if !blocked {
        return free;
    }
    if first_person {
        return Sight { start: eye, dir, range, ..free };
    }
    let wall = just_before(eye, dir, hit);
    let (dir, range) = way(wall, camera);
    let start = just_before(wall, dir, pick(wall, dir, range).0);
    let (dir, range) = way(start, barrel.c);
    Sight { start, dir, range, barrel_dist: range, ..free }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance_to(b) < 1e-4
    }

    /// A wall at `x` = 2 that is seen from both sides
    fn wall(start: Vec3, dir: Vec3, range: f32) -> (f32, bool) {
        let hit = (2.0 - start.x) / dir.x;
        if hit > 0.0 && hit < range { (hit, true) } else { (range, false) }
    }

    #[test]
    fn a_barrel_behind_a_wall_does_not_shoot_from_there() {
        let mut barrel = Matrix::translate(Vec3::new(1.0, 0.0, 0.0));
        let eye = Vec3::ZERO;
        let free = sight(&barrel, eye, eye, true, wall);
        assert!(!free.barrel_blocked && free.start == barrel.c && free.dir == barrel.k && free.barrel_dist == 1.0);
        barrel.c.x = 4.0;
        let first = sight(&barrel, eye, eye, true, wall);
        assert!(first.barrel_blocked && first.start == eye && near(first.dir, Vec3::new(1.0, 0.0, 0.0)) && first.range == 4.0 && first.barrel_dist == 4.0);
        // From behind: to the wall, almost back to the camera, and from there to the barrel
        let camera = Vec3::new(-8.0, 0.0, 0.0);
        let third = sight(&barrel, eye, camera, false, wall);
        assert!(third.barrel_blocked && (third.start.x + 7.9002).abs() < 1e-3 && third.range == third.barrel_dist);
        assert!((third.range - 11.9002).abs() < 1e-3);
    }

    #[test]
    fn an_animation_that_stops_is_cut_and_one_that_does_not_goes_round() {
        let mut c = Clock { before: 9.0, now: 9.0, length: 0.0, end: 0.0, speed: 2.0 };
        assert_eq!(c.begin(2000, true, [0.1, 0.5, 0.0]), 1000);
        assert_eq!((c.now, c.length, c.end), (0.0, 2.0, 1.0));
        assert!(!c.tick(0.5, true));
        assert!(c.tick(0.1, true));
        assert_eq!(c.begin(2000, false, [0.5; 3]), 2000);
        assert!(!c.tick(0.99, false));
        assert!(c.now < 0.0);
    }

    #[test]
    fn a_close_wall_counts_in_full() {
        assert_eq!([0.1, 1.0, 5.0].map(|range| near_wall(false, range, 0.5, 1.5, 1.0)), [1.0, 0.5, 0.0]);
        assert_eq!([-0.3, 2.0].map(|range| near_wall(true, range, 0.0, 0.0, 0.0)), [0.3, 0.0]);
    }

    #[test]
    fn the_hand_of_an_arm_reaches_its_target() {
        let at = |x, y| Matrix { c: Vec3::new(x, y, 0.0), ..Matrix::IDENTITY };
        let animated = [at(0.0, 0.0), at(0.3, -0.1), at(0.5, 0.0), at(0.6, 0.0)];
        let mut arm = Arm { enabled: true, ..Arm::NEW };
        let bind = [animated[1], animated[2], animated[3]];
        let target = at(0.2, 0.3);
        let mut reach =
            Reach { animated, target: Some(&target), bind: Some(&bind), hands: None, shoulder: None, tolerance: 0.0, tolerance_offset: 0.0 };
        let bones = arm.reach(&reach).unwrap();
        assert!(near(bones[3].c, target.c) && near(bones[0].c, Vec3::ZERO));
        assert!((bones[1].c.magnitude() - arm.lengths[0]).abs() < 1e-5);
        // Too far: as far as it can
        let far = at(0.0, 5.0);
        (reach.target, reach.bind) = (Some(&far), None);
        assert!(near(arm.reach(&reach).unwrap()[3].c, Vec3::new(0.0, arm.lengths[0] + arm.lengths[1], 0.0)));
    }

    #[test]
    fn a_layer_is_slow_at_both_ends() {
        let turned = Matrix { c: Vec3::new(1.0, 0.0, 0.0), ..Matrix::rotate_y(1.0) };
        assert!(near(layer(&turned, 0.0, 1.0).c, Vec3::ZERO));
        assert!(layer(&turned, 0.1, 1.0).c.x < 0.02);
        let whole = layer(&turned, 1.0, 1.0);
        assert!(near(whole.c, turned.c) && near(whole.k, turned.k));
    }

    #[test]
    fn a_script_holds_only_its_own_hand() {
        assert_eq!(parts(0, false, NO_PART, [false; 2]), 0x150f);
        assert_eq!(parts(0, false, 0, [false; 2]), 0x000f);
        assert_eq!(parts(0, false, 2, [false; 2]), 0);
        assert_eq!(parts(2, true, 0, [false, true]), 0x0500);
        assert_eq!([[1, 2], [0, 2], [0, 0]].map(|items| blocked_reason(items, 0)), [1, 4, 5]);
    }
}
