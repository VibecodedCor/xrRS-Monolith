use super::{Vec3, PI, PI_MUL_2};
use core::sync::atomic::{AtomicI32, Ordering};

/// `random_dir()`: any direction
pub fn random_dir(random: &Shared) -> Vec3 {
    let z = random.rand_f_max(PI);
    Vec3::dir_of(z, random.rand_f_max(PI_MUL_2))
}

/// `CRandom`: the engine's own random numbers. 15 bits each, from a linear congruential generator.
///
/// The engine has one for everybody, `::Random`, and results depend on how many numbers were drawn
/// before. A port has to draw the same numbers in the same order.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Random {
    holdrand: i32,
}

impl Default for Random {
    fn default() -> Self {
        Random::new(1)
    }
}

/// `::Random` itself, which all threads of the engine draw from while others do. Like in the C++, two threads may get the
/// same number, but nobody takes back what another has drawn.
#[repr(transparent)]
#[derive(Debug)]
pub struct Shared(AtomicI32);

impl Shared {
    pub const fn new(seed: i32) -> Self {
        Shared(AtomicI32::new(seed))
    }
    pub fn state(&self) -> i32 {
        self.0.load(Ordering::Relaxed)
    }
    /// `randF()`: 0 to 1, both included.
    pub fn rand_f(&self) -> f32 {
        self.draw(Random::rand_f)
    }
    /// `randI(min, max)`: `min` to `max - 1`.
    pub fn rand_i_range(&self, min: i32, max: i32) -> i32 {
        self.draw(|random| random.rand_i_range(min, max))
    }
    /// `randF(max)`
    pub fn rand_f_max(&self, max: f32) -> f32 {
        self.draw(|random| random.rand_f_max(max))
    }
    /// `randF(min, max)`
    pub fn rand_f_range(&self, min: f32, max: f32) -> f32 {
        self.draw(|random| random.rand_f_range(min, max))
    }
    /// `randFs(range)`: `-range` to `range`.
    pub fn rand_fs(&self, range: f32) -> f32 {
        self.draw(|random| random.rand_fs(range))
    }
    /// One number at a time, or a few right after each other, so that nobody else waits long enough to be taken back
    pub(crate) fn draw<T>(&self, one: impl FnOnce(&mut Random) -> T) -> T {
        let before = self.state();
        let mut random = Random::new(before);
        let number = one(&mut random);
        if random.state() != before {
            self.0.store(random.state(), Ordering::Relaxed);
        }
        number
    }
}

impl Random {
    pub const MAX_I: i32 = 32767;
    const MAX_F: f32 = 32767.0;

    #[inline]
    pub const fn new(seed: i32) -> Self {
        Random { holdrand: seed }
    }
    #[inline]
    pub fn seed(&mut self, seed: i32) {
        self.holdrand = seed;
    }
    /// What to go on with, for [`Random::new`].
    #[inline]
    pub const fn state(&self) -> i32 {
        self.holdrand
    }
    /// `randI()`: 0 to 32767.
    #[inline]
    pub fn rand_i(&mut self) -> i32 {
        self.holdrand = self.holdrand.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.holdrand >> 16) & 0x7fff
    }
    /// `randI(max)`: 0 to `max - 1`. If `max` is not positive this is 0 and draws no number.
    #[inline]
    pub fn rand_i_max(&mut self, max: i32) -> i32 {
        if max <= 0 {
            return 0;
        }
        self.rand_i() % max
    }
    /// `randI(min, max)`: `min` to `max - 1`.
    #[inline]
    pub fn rand_i_range(&mut self, min: i32, max: i32) -> i32 {
        min.wrapping_add(self.rand_i_max(max.wrapping_sub(min)))
    }
    /// `randIs(range)`: `-range` to `range - 1`.
    #[inline]
    pub fn rand_is(&mut self, range: i32) -> i32 {
        self.rand_i_range(range.wrapping_neg(), range)
    }
    /// `randIs(range, offs)`
    #[inline]
    pub fn rand_is_offs(&mut self, range: i32, offs: i32) -> i32 {
        offs.wrapping_add(self.rand_is(range))
    }
    /// `randF()`: 0 to 1, both included.
    #[inline]
    pub fn rand_f(&mut self) -> f32 {
        self.rand_i() as f32 / Self::MAX_F
    }
    /// `randF(max)`
    #[inline]
    pub fn rand_f_max(&mut self, max: f32) -> f32 {
        self.rand_f() * max
    }
    /// `randF(min, max)`
    #[inline]
    pub fn rand_f_range(&mut self, min: f32, max: f32) -> f32 {
        min + self.rand_f_max(max - min)
    }
    /// `randFs(range)`: `-range` to `range`.
    #[inline]
    pub fn rand_fs(&mut self, range: f32) -> f32 {
        self.rand_f_range(-range, range)
    }
    /// `randFs(range, offs)`
    #[inline]
    pub fn rand_fs_offs(&mut self, range: f32, offs: f32) -> f32 {
        offs + self.rand_fs(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_goes_on_like_random() {
        let (shared, mut own) = (Shared::new(77), Random::new(77));
        for _ in 0..100 {
            assert_eq!(shared.rand_i_range(500, 1200), own.rand_i_range(500, 1200));
            assert_eq!(shared.state(), own.state());
        }
        // Nothing to choose from: no number is drawn
        assert_eq!(shared.rand_i_range(5, 5), 5);
        assert_eq!(shared.state(), own.state());
    }
}
