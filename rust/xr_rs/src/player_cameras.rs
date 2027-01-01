//! The player's cameras: first person, from behind, over the shoulder and fixed; where the head is while
//! standing, crouching, leaning, climbing and dying; free look; and what the mouse does to it all. Was
//! `src/xrGame/ActorCameras.cpp`, `CameraFirstEye.cpp`, `cameralook.cpp`,
//! `CActor::currentFOV`, `CActor::IR_OnMouseMove`, and `src/xrEngine/CameraBase.cpp`.
//!
//! Rust has what the player's view keeps ([`View`]), and `CActor` has names for it. The numbers of a camera
//! ([`Cam`]) are the first members of `CCameraBase`, which cars, guns on stands and scripts use as well.
//! Physics, rays, bones and enemies are asked.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_movement::{Movement, CLIMB};
use crate::area::{self, target};
use crate::math::scalar::{clamp, deg2rad, is_zero, min, similar};
use crate::math::{angle, crt, Matrix, Quat, Vec2, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_2, PI_MUL_2};
use core::ffi::{c_char, c_void, CStr};
use crate::object::Object;
use crate::weather_config::Section;
use std::sync::Mutex;

/// `CCameraBase::flRelativeLink`: the camera turns with its owner.
const RELATIVE: u32 = 1;

/// `CCameraBase` from `bClampYaw` to `f_aspect`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Cam {
    pub(crate) clamp_yaw: i32,
    pub(crate) clamp_pitch: i32,
    pub(crate) clamp_roll: i32,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) roll: f32,
    pub(crate) flags: u32,
    pub(crate) style: i32,
    pub(crate) lim_yaw: Vec2,
    pub(crate) lim_pitch: Vec2,
    pub(crate) lim_roll: Vec2,
    pub(crate) speed: Vec3,
    pub(crate) at: Vec3,
    pub(crate) dir: Vec3,
    pub(crate) up: Vec3,
    pub(crate) fov: f32,
    pub(crate) aspect: f32,
}

/// How far a camera is behind the player
#[derive(Default)]
pub struct Zoom {
    limits: Vec2,
    distance: f32,
    before: f32,
}

/// What a camera turns to by itself, and how fast
pub struct Aim {
    target: Vec3,
    /// Slowest and fastest
    yaw_speed: Vec2,
    pitch_speed: Vec2,
    dt: f32,
}

/// Brings an angle between the limits by whole turns.
fn wrap(angle: &mut f32, limits: Vec2) {
    while *angle < limits.x {
        *angle += PI_MUL_2;
    }
    while *angle > limits.y {
        *angle -= PI_MUL_2;
    }
}

fn limit(angle: f32, limits: Vec2) -> f32 {
    clamp(angle, limits.x, limits.y)
}

impl Cam {
    // ---- CameraBase.cpp ----

    /// The limits have just been read.
    fn loaded(&mut self, degrees: bool) {
        if degrees {
            for l in [&mut self.lim_yaw, &mut self.lim_pitch] {
                *l = Vec2::new(deg2rad(l.x), deg2rad(l.y));
            }
        }
        let some = |l: Vec2| l.x != 0.0 || l.y != 0.0;
        self.clamp_pitch = some(self.lim_pitch) as i32;
        self.clamp_yaw = some(self.lim_yaw) as i32;
        if self.clamp_pitch != 0 {
            self.pitch = (self.lim_pitch.x + self.lim_pitch.y) * 0.5;
        }
        if self.clamp_yaw != 0 {
            self.yaw = (self.lim_yaw.x + self.lim_yaw.y) * 0.5;
        }
    }

    // ---- where a camera looks ----

    fn look(&mut self, m: &Matrix) {
        self.dir = m.k;
        self.up = m.j;
    }

    fn turn_with(&mut self, owner: Option<&Matrix>) {
        if let Some(owner) = owner {
            self.dir = owner.transform_dir(self.dir);
            self.up = owner.transform_dir(self.up);
        }
    }

    fn own_axes(&self) -> Matrix {
        Matrix::from_hpb(-self.yaw, -self.pitch, -self.roll)
    }

    /// Yaw and pitch that look at the target
    fn way_to(&self, target: Vec3) -> (f32, f32) {
        let way = target.sub(self.at);
        let k = if way.square_magnitude() > f32::MIN_POSITIVE { way.normalize() } else { Vec3::new(0.0, 0.0, 1.0) };
        let (j, i) = k.orthonormal_basis();
        let xyz = Matrix { i, j, k, ..Matrix::IDENTITY }.xyzi();
        (xyz.y, xyz.x)
    }

    fn turn_to(&mut self, (yaw, pitch): (f32, f32), a: &Aim) {
        self.yaw = angle::inertion_var(self.yaw, yaw, a.yaw_speed.x, a.yaw_speed.y, PI, a.dt);
        self.pitch = angle::inertion_var(self.pitch, pitch, a.pitch_speed.x, a.pitch_speed.y, PI, a.dt);
    }

    /// `CCameraFirstEye::Update`. False if the camera has reached what it had to look at.
    fn first_eye(&mut self, point: Vec3, lean: Vec3, aim: Option<&Aim>, owner: Option<&Matrix>) -> bool {
        self.at = point;
        let mut on_the_way = false;
        if let Some(aim) = aim {
            let to = self.way_to(aim.target);
            on_the_way = !(similar(self.yaw, to.0, EPS) && similar(self.pitch, to.1, EPS));
            self.turn_to(to, aim);
        }
        let lean = Matrix::rotate_y(-lean.y).mul_43(&Matrix::rotate_x(lean.x)).mul_43(&Matrix::rotate_z(lean.z));
        let own = Matrix::from_quat(Quat::from_yaw_pitch_roll(self.roll, self.yaw, self.pitch)).transpose();
        self.look(&own.mul_43(&lean));
        self.turn_with(owner);
        on_the_way
    }

    /// `CCameraLook::Update`, without the distance
    fn from_behind(&mut self, point: Vec3, owner: Option<&Matrix>) {
        self.at = point;
        let m = self.own_axes();
        self.look(&m);
        self.turn_with(owner);
    }

    /// `CCameraLook2::Update`: `offset` from the player, turned with the yaw
    fn over_shoulder(&mut self, point: Vec3, offset: Vec3) {
        let m = self.own_axes();
        self.look(&m);
        let mut feet = Matrix::from_xyz(Vec3::new(0.0, -self.yaw, 0.0));
        feet.c = point;
        self.at = feet.transform_tiny(offset);
    }

    // ---- UpdateDistance ----

    /// The ray that looks for walls behind the player goes a bit further than the camera.
    fn ray(&self, z: &Zoom, near: f32) -> Ray {
        Ray { dir: self.dir.mul(-1.0), range: z.distance + near * BEHIND }
    }

