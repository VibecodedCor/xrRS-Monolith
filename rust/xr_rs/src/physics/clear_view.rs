//! Two more ways to keep the camera of the player out of walls, which `g_actor_camera_collision_mode` turns on instead of the usual one in
//! `camera.rs`: `ActorCameraCollisionPushOut.cpp`, `ActorCameraCollisionAnchoredSweep.cpp` and what both share.
//!
//! * [`PUSHED`]: a box that is just what lies between the eye and the picture is pushed out of walls.
//! * [`SWEPT`]: the eye belongs above the feet, where the player always fits. Only a lean takes it away from there. A ball goes from there
//!   to where the eye wants to be, and stops at the first wall.
//!
//! Neither minds people, what can be taken, and things that weigh little.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::contacts::{material, Material, Meeting};
use super::geometry::{xr_rs_ph_geom_put, xr_rs_ph_geom_set_size, xr_rs_ph_geoms_at, GameShape};
use super::holders::{holders, Holder};
use super::islands;
use super::kinds::{figure_of, object_of};
use super::making::{build_simple, destroy_physics_shell};
use super::objects::{flag, xr_rs_ph_object_collide, xr_rs_ph_object_reinit, xr_rs_ph_object_step};
use super::ode::bodies::attach;
use super::ode::joints::dJointCreateContactSpecial;
use super::ode::mass;
use super::ode::shapes::dGeomGetBody;
use super::owned::{form_of, OwnPart, OwnShell};
use super::parts::{history, xr_rs_ph_part_put, xr_rs_ph_part_set_center, xr_rs_ph_part_set_pose};
use super::shapes::{data_of, Callback};
use super::shells::{
    xr_rs_ph_shell_belong_to, xr_rs_ph_shell_disable, xr_rs_ph_shell_mass, xr_rs_ph_shell_object_contact, xr_rs_ph_shell_set,
    xr_rs_ph_shell_set_callback_data, xr_rs_ph_shell_set_contact, xr_rs_ph_shell_set_mass, xr_rs_ph_shell_set_masses,
    xr_rs_ph_shell_set_speed, xr_rs_ph_shell_start_moving, Setting,
};
use super::world::world;
use crate::collide_form::kind;
use crate::game_settings::{
    g_cam_anchored_sweep_margin, g_cam_anchored_sweep_min_mass, g_cam_anchored_sweep_recover_speed, g_cam_pushout_margin,
    g_cam_pushout_min_mass, g_cam_pushout_recover_speed,
};
use crate::math::crt::tanf;
use crate::math::scalar::deg2rad;
use crate::math::{Matrix, Quat, Sphere, Vec3, EPS, EPS_L};
use crate::object::{Kind, Object};
use core::ffi::c_void;
use core::ptr::{null, null_mut};

// `EActorCameraCollisionMode`, but for the usual one, which is 0
pub(crate) const PUSHED: i32 = 1;
pub(crate) const SWEPT: i32 = 2;

/// What is seen of the world, and when
#[derive(Clone, Copy)]
pub(crate) struct Picture {
    /// How far away what is drawn begins
    pub near: f32,
    /// In degrees, without a scope: else what keeps the eye from walls would shrink while aiming
    pub fov: f32,
    /// Height by width
    pub aspect: f32,
    pub frame: u32,
    /// Seconds since the last one
    pub dt: f32,
}

impl Picture {
    /// `camera_near_plane_half_extents`: half of its width and height, so far away
    fn half(&self, far: f32) -> (f32, f32) {
        let height = far * tanf(deg2rad(self.fov) * 0.5);
        (height / if self.aspect < EPS { 1.0 } else { self.aspect }, height)
    }

    /// `anchored_sweep_camera_radius`: of a ball around the eye that has the corners of the picture in it, but that fits into the player.
    /// `sides`: of the box in which they walk
    fn ball(&self, sides: Vec3) -> f32 {
        let (width, height) = self.half(1.0);
        let corner = (1.0 + height * height + width * width).sqrt();
        let most = (sides.x.min(sides.z) * 0.5 - 0.02).max(0.05);
        (self.near * corner + g_cam_anchored_sweep_margin.get()).min(most)
    }

    /// `near_plane_box`: half of its size, and where it is
    fn room(&self, eye: Vec3, turn: &Matrix) -> (Vec3, Matrix) {
        let margin = g_cam_pushout_margin.get();
        let (width, height) = self.half(self.near);
        let half = Vec3::new(width + margin, height + margin, self.near * 0.5 + margin);
        (half, Matrix { i: turn.i, j: turn.j, k: turn.k, c: eye.mad(turn.k, self.near * 0.5), ..Matrix::IDENTITY })
    }
}

