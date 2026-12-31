//! What a system of particles asks of the game while it moves: rays, and whether it is seen.

use super::ffi::{XrRsParticleHost, NOISE};
use super::run::*;
use super::{Matrix, Particle, Vec3};
use std::ffi::c_void;

/// `collide::rq_result`, with the triangle looked up.
#[repr(C)]
#[derive(Default)]
pub struct XrRsRayHit {
    pub range: f32,
    /// 1 if the ray hit an object; `triangle` is not used then.
    pub object: u32,
    pub triangle: [Vec3; 3],
}

/// What a frame needs from the engine.
#[repr(C)]
pub struct XrRsParticleFrame {
    pub host: XrRsParticleHost,
    /// `Device.fTimeDelta`
    pub time_delta: f32,
    /// Handed to the functions below.
    pub ctx: *mut c_void,
    /// `ObjectSpace.RayPick`, with `rqtBoth` if `objects` and `rqtStatic` if not.
    pub ray_pick: unsafe extern "C" fn(
        ctx: *mut c_void,
        start: *const Vec3,
        dir: *const Vec3,
        range: f32,
        objects: bool,
        hit: *mut XrRsRayHit,
    ) -> bool,
    /// `ViewBase.testSphere_dirty`
    pub in_view: unsafe extern "C" fn(ctx: *mut c_void, center: *const Vec3, radius: f32) -> bool,
}

struct HostWorld<'a>(&'a XrRsParticleFrame);

impl World for HostWorld<'_> {
    fn ray_pick(&mut self, start: Vec3, dir: Vec3, range: f32, objects: bool) -> Option<Hit> {
        let mut hit = XrRsRayHit::default();
        // SAFETY: the host promises a valid function
        let found = unsafe { (self.0.ray_pick)(self.0.ctx, &start, &dir, range, objects, &mut hit) };
        found.then_some(Hit { range: hit.range, triangle: (hit.object == 0).then_some(hit.triangle) })
    }

    fn in_view(&mut self, center: Vec3, radius: f32) -> bool {
        // SAFETY: as above
        unsafe { (self.0.in_view)(self.0.ctx, &center, radius) }
    }
}

/// A [`Fault`].
#[repr(C)]
pub struct XrRsParticleFault {
    /// 0 none, 1 no such effect or group, 2 a looped effect as a child that may not be one,
    /// 3 damaged actions.
    pub kind: u32,
    /// The effect, zero-terminated, cut short if very long.
    pub name: [u8; 260],
}

/// One effect to draw.
#[repr(C)]
pub struct XrRsParticleView {
    /// Which effect of the library it is, for `xr_rs_particles_library_effect`.
    pub effect: u32,
    /// `m_RT_Flags`
    pub flags: u32,
    pub particles: *mut Particle,
    /// [`EffectRun::id`]
    pub run: u64,
    pub count: u32,
    /// Which effect of the group it is or belongs to.
    pub item: u32,
    /// 0 that effect itself, 1 the child of a particle, 2 another child. See [`Role`].
    pub role: u32,
    pub bounds: Bounds,
    pub xform: Matrix,
}

/// Whether anything there is to draw has changed, and whether children have finished, which
/// [`System::remove_finished`] removes
pub(crate) fn run_frame(system: &mut System, ms: u32, frame: &XrRsParticleFrame) -> (Result<bool, Fault>, bool) {
    let dice = &mut frame.host.dice();
    let result = system.frame(
        ms,
        &mut FrameContext {
            dice,
            world: &mut HostWorld(frame),
            order: frame.host.order(),
            update_coeff: frame.host.update_coeff,
            noise: &NOISE,
            time_delta: frame.time_delta,
        },
    );
    (result, system.has_finished())
}