    /// `found`: how far that ray went; `slide`: `psCamSlideInert`
    fn stay_before_wall(&mut self, z: &mut Zoom, point: Vec3, found: f32, slide: f32, near: f32) {
        let d = slide * z.before + (1.0 - slide) * (found - near * BEHIND);
        z.before = d;
        self.at = self.dir.mul(-d - near).add(point);
    }

    // ---- moves ----

    fn keep_limits(&mut self) {
        if self.clamp_yaw != 0 {
            self.yaw = limit(self.yaw, self.lim_yaw);
        }
        if self.clamp_pitch != 0 {
            self.pitch = limit(self.pitch, self.lim_pitch);
        }
    }

    fn wrap_pitch(&mut self) {
        if self.clamp_pitch != 0 {
            wrap(&mut self.pitch, self.lim_pitch);
        }
    }

    /// `Move`. Only the cameras that look from behind have a `zoom`, and their speeds are the other
    /// way round.
    fn turn(&mut self, m: &Move, zoom: Option<&mut Zoom>) {
        let step = |speed: f32| if m.by != 0.0 { m.by } else { speed * m.dt / m.factor };
        let (yaw_speed, pitch_speed) = if zoom.is_some() {
            (self.speed.y, self.speed.x)
        } else {
            self.wrap_pitch();
            (self.speed.x, self.speed.y)
        };
        match m.way {
            DOWN => self.pitch -= step(pitch_speed),
            UP => self.pitch += step(pitch_speed),
            LEFT => self.yaw -= step(yaw_speed),
            RIGHT => self.yaw += step(yaw_speed),
            _ => {}
        }
        self.keep_limits();
        if let Some(z) = zoom {
            let step = if m.by != 0.0 { m.by } else { self.speed.z * m.dt };
            match m.way {
                CLOSER => z.distance -= step,
                FURTHER => z.distance += step,
                _ => {}
            }
            z.distance = limit(z.distance, z.limits);
        }
    }

    /// `OnActivate`: goes on from the camera before.
    fn take_over(&mut self, old: Option<&Cam>, behind: bool) {
        if let Some(old) = old.filter(|old| (old.flags ^ self.flags) & RELATIVE == 0) {
            self.yaw = old.yaw;
            if behind {
                self.at = old.at;
            }
        }
        if behind {
            if self.yaw > PI_MUL_2 {
                self.yaw -= PI_MUL_2;
            }
            if self.yaw < -PI_MUL_2 {
                self.yaw += PI_MUL_2;
            }
        }
    }

    // ---- on a ladder ----

    fn hold_yaw(&mut self, middle: f32, limit: f32) {
        self.lim_yaw = Vec2::new(middle - limit, middle + limit);
        self.clamp_yaw = 1;
    }

    /// `cam_SetLadder`. `body`: where the body faces
    fn on_ladder(&mut self, body: Vec3, limit: f32) {
        let delta = angle::difference_signed(-body.h(), self.yaw);
        if -limit < delta && limit > delta {
            self.hold_yaw(self.yaw + delta, limit);
        }
    }

    /// `bClampYaw`: until then somebody on a ladder does not move.
    pub(crate) fn is_turned_to_ladder(&self) -> bool {
        self.clamp_yaw != 0
    }

    /// `camUpdateLadder`: turns to the ladder, and looks down when climbing down.
    fn climb(&mut self, body: Vec3, limit: f32, dt: f32, down: bool) {
        if self.clamp_yaw != 0 {
            return;
        }
        let part = min(dt * 10.0, 1.0);
        let delta = angle::difference_signed(-body.h(), self.yaw);
        if -0.05 < delta && 0.05 > delta {
            self.hold_yaw(self.yaw + delta, limit);
        } else {
            self.yaw += delta * part;
        }
        if down {
            let delta = angle::difference_signed(self.lim_pitch.y, self.pitch);
            if delta > 0.0 {
                self.pitch += delta * part;
            }
        }
    }

    // ---- free look ----

    fn has_usual_pitch(&self) -> bool {
        similar(self.lim_pitch.x, -USUAL_PITCH, EPS_L) && similar(self.lim_pitch.y, USUAL_PITCH, EPS_L)
    }

    /// `camUpdateFreelook`: into free look and out of it
    fn free_look(&mut self, f: &mut FreeLook, torso_yaw: f32, limit: Vec2, dt: f32) {
        match f.state {
            ENABLING => {
                if self.clamp_yaw == 0 {
                    f.torso_yaw = -torso_yaw;
                    self.hold_yaw(self.yaw, limit.x);
                }
                if self.has_usual_pitch() {
                    self.free_pitch(f, limit.y, dt);
                }
            }
            DISABLING => {
                let part = min(dt * 10.0, 1.0);
                if self.clamp_yaw != 0 {
                    let delta = angle::difference_signed(f.torso_yaw, self.yaw);
                    if delta.abs() < 0.05 {
                        self.lim_yaw = Vec2::new(0.0, 0.0);
                        self.clamp_yaw = 0;
                    } else {
                        self.yaw += delta * part;
                    }
                }
                if !self.has_usual_pitch() {
                    let delta = angle::difference_signed(0.0, self.pitch);
                    if delta.abs() < 0.05 {
                        self.lim_pitch = Vec2::new(-USUAL_PITCH, USUAL_PITCH);
                    } else {
                        self.pitch += delta * part;
                    }
                }
                if self.clamp_yaw == 0 && self.has_usual_pitch() {
                    f.state = DISABLED;
                }
            }
            _ => {}
        }
    }

    /// Brings the pitch into the narrower limits of free look. It is on once they hold.
    fn free_pitch(&mut self, f: &mut FreeLook, limit: f32, dt: f32) {
        if self.pitch.abs() > USUAL_PITCH {
            // Right after loading a saved game
            wrap(&mut self.pitch, self.lim_pitch);
        }
        let part = min(dt * 10.0, 0.5);
        if self.pitch < -limit {
            let diff = angle::difference(self.pitch, -limit + 0.05);
            if (diff as f64) < 0.025 {
                self.pitch = -limit + 0.005;
            } else {
                self.pitch += diff * part;
            }
            self.pitch = clamp(self.pitch, self.lim_pitch.x, -limit);
        } else if self.pitch > limit {
            let diff = angle::difference(self.pitch, limit - 0.05);
            if (diff as f64) < 0.025 {
                self.pitch = limit - 0.005;
            } else {
                self.pitch -= diff * part;
            }
            self.pitch = clamp(self.pitch, limit, self.lim_pitch.y);
        } else {
            self.lim_pitch = Vec2::new(-limit, limit);
            f.state = ENABLED;
        }
    }
}

const BEHIND: f32 = 6.0;

/// `XrRsRay`
#[repr(C)]
pub struct Ray {
    dir: Vec3,
    range: f32,
}