/// `camera_sweep`: how far one gets on a way of this length, from 0 to 1. The beginning is free. It is tried at every `step`, and then nearer
/// and nearer to the wall.
fn sweep(length: f32, step: f32, mut is_blocked: impl FnMut(f32) -> bool) -> f32 {
    const LEAST_STEP: f32 = 0.02;
    const MOST_TRIES: i32 = 32;
    const HALVINGS: usize = 7;
    if length < EPS_L {
        return 1.0;
    }
    let tries = ((length / step.max(LEAST_STEP)).ceil() as i32).clamp(1, MOST_TRIES);
    let at = |i: i32| i as f32 / tries as f32;
    let Some(first) = (1..=tries).find(|&i| is_blocked(at(i))) else { return 1.0 };
    let (mut free, mut blocked) = (at(first - 1), at(first));
    for _ in 0..HALVINGS {
        let middle = 0.5 * (free + blocked);
        if is_blocked(middle) {
            blocked = middle;
        } else {
            free = middle;
        }
    }
    free
}

// ---- what the camera is in the world ----

/// `camera_contact_ignored`
unsafe fn lets_pass(is_first: bool, c: &Meeting, materials: [*mut c_void; 2], least_mass: f32) -> bool {
    let (own, other) = if is_first { (0, 1) } else { (1, 0) };
    if materials[other].cast::<Material>().as_ref().is_some_and(|it| it.is(material::PASSABLE)) {
        return true;
    }
    let Some(data) = data_of(c.geom.shapes[other]).as_ref() else { return false }; // the level
    if !figure_of(data.object).is_null() {
        return true;
    }
    let holder = data.others[0].cast::<Holder>();
    let Some(thing) = Object::of_holder(holder.cast()) else { return false };
    if holder == (*data_of(c.geom.shapes[own])).others[0].cast() || thing.is(Kind::InventoryItem) {
        return true;
    }
    (holders().shell)(holder).as_ref().is_some_and(|shell| xr_rs_ph_shell_mass(shell) < least_mass)
}

/// `probe_contact_callback`
unsafe extern "C-unwind" fn ball_meets(collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    /// Less than this only touches.
    const TOUCHES: f32 = 0.002;
    if !core::mem::replace(&mut *collides, false) || lets_pass(is_first, &*c, [first, second], g_cam_anchored_sweep_min_mass.get()) {
        return;
    }
    if (*c).geom.depth > TOUCHES {
        (*world()).camera.found = true;
    }
}

/// `pushout_collide_callback`
unsafe extern "C-unwind" fn box_meets(collides: *mut bool, is_first: bool, c: *mut Meeting, first: *mut c_void, second: *mut c_void) {
    const SOFT: f32 = 0.01;
    if !core::mem::replace(&mut *collides, false) || lets_pass(is_first, &*c, [first, second], g_cam_pushout_min_mass.get()) {
        return;
    }
    let w = world();
    if (*c).geom.depth > g_cam_pushout_margin.get() * 0.5 {
        (*w).camera.found = true;
    }
    if !(*w).camera.push {
        return;
    }
    (*c).soft_cfm = SOFT;
    (*c).friction = 0.0;
    let own = usize::from(!is_first);
    let shape = (*c).geom.shapes[own];
    let joint = dJointCreateContactSpecial(null_mut(), (*w).contacts, c.cast()).cast();
    let object = object_of((*data_of(shape)).callback_data.cast());
    islands::connect_joint(islands::active(&raw mut (*object).island), joint);
    let mut bodies = [null_mut(); 2];
    bodies[own] = dGeomGetBody(shape);
    attach(joint, bodies[0], bodies[1]);
}

/// What stands for the camera. Null: not made yet
struct Body(*mut OwnShell);

impl Body {
    /// `create_probe_shell`: a ball that is only put somewhere to ask what is there
    unsafe fn ball(player: *mut Holder) -> *mut OwnShell {
        let me = OwnShell::new();
        let shell = &mut *me;
        let part = OwnPart::new();
        (*part).add(kind::SPHERE.into(), form_of(&Sphere { p: Vec3::ZERO, r: 0.2 }));
        shell.add(part);
        xr_rs_ph_shell_set_mass(&shell.shell, 1.0, false);
        xr_rs_ph_shell_belong_to(&shell.shell, player.cast());
        let pose = *(holders().pose)(player);
        xr_rs_ph_shell_start_moving(&mut shell.shell, &pose, &pose, true);
        Body::prepare(shell, ball_meets);
        me
    }

