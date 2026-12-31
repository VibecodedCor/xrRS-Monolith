//! Particles that a script shows (`particles_object`): where they are and which way they face. They are gone when
//! the script does not need this any more. Before: `script_particles.cpp`.

use super::bind::offer::{known, overload, New, Nothing, Text};
use super::bind::whole::Whole;
use super::lua::State;
use crate::math::{Matrix, Vec3};
use crate::reactions::shown::Ref;
use core::ffi::{c_void, CStr};

/// `CScriptParticles`. C++ reads it to find what is shown.
#[repr(C)]
pub struct Particles {
    place: Matrix,
    shown: Ref,
}
known!(Particles = "CScriptParticles@");

impl Drop for Particles {
    fn drop(&mut self) {
        self.shown.end();
    }
}

impl Particles {
    /// Its `IRenderable`
    pub(super) fn face(&self) -> *mut c_void {
        self.shown.face()
    }
}

type P = *mut Particles;

unsafe fn follow(p: P, velocity: Vec3) {
    (*p).shown.follow(&(*p).place, &velocity);
}

unsafe fn put(p: P) {
    (*p).shown.put(&(*p).place);
}

unsafe fn play_at(p: P, at: Vec3, for_hands: bool) {
    move_to(p, at, Vec3::ZERO);
    (*p).shown.play(for_hands);
    follow(p, Vec3::ZERO);
}

unsafe fn move_to(p: P, at: Vec3, velocity: Vec3) {
    (*p).place.c = at;
    follow(p, velocity);
}

unsafe fn put_at(p: P, at: Vec3) {
    (*p).place.c = at;
    put(p);
}

unsafe fn face(p: P, dir: Vec3) {
    let (k, j, i) = dir.orthonormal_basis_normalized();
    (*p).place = Matrix::from_axes(i, j, k, (*p).place.c);
    follow(p, Vec3::ZERO);
}

unsafe fn turn(p: P, yaw: f32, pitch: f32, roll: f32) {
    (*p).place = Matrix { c: (*p).place.c, ..Matrix::from_hpb(yaw, pitch, roll) };
    put(p);
}

unsafe fn make(name: Text) -> P {
    let name = if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) };
    Box::into_raw(Box::new(Particles { place: Matrix::IDENTITY, shown: Ref::new(name, false, true) }))
}

/// `class`: that of `CScriptParticles`
///
/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_particles(l: *mut State) {
    Whole::<Particles>::new(c"particles_object")
        .made_there_by(|name: Text| make(name))
        .functions(vec![
            (c"play", vec![overload(|p: P, for_hands: bool| done((*p).shown.play(for_hands)))]),
            (c"play_at_pos", vec![overload(|p: P, at: Vec3, for_hands: bool| done(play_at(p, at, for_hands)))]),
            (c"stop", vec![overload(|p: P| done((*p).shown.stop(false)))]),
            (c"stop_deffered", vec![overload(|p: P| done((*p).shown.stop(true)))]),
            (c"playing", vec![overload(|p: P| (*p).shown.plays())]),
            (c"looped", vec![overload(|p: P| (*p).shown.is_looped())]),
            (c"set_hud_mode", vec![overload(|p: P, for_hands: bool| done((*p).shown.set_for_hands(for_hands)))]),
            (c"move_to", vec![overload(|p: P, at: Vec3, velocity: Vec3| done(move_to(p, at, velocity)))]),
            (c"set_position", vec![overload(|p: P, at: Vec3| done(put_at(p, at)))]),
            (c"set_direction", vec![overload(|p: P, dir: Vec3| done(face(p, dir)))]),
            (c"set_orientation", vec![overload(|p: P, yaw: f32, pitch: f32, roll: f32| done(turn(p, yaw, pitch, roll)))]),
            (c"last_position", vec![overload(|p: *const Particles| New((*p).place.c))]),
            // Nothing has moved along a path since a worker changes the particles. Scripts may still ask for it.
            (c"load_path", vec![overload(|_: P, _: Text| Nothing)]),
            (c"start_path", vec![overload(|_: P, _: bool| Nothing)]),
            (c"stop_path", vec![overload(|_: P| Nothing)]),
            (c"pause_path", vec![overload(|_: P, _: bool| Nothing)]),
        ])
        .register(l, None);
}

fn done(_: ()) -> Nothing {
    Nothing
}
