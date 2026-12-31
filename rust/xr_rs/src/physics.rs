//! Physics, ported from `src/xrPhysics` and, as far as [`ode`] goes, from ODE.
//!
//! * [`maths`]: the small helpers of `MathUtilsOde.h`
//! * [`movement`]: walking, coming to rest, speed limits and what lies between two steps
//! * [`bodies`]: force limits, collision energy, contacts, joint limits, sizes of shapes
//! * [`bones`]: what an object and the bones of its model tell each other
//! * [`breaking`]: when objects break, and new numbers for the parts
//! * [`cylinder`]: a cylinder against the other simple shapes (`dcylinder`)
//! * [`camera`]: what keeps the camera of the player out of walls and people (`ActorCameraCollision.cpp`)
//! * [`carrying`]: who pulls a thing towards their hand and carries it (`CPHCapture`)
//! * [`character`]: walking characters: contacts, control, jumps, forces, speed limits, damage
//! * [`elements`]: steps of bodies, poses, jumps, fitting into tight places, the camera
//! * [`fractures`]: what holds the places where an object can break, and strains them in each step
//! * [`callers`]: what only C++ classes of the game know, besides [`holders`]
//! * [`geometry`]: the shapes of the parts of an object (`Geometry`, `PHGeometryOwner`)
//! * [`grid`]: where an object is, and what is near it (`PHObject`)
//! * [`holders`]: what the game knows of whoever has shapes, and what hurts them (`IPhysicsShellHolder`)
//! * [`islands`]: objects that touch, as one world for a step (`PHIsland`)
//! * [`joints`]: limits, motors and springs of the joints between the parts of an object (`PHJoint`)
//! * [`ladder`]: characters on ladders
//! * [`making`]: how the game makes objects, looks for room for them, carries them and moves the camera of the player
//! * [`numbers`]: the numbers that C++ knows by name, and what the config says
//! * [`owned`]: an object with its parts, joints and shapes: how they are made, kept and freed (`PHShell`, `PHElement`, `PHStaticGeomShell`)
//! * [`people`]: the same for characters (`PHCharacter`)
//! * [`parts`]: the parts of an object: pushes, poses, steps, masses (`PHElement`)
//! * [`room`]: room for a body that appears, or for somebody who stands up (`CPHActivationShape`, `ActivateBoxDynamic`)
//! * [`rules`]: the box around an object, pushes and explosions
//! * [`shapes`]: the level, cylinders and ways of fast shapes as shapes, and what the game knows of a shape
//! * [`the_world`]: the world from when a level is loaded until it goes, and its frames (`PHWorld`)
//! * [`tri_collider`]: a sphere, box or cylinder against the triangles of the level
//!   (`tri-colliderknoopc`)
//! * [`ode`]: the physics library itself, in parts
//! * this file: the throw arithmetic of `MathUtils.h`
//!
//! # Throw arithmetic
//!
//! What it holds: the speed needed to land on a point, and the two angles
//! a projectile with a given speed can take to reach it. The game uses it for monster jumps,
//! grenades thrown by stalkers, telekinesis and the grenade launchers' range finder.
//!
//! The engine compiles this code with `/fp:precise /arch:AVX`: plain single precision, no fused
//! multiply-add. Every expression below keeps the C++ order of operations, so do not simplify
//! them. Bad input is not special-cased in the C++ either: zero time or zero distance gives
//! infinities and NaNs here exactly as it does there.
//!
//! Engine threads run with denormals flushed to zero (`_initialize_cpu_thread` in
//! `xrCore/_math.cpp`). That is a CPU setting, so this code follows it when called from the
//! engine. In an ordinary Rust program it is off, and results that touch denormals differ.