    /// `create_pushout_shell`
    unsafe fn cuboid(player: *mut Holder) -> *mut OwnShell {
        const MASS: f32 = 10.0;
        let me = build_simple(player, MASS, true);
        xr_rs_ph_shell_set_callback_data(&(*me).shell, me.cast());
        // Nothing turns it.
        let mut heavy = mass::sphere(1.0, 10_000_000.0);
        mass::adjust(&mut heavy, MASS);
        xr_rs_ph_shell_set_masses(&(*me).shell, &heavy, false);
        Body::prepare(&mut *me, box_meets);
        me
    }

    unsafe fn prepare(shell: &mut OwnShell, meets: Callback) {
        xr_rs_ph_shell_set(&shell.shell, Setting::Gravity, 0.0, 0.0);
        xr_rs_ph_shell_object_contact(&shell.shell, 0, Some(meets));
        xr_rs_ph_shell_set_contact(&shell.shell, None);
        xr_rs_ph_part_set_center(&mut shell.root().part, &Vec3::ZERO);
        xr_rs_ph_geom_put(Body::shape(shell), &Matrix::IDENTITY);
        shell.placed.collides(false);
        xr_rs_ph_shell_disable(&shell.shell);
    }

    unsafe fn shape(shell: &OwnShell) -> &mut GameShape {
        &mut *xr_rs_ph_geoms_at(&*shell.root().part.shapes, 0).cast::<GameShape>()
    }

    unsafe fn drop_of(&mut self, player: Option<*mut Holder>) {
        if self.0.as_ref().is_some_and(|shell| player.is_none_or(|who| shell.owner() == who)) {
            destroy_physics_shell(&mut self.0);
        }
    }

    /// It has this size for some questions. Meanwhile the player themselves are in nobody's way.
    unsafe fn takes(&mut self, player: *mut Holder, size: Vec3, make: unsafe fn(*mut Holder) -> *mut OwnShell) -> Probe {
        if self.0.as_ref().is_some_and(|shell| shell.owner() != player) {
            destroy_physics_shell(&mut self.0);
        }
        if self.0.is_null() {
            self.0 = make(player);
        }
        xr_rs_ph_geom_set_size(Body::shape(&*self.0), &size);
        (holders().collides)(player, false);
        Probe { shell: self.0, player }
    }
}

struct Probe {
    shell: *mut OwnShell,
    player: *mut Holder,
}

impl Drop for Probe {
    fn drop(&mut self) {
        // SAFETY: the player is there while their camera is moved.
        unsafe { (holders().collides)(self.player, true) }
    }
}

impl Probe {
    unsafe fn goes_to(&self, pose: &Matrix) {
        xr_rs_ph_part_set_pose(&mut (*self.shell).root().part, pose, history::WHERE_IT_IS);
        (*world()).camera.found = false;
        (*world()).camera.push = false;
        let object = (*self.shell).shell.object;
        (*object).set(flag::COLLIDES_NOT, false);
        xr_rs_ph_object_collide(object);
        xr_rs_ph_object_reinit(object);
    }

    unsafe fn rests(&self) {
        let shell = &(*self.shell).shell;
        (*shell.object).set(flag::COLLIDES_NOT, true);
        xr_rs_ph_shell_disable(shell);
    }

    /// `overlaps`
    unsafe fn is_stuck(&self, pose: &Matrix) -> bool {
        self.goes_to(pose);
        self.rests();
        (*world()).camera.found
    }

    /// `push_out`: how far it has to go to be free
    unsafe fn pushed_out(&self, pose: &Matrix) -> Vec3 {
        const STEPS: usize = 50;
        /// It hardly moves any more: it is wedged in.
        const STANDS: f32 = 0.0002;
        self.goes_to(pose);
        let w = world();
        let mut at = pose.c;
        if (*w).camera.found {
            (*w).camera.push = true;
            let shell = &(*self.shell).shell;
            let turn = Quat::from_matrix(pose).unwrap_or(Quat::new(0.0, 0.0, 0.0, 0.0));
            for _ in 0..STEPS {
                xr_rs_ph_shell_set_speed(shell, false, &Vec3::ZERO);
                xr_rs_ph_shell_set_speed(shell, true, &Vec3::ZERO);
                xr_rs_ph_part_put(&mut (*self.shell).root().part, null(), &turn);
                (*w).camera.found = false;
                xr_rs_ph_object_step(shell.object);
                let before = core::mem::replace(&mut at, (*self.shell).root().part.pose_now().c);
                if !(*w).camera.found || at.distance_to(before) < STANDS {
                    break;
                }
            }
            (*w).camera.push = false;
        }
        self.rests();
        at.sub(pose.c)
    }
}

