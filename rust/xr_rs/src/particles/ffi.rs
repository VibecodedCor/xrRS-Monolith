//! What an update of particles asks of the engine: its random numbers and the order in which it draws them.

use super::*;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What an update needs from the engine.
#[repr(C)]
pub struct XrRsParticleHost {
    /// The state of the engine's `::Random` (a `CRandom` is this one number).
    pub random: *mut i32,
    /// The C runtime's `rand` and `srand`, as the engine links them.
    pub crt_rand: unsafe extern "C" fn() -> i32,
    pub crt_srand: unsafe extern "C" fn(seed: u32),
    /// See [`DrawOrder`]: bit 0 is `vector_z_first`, bit 1 is `rectangle_v_first`.
    pub draw_order: u32,
    /// `ps_particle_update_coeff`
    pub update_coeff: f32,
}

struct HostDice<'a>(&'a XrRsParticleHost);

impl Dice for HostDice<'_> {
    fn random_i(&mut self) -> i32 {
        // SAFETY: the host promises a valid pointer. Volatile, because callbacks draw from the
        // same generator, and other threads do too (the C++ accepts that race).
        unsafe {
            let next = self.0.random.read_volatile().wrapping_mul(214_013).wrapping_add(2_531_011);
            self.0.random.write_volatile(next);
            (next >> 16) & 0x7fff
        }
    }

    fn crt_rand(&mut self) -> i32 {
        // SAFETY: the host promises a valid function.
        unsafe { (self.0.crt_rand)() }
    }

    fn crt_srand(&mut self, seed: u32) {
        // SAFETY: as above.
        unsafe { (self.0.crt_srand)(seed) }
    }
}

impl XrRsParticleHost {
    pub(super) fn dice(&self) -> impl Dice + '_ {
        HostDice(self)
    }

    pub(super) fn order(&self) -> DrawOrder {
        DrawOrder { vector_z_first: self.draw_order & 1 != 0, rectangle_v_first: self.draw_order & 2 != 0 }
    }
}

pub(super) static NOISE: OnceLock<Noise> = OnceLock::new();

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