const DOWN: i32 = 3;
const UP: i32 = 2;
const LEFT: i32 = 0;
const RIGHT: i32 = 1;
const CLOSER: i32 = 17;
const FURTHER: i32 = 18;

/// `way`: an action of the keys. `by` is how far, or 0 for the speed of the camera
pub struct Move {
    way: i32,
    by: f32,
    factor: f32,
    dt: f32,
}

const USUAL_PITCH: f32 = 1.5;

// `EFreelookStates`
pub(crate) const DISABLED: u8 = 0;
const ENABLED: u8 = 1;
const ENABLING: u8 = 2;
const DISABLING: u8 = 3;

/// Looking around while the body and the weapon stay as they are
#[repr(C)]
#[derive(Debug, Default)]
pub struct FreeLook {
    state: u8,
    /// Where the player looked before
    torso_yaw: f32,
    /// How much of the turning of the view is free look. Who draws the hands sets it.
    share: f32,
}

/// Where a fixed camera turns to, and where it is
#[derive(Default)]
pub struct Turning {
    end: Quat,
    now: Quat,
}

impl Turning {
    fn start(&mut self, c: &mut Cam) {
        self.now = Quat::from_yaw_pitch_roll(-c.pitch, -c.yaw, -c.roll);
        let before = Matrix::from_xyz(Vec3::new(-c.pitch, -c.yaw, -c.roll));
        let end = before.mul(&Matrix::rotate_x(PI_DIV_2));
        let to = end.xyz();
        self.end = Quat::from_matrix(&end).unwrap_or(self.end);
        (c.pitch, c.yaw, c.roll) = (-to.x, -to.y, -to.z);
    }
    /// The whole way takes about a second.
    fn update(&mut self, c: &mut Cam, point: Vec3, dt: f32) {
        self.now = self.now.slerp(self.end, dt);
        c.at = point;
        c.look(&Matrix::from_quat(self.now));
    }
    fn set(&mut self, yaw: f32, pitch: f32, roll: f32) {
        let m = Matrix::from_xyz(Vec3::new(-pitch, -yaw, -roll));
        self.now = Quat::from_matrix(&m).unwrap_or(self.now);
        self.end = self.now;
    }
}

// ---- the height of the head ----

const LEGS_TOLERANCE: f32 = 0.2;
const LEGS_SPEED: f32 = 0.01;
const HEIGHT_SPEED: f32 = 4.0;

/// The height of the camera, less than 0 if it has none yet, and how far legs on uneven ground move it
#[repr(C)]
#[derive(Debug, Default)]
pub struct Height {
    now: f32,
    legs: f32,
}

impl Height {
    /// `legs`: the shift that the legs want, if they may
    fn update(&mut self, wanted: f32, legs: Option<f32>, dt: f32) {
        self.legs = legs.map_or(0.0, |shift| {
            let mut keep = 1.0;
            if (shift - self.legs).abs() > LEGS_TOLERANCE {
                keep = 1.0 - LEGS_SPEED * dt / 0.01;
            }
            if shift.abs() < LEGS_TOLERANCE / 2.0 {
                keep = 1.0 - LEGS_SPEED * 1.0 / 0.01 * dt;
            }
            let keep = clamp(keep, 0.0, 1.0);
            keep * self.legs + shift * (1.0 - keep)
        });
        if self.now < 0.0 {
            self.now = wanted;
        }
        if self.now != wanted {
            self.now = (self.now * (1.0 - HEIGHT_SPEED * dt)) + (wanted * HEIGHT_SPEED * dt);
        }
    }
}

/// `calc_point`: the head goes round half its height when leaning
fn leaning(radius: f32, depth: f32, alpha: f32) -> Vec3 {
    Vec3::new(radius * crt::sinf(alpha), radius + radius * crt::cosf(alpha), depth)
}

fn lean_roll(alpha: f32) -> f32 {
    PI_DIV_2 - ((PI + alpha) / 2.0)
}

/// Looks for the angle up to which the player can lean, a thousandth of a half turn at a time. The physics
/// is asked about each box.
struct Lean {
    box_at: Matrix,
    half: Vec3,
    feet: Matrix,
    radius: f32,
    depth: f32,
    wanted: f32,
    tried: f32,
    next: f32,
    step: f32,
}

pub(crate) struct LeanFrom {
    feet: Matrix,
    /// Yaw, pitch and roll
    torso: Vec3,
    wanted_roll: f32,
    height: f32,
    near: f32,
    fov: f32,
    aspect: f32,
}

impl LeanFrom {
    /// How far the head goes
    pub(crate) fn length(&self) -> f32 {
        self.height * 0.5 * (self.wanted_roll / 2.0).abs()
    }
    /// Where it is after so much of it, from 0 to 1
    pub(crate) fn head_at(&self, share: f32) -> Vec3 {
        self.feet.transform_tiny(leaning(self.height * 0.5, 0.0, self.wanted_roll / 2.0 * share))
    }
    /// `get_box_mat`: how the head is turned at the end
    pub(crate) fn turn(&self) -> Matrix {
        Matrix::from_xyz(Vec3::new(-self.torso.y, self.torso.x, -lean_roll(self.wanted_roll / 2.0)))
    }
}

impl Lean {
    /// Starts with the whole angle.
    fn new(f: &LeanFrom) -> Lean {
        let w = 2.0 * f.near * crt::tanf(deg2rad(f.fov) / 2.0);
        let h = w * f.aspect;
        let alpha = f.wanted_roll / 2.0;
        let mut step = PI / 1000.0;
        if !is_zero(f.torso.z, EPS_S) {
            step *= f.torso.z / f.torso.z.abs();
        }
        let mut lean = Lean {
            box_at: f.turn(),
            half: Vec3::new(w / 2.0, h / 2.0, f.near / 2.0),
            feet: f.feet,
            radius: f.height * 0.5,
            depth: f.near / 2.0,
            wanted: alpha,
            tried: alpha,
            next: 0.0,
            step,
        };
        lean.place(alpha);
        lean
    }
    fn place(&mut self, alpha: f32) {
        self.tried = alpha;
        self.box_at.c = self.feet.transform_tiny(leaning(self.radius, self.depth, alpha));
    }
    /// The box of the next angle. False if the whole angle is possible after all.
    fn next(&mut self) -> bool {
        let more = self.next.abs() < self.wanted.abs();
        if more {
            self.place(self.next);
            self.next += self.step;
        }
        more
    }
}