pub mod animating;
pub mod bodies;
pub mod bones;
pub mod breaking;
pub mod building;
pub mod camera;
pub(crate) mod clear_view;
pub mod carrying;
pub mod character;
pub mod contacts;
pub mod cylinder;
pub mod elements;
pub mod figure;
pub mod for_scripts;
pub mod fractures;
pub mod geometry;
pub mod grid;
pub mod hands;
mod for_cpp;
pub mod holders;
pub mod islands;
pub mod joints;
pub mod kinds;
pub mod ladder;
pub mod made;
pub mod making;
pub mod maths;
pub mod movement;
pub mod mover;
pub mod numbers;
pub mod objects;
pub mod ode;
pub mod owned;
pub mod parts;
pub mod people;
pub mod rest;
pub mod room;
pub mod rules;
pub mod shapes;
pub mod shells;
pub(crate) mod show;
pub mod splitting;
pub mod the_world;
pub mod tri_collider;
pub mod walker;
pub mod way;
pub mod world;

/// `Fvector::square_magnitude`.
#[inline]
fn square_magnitude(v: &[f32; 3]) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

/// `Fvector::normalize`: one over the root is taken as the root of the reciprocal.
#[inline]
fn normalize(v: &mut [f32; 3]) {
    let mag = (1.0f32 / square_magnitude(v)).sqrt();
    v[0] *= mag;
    v[1] *= mag;
    v[2] *= mag;
}

/// `TransferenceToThrowVel`: turns the offset to a target into the start velocity that covers it
/// in `time` seconds under gravity.
pub fn transference_to_throw_vel(v: &mut [f32; 3], time: f32, gravity_accel: f32) {
    let k = 1.0f32 / time;
    v[0] *= k;
    v[1] *= k;
    v[2] *= k;
    v[1] += time * gravity_accel / 2.0f32;
}

/// `ThrowMinVelTime`: the flight time that needs the least start speed.
pub fn throw_min_vel_time(transference: &[f32; 3], gravity_accel: f32) -> f32 {
    (2.0f32 * square_magnitude(transference).sqrt() / gravity_accel).sqrt()
}

/// What `TransferenceAndThrowVelToTgA` hands back when the target can be reached.
#[derive(Clone, Copy, Debug)]
pub struct ThrowTangents {
    /// Number of solutions, 1 or 2. NaN input also ends up as 2, as in the C++.
    pub count: u8,
    /// Tangents of the throw angle, the flat one first.
    pub tg_a: [f32; 2],
    /// Horizontal distance to the target.
    pub s: f32,
}

/// `TransferenceAndThrowVelToTgA`: `None` where the C++ returns 0 and leaves its outputs alone.
pub fn transference_and_throw_vel_to_tg_a(
    transference: &[f32; 3],
    throw_vel: f32,
    gravity_accel: f32,
) -> Option<ThrowTangents> {
    let [x, y, z] = *transference;
    let sqx = x * x + z * z;
    let sqv = throw_vel * throw_vel;
    let sq_d4 =
        1.0f32 - gravity_accel / (sqv * sqv) * (2.0f32 * y * sqv + gravity_accel * sqx);
    if sq_d4 < 0.0 {
        return None;
    }
    let s = sqx.sqrt();
    let mlt = sqv / (gravity_accel * s);
    if sq_d4 == 0.0 {
        return Some(ThrowTangents { count: 1, tg_a: [mlt, mlt], s });
    }
    let d4 = sq_d4.sqrt();
    Some(ThrowTangents { count: 2, tg_a: [mlt * (1.0f32 - d4), mlt * (1.0f32 + d4)], s })
}

/// `TransferenceAndThrowVelToThrowDir`: the number of solutions and the throw directions.
/// Directions past the number of solutions hold the unchanged offset, as in the C++.
pub fn transference_and_throw_vel_to_throw_dir(
    transference: &[f32; 3],
    throw_vel: f32,
    gravity_accel: f32,
) -> (u8, [[f32; 3]; 2]) {
    let mut dir = [*transference; 2];
    let Some(t) = transference_and_throw_vel_to_tg_a(transference, throw_vel, gravity_accel)
    else {
        return (0, dir);
    };
    if t.count == 2 {
        dir[1][1] = t.tg_a[1] * t.s;
        normalize(&mut dir[1]);
    }
    dir[0][1] = t.tg_a[0] * t.s;
    normalize(&mut dir[0]);
    (t.count, dir)
}