// ---- from frame to frame ----

/// How far the push goes that brings the box out, and what it was found for
#[derive(Clone, Copy)]
struct Found {
    pose: Matrix,
    half: Vec3,
    push: Vec3,
    frame: u32,
}

/// Goes back slowly to where it is free.
struct Pushed {
    last: Option<(*mut Holder, u32)>,
    found: Option<Found>,
    push: Vec3,
}

struct Swept {
    last: Option<(*mut Holder, u32)>,
    /// How far from above the feet the eye may be now
    allowed: f32,
    wanted: f32,
}

/// Is it not the same player as in the frame before?
fn is_new(last: &mut Option<(*mut Holder, u32)>, player: *mut Holder, frame: u32) -> bool {
    !last.replace((player, frame)).is_some_and(|(who, when)| who == player && (when..=when.saturating_add(1)).contains(&frame))
}

/// How much of the way to where it wants to be something makes in a while
fn share(speed: f32, dt: f32) -> f32 {
    1.0 - (-speed * dt).exp()
}

impl Pushed {
    /// Out at once, but back slowly
    fn eases(&mut self, push: Vec3, is_new: bool, share: f32) {
        let needed = push.magnitude();
        if is_new || needed >= self.push.magnitude() {
            self.push = push;
            return;
        }
        self.push = self.push.lerp(push, share);
        // It must get out of what is there now, too.
        if needed > EPS_L {
            let way = push.div(needed);
            let has = self.push.dot(way);
            if has < needed {
                self.push = self.push.mad(way, needed - has);
            }
        }
    }

    unsafe fn place(&mut self, body: &mut Body, eye: Vec3, turn: &Matrix, picture: &Picture, player: *mut Holder) -> Vec3 {
        /// Doors move, too.
        const FRAMES: u32 = 10;
        const SAME: f32 = 0.0005;
        let (half, pose) = picture.room(eye, turn);
        let is_new = is_new(&mut self.last, player, picture.frame);
        let is_same = |it: &Found| {
            let same = |a: Vec3, b: Vec3| a.similar(b, SAME);
            let is_there = same(it.pose.c, pose.c) && same(it.pose.i, pose.i) && same(it.pose.j, pose.j) && same(it.pose.k, pose.k);
            !is_new && is_there && same(it.half, half) && picture.frame.wrapping_sub(it.frame) < FRAMES
        };
        let push = match self.found.filter(is_same) {
            Some(found) => found.push,
            None => {
                let push = body.takes(player, half, Body::cuboid).pushed_out(&pose);
                self.found = Some(Found { pose, half, push, frame: picture.frame });
                push
            }
        };
        // It never has to go farther than its own size, unless it is wedged in or comes out on the other side.
        let (most, far) = (half.magnitude(), push.magnitude());
        self.eases(if far > most { push.mul(most / far) } else { push }, is_new, share(g_cam_pushout_recover_speed.get(), picture.dt));
        eye.add(self.push)
    }
}

impl Swept {
    /// `allowed`: how far it could be now. Returns how far it is.
    fn eases(&mut self, allowed: f32, wanted: f32, is_new: bool, share: f32) -> f32 {
        let was_free = self.allowed >= self.wanted - EPS_L;
        if is_new || allowed <= self.allowed || was_free {
            self.allowed = allowed;
        } else {
            self.allowed += (allowed - self.allowed) * share;
        }
        self.wanted = wanted;
        self.allowed.min(wanted)
    }

    unsafe fn place(&mut self, body: &mut Body, eye: Vec3, above: Vec3, radius: f32, picture: &Picture, player: *mut Holder) -> Vec3 {
        let way = eye.sub(above);
        let wanted = way.magnitude();
        let is_new = is_new(&mut self.last, player, picture.frame);
        let allowed = if wanted > EPS_L { wanted * sweep_ball(body, wanted, radius, player, |t| above.mad(way, t)) } else { wanted };
        let far = self.eases(allowed, wanted, is_new, share(g_cam_anchored_sweep_recover_speed.get(), picture.dt));
        if wanted > EPS_L && far < wanted { above.mad(way, far / wanted) } else { eye }
    }
}

/// `sweep_camera_sphere`. The steps are smaller than the ball, so that no thin wall is skipped.
unsafe fn sweep_ball(body: &mut Body, length: f32, radius: f32, player: *mut Holder, at: impl Fn(f32) -> Vec3) -> f32 {
    let probe = body.takes(player, Vec3::new(radius.max(0.01), 0.0, 0.0), Body::ball);
    sweep(length, radius * 0.75, |t| probe.is_stuck(&Matrix { c: at(t), ..Matrix::IDENTITY }))
}