/// Where the head is, and how a lean turns it. `feet_y` is the height of the feet, which goes up stairs smoothly.
fn head(feet: &Matrix, feet_y: &mut f32, height: f32, roll: f32, on_ground: bool, dt: f32) -> (Vec3, Vec3) {
    let mut point = Vec3::new(0.0, height, 0.0);
    let mut turn = Vec3::ZERO;
    if !is_zero(roll, EPS_S) {
        let alpha = roll / 2.0;
        point = leaning(height * 0.5, 0.0, alpha);
        turn.z = lean_roll(alpha);
    }
    let y = feet.c.y;
    if on_ground && y - *feet_y > 0.0 {
        *feet_y += dt * 1.5;
        if *feet_y > y {
            *feet_y = y;
        }
        if y - *feet_y > 0.2 {
            *feet_y = y - 0.2;
        }
        point.y += *feet_y - y;
    } else {
        *feet_y = y;
    }
    (feet.transform_tiny(point), turn)
}

/// `offsetH` to `offsetZ`
#[repr(C)]
pub struct DeathOffsets {
    pub(crate) h: f32,
    pub(crate) p: f32,
    pub(crate) b: f32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) z: f32,
}

/// The camera in the eye of the dead player. Returns heading, pitch, bank and the place.
fn death(body: &Matrix, eye: &Matrix, head: &Matrix, o: &DeathOffsets) -> (Vec3, Vec3) {
    let at = body.mul_43(eye).c;
    let (h, p, b) = body.mul_43(head).hpb();
    let level = Vec3::from_hp(h + deg2rad(8.0) + deg2rad(o.h), p - deg2rad(20.0) + deg2rad(o.p));
    let mut hpb = Vec3::new(level.h(), level.p(), b + deg2rad(90.0) + deg2rad(o.b));
    if hpb.x < 0.0 {
        hpb.x += PI_MUL_2;
    }
    let (dir, up, right) = Vec3::from_hp(hpb.x, hpb.y).orthonormal_basis_normalized();
    let at = at.mad(dir, (-0.04 + o.z as f64) as f32).mad(up, o.y).mad(right, (-0.01 + o.x as f64) as f32);
    (hpb, at)
}

// ---- the update ----

/// `SActorView`: what the player's view keeps
#[repr(C)]
#[derive(Debug, Default)]
pub struct View {
    free: FreeLook,
    height: Height,
    /// Of the last update, for the stairs
    feet_y: f32,
    /// Where they looked at the last update
    dir: Vec3,
    /// How fast the view turns, which moves the hands and the weapon, and makes shots less exact
    speed: f32,
    yaw_speed: f32,
    pitch_speed: f32,
}

impl View {
    /// `EFreelookStates`
    pub(crate) fn free_look(&self) -> u8 {
        self.free.state
    }

    /// They look around, or begin to.
    pub(crate) fn looks_around(&self) -> bool {
        self.free.state == ENABLED || self.free.state == ENABLING
    }

    /// Where they looked before, and how much of the turning is free look
    pub(crate) fn free_look_from(&self) -> (f32, f32) {
        (self.free.torso_yaw, self.free.share)
    }

    /// The same as a place to write to, for who draws the hands
    pub(crate) fn free_look_share(&mut self) -> *mut f32 {
        &raw mut self.free.share
    }

    /// How fast they turn aside and up
    pub(crate) fn turn_speeds(&self) -> (f32, f32) {
        (self.yaw_speed, self.pitch_speed)
    }

    pub(crate) fn height(&self) -> f32 {
        self.height.now
    }

    /// How fast the view turns
    pub(crate) fn turn_speed(&self) -> f32 {
        self.speed
    }

    pub(crate) fn look_around(&mut self, begins: bool) {
        self.free.state = if begins { ENABLING } else { DISABLING };
    }
}

/// What the view of the last frame was. There is one of it, which outlives the player of a level.
struct Before {
    angles: Option<(f32, f32)>,
    left_free_look: bool,
    dead: bool,
}
static BEFORE: Mutex<Before> = Mutex::new(Before { angles: None, left_free_look: false, dead: false });

/// `XrRsLook`: what does not change during an update
#[repr(C)]
pub struct Look<'a> {
    /// Seconds since the last update of the player, and since the last frame
    pub(crate) dt: f32,
    pub(crate) frame_dt: f32,
    /// Of the picture
    pub(crate) near: f32,
    pub(crate) fov: f32,
    pub(crate) aspect: f32,
    /// How high the camera is to be
    pub(crate) height: f32,
    pub(crate) ladder_limit: f32,
    pub(crate) free_limits: Vec2,
    pub(crate) body: &'a Matrix,
    /// The shift that legs on uneven ground want, if they may
    pub(crate) legs: Option<&'a f32>,
    /// The bones of the dead player who sees out of their own eyes
    pub(crate) dead: Option<&'a Dead<'a>>,
    pub(crate) ladder: i32,
    pub(crate) first_person: bool,
    /// Free look and ladders do not turn the camera that is free by itself.
    pub(crate) can_turn: bool,
    pub(crate) can_lean: bool,
    pub(crate) on_ground: bool,
}

// `XrRsLook::ladder`
pub(crate) const NO_LADDER: i32 = 0;
pub(crate) const CLIMBING_DOWN: i32 = 2;

/// `XrRsDead`
#[repr(C)]
pub struct Dead<'a> {
    pub(crate) eye: &'a Matrix,
    pub(crate) head: &'a Matrix,
    pub(crate) offsets: DeathOffsets,
    pub(crate) near: f32,
}

/// `XrRsLookCalls`
#[repr(C)]
pub struct Calls {
    /// The recoil of the weapon turns the camera.
    pub(crate) recoil: unsafe extern "C-unwind" fn(*mut c_void),
    /// Does this box touch anything?
    pub(crate) touches: unsafe extern "C-unwind" fn(*mut c_void, half: &Vec3, at: &Matrix) -> bool,
    /// How much of a lean is possible, from 0 to 1. None: that is found out with `touches`.
    pub(crate) leans: unsafe fn(*mut c_void, &LeanFrom) -> Option<f32>,
    /// The cameras go to the head. `above`: the point above the feet at its height
    pub(crate) place: unsafe extern "C-unwind" fn(*mut c_void, point: &Vec3, turn: &Vec3, above: &Vec3),
    /// The camera of the dead goes there. `first`: they have just died.
    pub(crate) dead: unsafe extern "C-unwind" fn(*mut c_void, hpb: &Vec3, at: &Vec3, first: bool),
    /// The effects of the player's camera go on.
    pub(crate) show: unsafe extern "C-unwind" fn(*mut c_void),
}

impl View {
    fn new() -> View {
        View { height: Height { now: -1.0, legs: 0.0 }, dir: Vec3::new(0.0, 0.0, 1.0), ..View::default() }
    }

