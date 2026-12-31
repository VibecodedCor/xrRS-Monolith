//! Snorks: whether one roars: `CSnork`

use core::cell::Cell;

/// `SSnork`
#[repr(C)]
pub struct Snork {
    /// An attack has begun.
    pub(in crate::mutants) attacks: Cell<bool>,
    /// By a script, for one roar
    pub(crate) may_roar: Cell<bool>,
}

impl Snork {
    /// `check_start_conditions`: once per attack
    pub fn roars(&self) -> bool {
        self.may_roar.get() && self.attacks.replace(false)
    }
}