/// One player has a camera.
struct Eye {
    ball: Body,
    cuboid: Body,
    pushed: Pushed,
    swept: Swept,
}
static mut EYE: Eye = Eye {
    ball: Body(null_mut()),
    cuboid: Body(null_mut()),
    pushed: Pushed { last: None, found: None, push: Vec3::ZERO },
    swept: Swept { last: None, allowed: 0.0, wanted: 0.0 },
};

/// What stands for the camera goes. `player`: only if it is theirs
pub(super) unsafe fn drop_bodies(player: Option<*mut Holder>) {
    let eye = &mut *&raw mut EYE;
    eye.ball.drop_of(player);
    eye.cuboid.drop_of(player);
}

/// Where the eye may be. `turn`: where it looks. `above`: the point above the feet at its height. `sides`: of the box in which they walk
pub(crate) unsafe fn place(mode: i32, eye: Vec3, turn: &Matrix, above: Vec3, sides: Vec3, picture: &Picture, player: *mut Holder) -> Vec3 {
    let Eye { ball, cuboid, pushed, swept } = &mut *&raw mut EYE;
    if mode == SWEPT {
        swept.place(ball, eye, above, picture.ball(sides), picture, player)
    } else {
        pushed.place(cuboid, eye, turn, picture, player)
    }
}

/// `cam_Lookout`: how much of a lean is possible, from 0 to 1. `turn`: as the eye looks at the end of it. `at`: where it is then
pub(crate) unsafe fn leans(mode: i32, length: f32, turn: &Matrix, at: impl Fn(f32) -> Vec3, sides: Vec3, picture: &Picture, player: *mut Holder) -> f32 {
    if length < EPS_L {
        return 1.0;
    }
    let Eye { ball, cuboid, .. } = &mut *&raw mut EYE;
    if mode == SWEPT {
        return sweep_ball(ball, length, picture.ball(sides), player, at);
    }
    let (half, _) = picture.room(at(0.0), turn);
    let probe = cuboid.takes(player, half, Body::cuboid);
    sweep(length, half.x.min(half.y).min(half.z) * 1.5, |t| probe.is_stuck(&picture.room(at(t), turn).1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_ends_at_the_wall() {
        assert_eq!(sweep(1.0, 0.1, |_| false), 1.0);
        assert_eq!(sweep(0.0, 0.1, |_| true), 1.0);
        let wall = 0.42;
        let far = sweep(1.0, 0.1, |t| t > wall);
        assert!(far <= wall && wall - far < 0.001, "{far}");
        assert!(sweep(1.0, 0.1, |_| true) == 0.0);
    }

    #[test]
    fn a_thin_wall_is_not_skipped() {
        // As thick as the ball
        let far = sweep(2.0, 0.15, |t| (t * 2.0 - 1.0_f32).abs() < 0.1);
        assert!((far * 2.0 - 0.9).abs() < 0.01, "{far}");
    }

    #[test]
    fn the_eye_goes_back_slowly() {
        let mut swept = Swept { last: None, allowed: 0.0, wanted: 0.0 };
        assert_eq!(swept.eases(0.5, 0.5, true, 0.5), 0.5);
        assert_eq!(swept.eases(0.1, 0.5, false, 0.5), 0.1);
        let next = swept.eases(0.5, 0.5, false, 0.5);
        assert!((next - 0.3).abs() < 1e-6, "{next}");
    }

    #[test]
    fn a_push_still_gets_out_of_another_wall() {
        let mut pushed = Pushed { last: None, found: None, push: Vec3::new(0.2, 0.0, 0.0) };
        pushed.eases(Vec3::new(0.0, 0.1, 0.0), false, 0.5);
        assert!((pushed.push.y - 0.1).abs() < 1e-6 && (pushed.push.x - 0.1).abs() < 1e-6, "{:?}", pushed.push);
    }

    #[test]
    fn another_player_begins_anew() {
        let (one, other) = (8 as *mut Holder, 16 as *mut Holder);
        let mut last = None;
        assert!(is_new(&mut last, one, 5));
        assert!(!is_new(&mut last, one, 6));
        assert!(!is_new(&mut last, one, 6));
        assert!(is_new(&mut last, one, 8));
        assert!(is_new(&mut last, one, 3));
        assert!(is_new(&mut last, other, 4));
    }
}