    /// Free look and ladders, before the recoil. `yaw`: of the torso
    fn turn(&mut self, eye: &mut Cam, yaw: f32, climbs: bool, l: &Look) {
        if !l.can_turn {
            return;
        }
        if self.free.state != DISABLED {
            eye.free_look(&mut self.free, yaw, l.free_limits, l.dt);
        }
        if climbs {
            if self.free.state != DISABLED {
                self.free.state = DISABLING;
            }
            if l.ladder != NO_LADDER {
                eye.climb(l.body.k, l.ladder_limit, l.dt, l.ladder == CLIMBING_DOWN);
            }
        }
    }

    /// How fast the view has turned since the last frame. After free look the hands stay where they are.
    fn turned(&mut self, eye: &Cam, before: &mut Before, dt: f32) {
        let (yaw, pitch) = before.angles.unwrap_or((eye.yaw, eye.pitch));
        let speed = |then: f32, now: f32| {
            if before.left_free_look { 0.0 } else { (1.0 - self.free.share) * (angle::difference_signed(then, now) / dt) }
        };
        let speeds = (speed(yaw, eye.yaw), speed(pitch, eye.pitch));
        (self.yaw_speed, self.pitch_speed) = speeds;
        self.speed = self.dir.sub(eye.dir).magnitude() / dt;
        self.dir = eye.dir;
        before.angles = Some((eye.yaw, eye.pitch));
        before.left_free_look = self.free.state == DISABLING;
    }
}

/// `CActor::cam_Lookout`: how far they can lean of what they want
fn lean(from: LeanFrom, touches: impl Fn(&Vec3, &Matrix) -> bool) -> f32 {
    let mut lean = Lean::new(&from);
    if touches(&lean.half, &lean.box_at) {
        while lean.next() {
            if touches(&lean.half, &lean.box_at) {
                return lean.tried;
            }
        }
    }
    lean.wanted
}

/// `CActor::cam_Update`. `torso`: yaw, pitch and roll. Returns where the picture begins.
///
/// # Safety
/// Nobody else uses what the first four point to, but for `calls`.
unsafe fn update(view: *mut View, eye: *mut Cam, movement: *mut Movement, torso: *mut Vec3, l: &Look, calls: &Calls, ctx: *mut c_void) -> f32 {
    // SAFETY: no reference is kept over a call.
    unsafe {
        (*view).turn(&mut *eye, (*torso).x, (*movement).state() & CLIMB != 0, l);
        (calls.recoil)(ctx);

        let height = &mut (*view).height;
        height.update(l.height, l.legs.copied(), l.dt);
        let height = height.now + height.legs;
        let mut feet = Matrix::from_xyz(Vec3::new(0.0, (*torso).x, 0.0));
        feet.c = l.body.c;
        if l.can_lean {
            let wanted_roll = (*movement).roll;
            let roll = if is_zero(wanted_roll, EPS_S) {
                0.0
            } else {
                let from = LeanFrom { feet, torso: *torso, wanted_roll, height, near: l.near, fov: l.fov, aspect: l.aspect };
                match (calls.leans)(ctx, &from) {
                    Some(share) => from.wanted_roll * share,
                    None => lean(from, |half, at| (calls.touches)(ctx, half, at)) * 2.0,
                }
            };
            (*torso).z = roll;
            (*movement).roll = roll;
        }
        let (point, turn) = head(&feet, &mut (*view).feet_y, height, (*torso).z, l.on_ground, l.dt);
        let above = feet.transform_tiny(Vec3::new(0.0, height + ((*view).feet_y - feet.c.y), 0.0));
        (calls.place)(ctx, &point, &turn, &above);

        let mut near = l.near;
        let mut before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
        if l.first_person {
            let first = !core::mem::replace(&mut before.dead, l.dead.is_some());
            if let Some(d) = l.dead {
                let (hpb, at) = death(l.body, d.eye, d.head, &d.offsets);
                near = death_near(l.near, d.near);
                (calls.dead)(ctx, &hpb, &at, first);
            }
        }
        (calls.show)(ctx);
        (*view).turned(&*eye, &mut before, l.frame_dt);
        near
    }
}

fn death_near(near: f32, offset: f32) -> f32 {
    (near as f64 - 0.08 + offset as f64) as f32
}

/// `XrRsHeld`: a weapon or something that is thrown
#[repr(C)]
pub struct Held {
    pub(crate) weapon: bool,
    pub(crate) zoomed: bool,
    pub(crate) state: u32,
}

// The states of `CHudItem` and `CWeapon`
const LAST_BASE_STATE: u32 = 4;
const FIRE: u32 = 5;
const FIRE_2: u32 = 6;
const RELOAD: u32 = 7;
const SWITCH: u32 = 9;
const SWITCH_MODE: u32 = 10;

/// `CActor::CanUseFreelook`, by what is in the hands
fn hands_let_look(held: Option<&Held>, while_reloading: bool) -> bool {
    match held {
        None => true,
        Some(h) if !h.weapon => h.state <= LAST_BASE_STATE,
        Some(h) if h.zoomed => false,
        Some(h) => match h.state {
            FIRE | FIRE_2 | SWITCH | SWITCH_MODE => false,
            RELOAD => while_reloading,
            _ => true,
        },
    }
}

/// `CCameraLook2::Update`: which of `count` enemies is the nearest. `distance`: less than 0 for who does not count
fn nearest(count: u32, distance: impl Fn(u32) -> f32) -> Option<u32> {
    let mut found: Option<(u32, f32)> = None;
    for i in 0..count {
        let d = distance(i);
        if d < 0.0 {
            continue;
        }
        if found.is_none_or(|(_, nearest)| d < nearest) {
            found = Some((i, d));
        }
    }
    found.map(|(i, _)| i)
}

/// `CActor::currentFOV` for a weapon at the eye: `zoom` is that of its scope, 0 without one.
fn aiming_fov(fov: f32, zoom: f32, ironsights: f32) -> f32 {
    if zoom == 0.0 {
        let half = 0.5 * PI as f64 / 180.0;
        (((fov as f64 * half).tan() / ironsights as f64).atan() / half) as f32
    } else {
        zoom * 0.75
    }
}

/// `XrRsMouse`
#[repr(C)]
pub struct Mouse {
    pub(crate) fov: f32,
    pub(crate) usual_fov: f32,
    pub(crate) sens: f32,
    pub(crate) sens_multiple: f32,
    pub(crate) sens_scale: f32,
    pub(crate) look_factor: f32,
    pub(crate) vertical: f32,
    pub(crate) inverted: bool,
}

/// How far the mouse turns the camera to the right and upwards
fn mouse(m: &Mouse, dx: i32, dy: i32) -> (f32, f32) {
    let scale = (m.fov / m.usual_fov) * (m.sens * m.sens_multiple) * m.sens_scale / 50.0 / m.look_factor;
    let sign = if m.inverted { -1.0 } else { 1.0 };
    (dx as f32 * scale, sign * dy as f32 * scale * m.vertical * 3.0 / 4.0)
}

// ---- C interface: xr_rs_player_cameras.h, src/xrEngine/CameraBase.h ----

const _: () = assert!(size_of::<View>() == 48);

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_view_begin(view: &mut std::mem::MaybeUninit<View>) {
    view.write(View::new());
}

/// # Safety
/// `view`, `eye`, `movement` and `torso` belong to the same player.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_cams_update(
    view: *mut View,
    eye: *mut Cam,
    movement: *mut Movement,
    torso: *mut Vec3,
    look: &Look,
    calls: &Calls,
    ctx: *mut c_void,
) -> f32 {
    // SAFETY: as above
    unsafe { update(view, eye, movement, torso, look, calls, ctx) }
}

// ---- the cameras of C++ ----

/// `ECameraStyle`
const FIRST_EYE: i32 = 1;
const FROM_BEHIND: i32 = 2;
const OVER_SHOULDER: i32 = 3;
const FIXED: i32 = 4;

/// What a camera has besides the numbers that everybody reads
#[derive(Default)]
pub struct Camera {
    zoom: Zoom,
    turning: Turning,
    /// What scripts make the eyes look at
    target: Option<Vec3>,
    // over the shoulder: where it is, how fast it turns to an enemy, and to whom while the key is held
    offset: Vec3,
    yaw_speed: Vec2,
    pitch_speed: Vec2,
    enemy: Option<Object>,
}

/// `XrRsCameraNow`
#[repr(C)]
pub struct Now {
    owner: Object,
    point: Vec3,
    lean: Vec3,
    dt: f32,
    /// `psCamSlideInert`
    slide: f32,
    near: f32,
    /// How many creatures the player knows, if the key that aims by itself is held. Or else less than 0
    known: unsafe extern "C-unwind" fn() -> i32,
    /// One of them. The distance is less than 0 if it is not a living one that is seen now.
    creature: unsafe extern "C-unwind" fn(u32, *mut f32) -> Option<Object>,
}
const _: () = assert!(size_of::<Now>() == 64);

/// `CCameraBase`
#[repr(C)]
pub struct Eye {
    owner: Object,
    kept: *mut Camera,
    cam: Cam,
    tag: i32,
}
const _: () = assert!(size_of::<Eye>() == 136);

impl Eye {
    pub(crate) const FIRST: i32 = FIRST_EYE;
    pub(crate) const BEHIND: i32 = FROM_BEHIND;
    pub(crate) const OVER_SHOULDER: i32 = OVER_SHOULDER;
    pub(crate) const FIXED: i32 = FIXED;

    /// One with what `section` says
    pub(crate) unsafe fn new(owner: Object, style: i32, section: &CStr) -> Eye {
        let mut eye = Eye {
            owner,
            kept: xr_rs_camera_new(),
            cam: Cam {
                clamp_yaw: 0,
                clamp_pitch: 0,
                clamp_roll: 0,
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                flags: 0,
                style,
                lim_yaw: Vec2::default(),
                lim_pitch: Vec2::default(),
                lim_roll: Vec2::default(),
                speed: Vec3::ZERO,
                at: Vec3::ZERO,
                dir: Vec3::new(0.0, 0.0, 1.0),
                up: Vec3::new(0.0, 1.0, 0.0),
                fov: 90.0,
                aspect: 1.0,
            },
            tag: 0,
        };
        xr_rs_camera_read(&mut *eye.kept, &mut eye.cam, section.as_ptr());
        eye
    }

    pub(crate) fn numbers(&mut self) -> &mut Cam {
        &mut self.cam
    }

    /// `Set`
    pub(crate) fn is_set(&mut self, yaw: f32, pitch: f32, roll: f32) {
        xr_rs_camera_set(unsafe { &mut *self.kept }, &mut self.cam, yaw, pitch, roll);
    }
    /// `LookAtPoint`: at nothing any more, if it is None
    pub(crate) fn stares(&mut self, at: Option<Vec3>) {
        unsafe { (*self.kept).target = at };
    }

    /// `OnActivate`
    pub(crate) fn begins(&mut self, old: &Cam) {
        // SAFETY: it has it as long as it is there. The same goes for the ones below.
        xr_rs_camera_begin(unsafe { &mut *self.kept }, &mut self.cam, Some(old));
    }

    pub(crate) fn turns_to(&mut self, yaw: f32, pitch: f32, roll: f32) {
        xr_rs_camera_set(unsafe { &mut *self.kept }, &mut self.cam, yaw, pitch, roll);
    }

    /// `Move`: by a key or the mouse
    pub(crate) fn moves(&mut self, way: u32, by: f32, factor: f32, dt: f32) {
        xr_rs_camera_move(unsafe { &mut *self.kept }, &mut self.cam, way as i32, by, factor, dt);
    }

    /// `Update`
    pub(crate) unsafe fn goes_to(&mut self, point: Vec3, lean: Vec3, dt: f32, near: f32) {
        let now = Now {
            owner: self.owner,
            point,
            lean,
            dt,
            slide: crate::engine_settings::psCamSlideInert.get(),
            near,
            known: crate::player::known_creatures,
            creature: crate::player::known_creature,
        };
        xr_rs_camera_update(&mut *self.kept, &mut self.cam, &now);
    }
}

impl Drop for Eye {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { xr_rs_camera_delete(self.kept) }
    }
}

impl Camera {
    fn read(&mut self, c: &mut Cam, from: &Section) {
        c.speed = from.vec3(c"rot_speed");
        c.lim_yaw = from.vec2(c"lim_yaw");
        c.lim_pitch = from.vec2(c"lim_pitch");
        c.loaded(from.ask_text(c"lim_deg", false).is_some() && from.yes(c"lim_deg"));
        if c.style != FIRST_EYE {
            let limits = from.vec2(c"lim_zoom");
            self.zoom = Zoom { limits, distance: (limits.x + limits.y) * 0.5, before: 0.0 };
        }
        if c.style == OVER_SHOULDER {
            self.offset = from.vec3(c"offset");
            self.yaw_speed = from.vec2(c"autoaim_speed_y");
            self.pitch_speed = from.vec2(c"autoaim_speed_x");
        }
    }

    unsafe fn enemy(&self, now: &Now) -> Option<Object> {
        let count = (now.known)();
        if count < 0 {
            return None;
        }
        self.enemy.or_else(|| {
            let creature = |i| {
                let mut distance = -1.0;
                let creature = (now.creature)(i, &mut distance);
                (distance, creature)
            };
            nearest(count as u32, |i| creature(i).0).and_then(|i| creature(i).1)
        })
    }

    /// `UpdateDistance`
    fn stay_before_wall(&mut self, c: &mut Cam, now: &Now) {
        let ray = c.ray(&self.zoom, now.near);
        let found = area::pick(now.point, ray.dir, ray.range, target::OBJECT | target::STATIC, &[now.owner.address()]);
        c.stay_before_wall(&mut self.zoom, now.point, found.map_or(ray.range, |found| found.range), now.slide, now.near);
    }

    unsafe fn update(&mut self, c: &mut Cam, now: &Now) {
        let owner = (c.flags & RELATIVE != 0).then(|| now.owner.place());
        match c.style {
            FIRST_EYE => {
                let speed = Vec2::new(1.0, PI);
                let aim = self.target.map(|target| Aim { target, yaw_speed: speed, pitch_speed: speed, dt: now.dt });
                if !c.first_eye(now.point, now.lean, aim.as_ref(), owner.as_ref()) {
                    self.target = None;
                }
            }
            OVER_SHOULDER => {
                self.enemy = self.enemy(now);
                if let Some(enemy) = self.enemy {
                    let target = enemy.center().unwrap_or(enemy.position()).add(Vec3::new(0.0, 0.2, 0.0));
                    let aim = Aim { target, yaw_speed: self.yaw_speed, pitch_speed: self.pitch_speed, dt: now.dt };
                    c.turn_to(c.way_to(target), &aim);
                }
                c.over_shoulder(now.point, self.offset);
            }
            FIXED => {
                self.turning.update(c, now.point, now.dt);
                self.stay_before_wall(c, now);
            }
            _ => {
                c.from_behind(now.point, owner.as_ref());
                self.stay_before_wall(c, now);
            }
        }
    }
}

/// `CCameraBase`: a camera of a car, a seat or a gun on a stand. C++ looks at it where it is.
#[repr(C)]
pub struct Eyes {
    owner: Object,
    own: *mut Camera,
    cam: Cam,
    /// Which one of the owner
    number: i32,
}
const _: () = assert!(core::mem::offset_of!(Eyes, cam) == 16 && core::mem::offset_of!(Eyes, number) == 128);

/// How a camera goes with its owner: the bits of [`Cam`]
pub(crate) const TURNS_ALONG: u32 = RELATIVE;
pub(crate) const STAYS_ON: u32 = 1 << 1;
pub(crate) const LOOKS_ALONG: u32 = 1 << 2;

impl Eyes {
    /// In first person, or from behind
    pub(crate) fn new(owner: Object, is_inside: bool, flags: u32, number: i32) -> Box<Eyes> {
        let zero = Vec2::new(0.0, 0.0);
        let cam = Cam {
            clamp_yaw: 0,
            clamp_pitch: 0,
            clamp_roll: 0,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            flags,
            style: if is_inside { FIRST_EYE } else { FROM_BEHIND },
            lim_yaw: zero,
            lim_pitch: zero,
            lim_roll: zero,
            speed: Vec3::ZERO,
            at: Vec3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            fov: 90.0,
            aspect: 1.0,
        };
        Box::new(Eyes { owner, own: xr_rs_camera_new(), cam, number })
    }

    pub(crate) fn numbers(&self) -> &Cam {
        &self.cam
    }

    pub(crate) unsafe fn read(&mut self, section: &CStr) {
        // SAFETY: a text, and what it has of its own
        unsafe { xr_rs_camera_read(&mut *self.own, &mut self.cam, section.as_ptr()) }
    }

    /// Left and right, up and down
    pub(crate) fn turned(&self) -> Vec2 {
        Vec2::new(self.cam.yaw, self.cam.pitch)
    }
    pub(crate) fn turn_to(&mut self, turned: Vec2) {
        (self.cam.yaw, self.cam.pitch) = (turned.x, turned.y);
    }
    pub(crate) fn place(&self) -> Vec3 {
        self.cam.at
    }
    pub(crate) fn dir(&self) -> Vec3 {
        self.cam.dir
    }
    pub(crate) fn fov(&self) -> f32 {
        self.cam.fov
    }

    /// `Move`: `way` is an action of the keys. 0: as fast as it turns by keys
    pub(crate) fn go(&mut self, way: i32, by: f32) {
        // SAFETY: its own, and the engine has the time
        let (own, dt) = unsafe { (&mut *self.own, (*crate::engine_device::data()).time.delta) };
        xr_rs_camera_move(own, &mut self.cam, way, by, 1.0, dt);
    }

    /// It looks from there now, and the level is seen through it.
    pub(crate) unsafe fn look(&mut self, from: Vec3, aside: Vec3, fov: f32) {
        unsafe extern "C-unwind" fn nobody() -> i32 {
            -1
        }
        unsafe extern "C-unwind" fn none(_: u32, _: *mut f32) -> Option<Object> {
            None
        }
        self.cam.fov = fov;
        // SAFETY: as above, and the owner has it
        unsafe {
            let data = &*crate::engine_device::data();
            let (dt, near, slide) = (data.time.delta, data.numbers.near, crate::engine_settings::psCamSlideInert.get());
            let now = Now { owner: self.owner, point: from, lean: aside, dt, slide, near, known: nobody, creature: none };
            xr_rs_camera_update(&mut *self.own, &mut self.cam, &now);
            if let Some(level) = crate::camera_lists::of_level() {
                self.show_to(level);
            }
        }
    }

    unsafe fn show_to(&self, all: &crate::camera_lists::Cameras) {
        let Cam { at, dir, up, fov, aspect, flags, .. } = self.cam;
        // SAFETY: the main thread has them.
        unsafe { all.see_through(at, dir, up, [fov, aspect], flags) }
    }

    /// The player sees through it. `nearest`: what is nearer is not seen. Below 0: as usual
    pub(crate) unsafe fn show(&self, nearest: f32) {
        let Some(player) = crate::camera_lists::of_player() else { return };
        // SAFETY: as above
        unsafe {
            self.show_to(player);
            player.show(if nearest < 0.0 { (*crate::engine_device::data()).numbers.near } else { nearest });
        }
    }
}

impl Drop for Eyes {
    fn drop(&mut self) {
        // SAFETY: its own
        unsafe { xr_rs_camera_delete(self.own) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_camera_new() -> *mut Camera {
    Box::into_raw(Box::default())
}

/// # Safety
/// It is of [`xr_rs_camera_new`], and is gone then.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_camera_delete(camera: *mut Camera) {
    // SAFETY: as above
    drop(unsafe { Box::from_raw(camera) })
}

/// # Safety
/// `section` is a text.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_camera_read(camera: &mut Camera, c: &mut Cam, section: *const c_char) {
    // SAFETY: as above, and the settings of the game stay.
    let (lines, section) = unsafe { ((*crate::engine_cpp::settings()).lines(), CStr::from_ptr(section)) };
    camera.read(c, &Section::new(&lines, section))
}

/// # Safety
/// The owner is there.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_camera_update(camera: &mut Camera, c: &mut Cam, now: &Now) {
    // SAFETY: as above
    unsafe { camera.update(c, now) }
}

/// `way`: an action of the keys
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_camera_move(camera: &mut Camera, c: &mut Cam, way: i32, by: f32, factor: f32, dt: f32) {
    let m = Move { way, by, factor, dt };
    match c.style {
        FIXED => {}
        FIRST_EYE => c.turn(&m, None),
        _ => c.turn(&m, Some(&mut camera.zoom)),
    }
}

/// `old`: the camera before
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_camera_begin(camera: &mut Camera, c: &mut Cam, old: Option<&Cam>) {
    c.take_over(old, c.style != FIRST_EYE);
    if c.style == FIXED {
        camera.turning.start(c);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_camera_set(camera: &mut Camera, c: &mut Cam, yaw: f32, pitch: f32, roll: f32) {
    (c.yaw, c.pitch, c.roll) = (yaw, pitch, roll);
    if c.style == FIXED {
        camera.turning.set(yaw, pitch, roll);
    }
}

/// `at`: null for nothing
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_camera_stare(camera: &mut Camera, at: Option<&Vec3>) {
    camera.target = at.copied();
}

/// `body`: where the player on the ladder faces, null when they leave it
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_ladder(c: &mut Cam, body: Option<&Vec3>, limit: f32) {
    match body {
        Some(body) => c.on_ladder(*body, limit),
        None => {
            c.lim_yaw = Vec2::new(0.0, 0.0);
            c.clamp_yaw = 0;
        }
    }
}

/// Before (`after` false) and after the recoil of a weapon moves the camera
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_recoil(c: &mut Cam, after: bool) {
    if after {
        c.keep_limits()
    } else {
        c.wrap_pitch()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_hands_let_look(held: Option<&Held>, while_reloading: bool) -> bool {
    hands_let_look(held, while_reloading)
}

/// The angle of the picture for the hands: the smaller one of what is in them
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_hands_fov(right: Option<&f32>, left: Option<&f32>, usual: f32) -> f32 {
    match (right, left) {
        (Some(right), Some(left)) => right.min(*left),
        (Some(one), None) | (None, Some(one)) => *one,
        (None, None) => usual,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_aiming_fov(fov: f32, zoom: f32, ironsights: f32) -> f32 {
    aiming_fov(fov, zoom, ironsights)
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_cams_mouse(m: &Mouse, dx: i32, dy: i32, right: &mut f32, up: &mut f32) {
    (*right, *up) = mouse(m, dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Cam {
        // SAFETY: numbers only
        let mut c: Cam = unsafe { std::mem::zeroed() };
        c.lim_pitch = Vec2::new(-USUAL_PITCH, USUAL_PITCH);
        c.clamp_pitch = 1;
        c.speed = Vec3::new(1.0, 2.0, 3.0);
        c
    }

    #[test]
    fn moves_stay_within_limits() {
        let mut c = cam();
        c.turn(&Move { way: UP, by: 9.0, factor: 1.0, dt: 0.1 }, None);
        assert_eq!(c.pitch, USUAL_PITCH);
        c.turn(&Move { way: RIGHT, by: 0.0, factor: 2.0, dt: 0.5 }, None);
        assert_eq!(c.yaw, 0.25);
        let mut z = Zoom { limits: Vec2::new(1.0, 4.0), distance: 2.0, before: 0.0 };
        c.turn(&Move { way: FURTHER, by: 0.0, factor: 1.0, dt: 0.5 }, Some(&mut z));
        assert_eq!(z.distance, 3.5);
        c.turn(&Move { way: FURTHER, by: 5.0, factor: 1.0, dt: 0.5 }, Some(&mut z));
        assert_eq!(z.distance, 4.0);
    }

    #[test]
    fn free_look_comes_and_goes() {
        let mut c = cam();
        c.pitch = 1.4;
        let mut f = FreeLook { state: ENABLING, torso_yaw: 9.0, share: 0.0 };
        for _ in 0..100 {
            c.free_look(&mut f, 0.0, Vec2::new(PI_DIV_2, 0.75), 0.02);
        }
        assert_eq!((f.state, c.lim_pitch.y, c.clamp_yaw), (ENABLED, 0.75, 1));
        c.yaw = 1.0;
        f.state = DISABLING;
        for _ in 0..100 {
            c.free_look(&mut f, 0.0, Vec2::new(PI_DIV_2, 0.75), 0.02);
        }
        assert_eq!((f.state, c.lim_pitch.y, c.clamp_yaw), (DISABLED, USUAL_PITCH, 0));
        assert!(c.yaw.abs() < 0.05 && c.pitch.abs() < 0.05);
    }

    #[test]
    fn who_has_turned_to_a_ladder_can_climb() {
        let ahead = Vec3::new(0.0, 0.0, 1.0);
        // Looks at it already
        let mut c = cam();
        c.yaw = 0.5;
        c.on_ladder(ahead, 1.0);
        assert!(c.is_turned_to_ladder());
        // Looks away, and is turned to it first
        let mut c = cam();
        c.yaw = 2.0;
        c.on_ladder(ahead, 1.0);
        assert!(!c.is_turned_to_ladder());
        for _ in 0..100 {
            c.climb(ahead, 1.0, 0.02, false);
        }
        assert!(c.is_turned_to_ladder() && c.yaw.abs() < 0.05);
        xr_rs_cams_ladder(&mut c, None, 1.0);
        assert!(!c.is_turned_to_ladder());
    }

    #[test]
    fn leaning_tries_up_to_the_whole_angle() {
        let mut lean = Lean::new(&LeanFrom {
            feet: Matrix::IDENTITY,
            torso: Vec3::new(0.0, 0.0, 0.3),
            wanted_roll: 0.5,
            height: 1.6,
            near: 0.2,
            fov: 60.0,
            aspect: 0.6,
        });
        assert_eq!(lean.tried, 0.25);
        let mut boxes = 0;
        while lean.next() {
            boxes += 1;
        }
        assert_eq!(boxes, 80);
        assert!(lean.tried < 0.25 && lean.box_at.c.x > 0.19);
    }

    #[test]
    fn stairs_are_smooth() {
        let mut feet_y = 0.0;
        let feet = Matrix::translate(Vec3::new(0.0, 0.1, 0.0));
        let (point, _) = head(&feet, &mut feet_y, 1.5, 0.0, true, 0.02);
        assert!((point.y - 1.53).abs() < 1e-5);
        let (point, _) = head(&feet, &mut feet_y, 1.5, 0.0, false, 0.02);
        assert!((point.y - 1.6).abs() < 1e-5);
    }

    #[test]
    fn the_nearest_enemy() {
        let distances = [-1.0, 5.0, 2.0, 2.0, 9.0];
        assert_eq!(nearest(5, |i| distances[i as usize]), Some(2));
        assert_eq!(nearest(1, |i| distances[i as usize]), None);
    }
}
