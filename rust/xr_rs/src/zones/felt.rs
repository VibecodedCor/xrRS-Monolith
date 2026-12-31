//! What a zone has to know of others before it takes them in: whether zones feel such a thing at all, whether it lets this one touch it, and
//! how heavy it is.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::levels::Level;
use crate::object::{Kind as Part, Object};
use crate::physics::hands as bodies;
use crate::whole::{Deed, Kind, What};

impl Object {
    /// `IsVisibleForZones`
    pub(crate) fn is_felt_by_zones(self) -> bool {
        let Some(kind) = self.whole_kind() else { return true };
        match kind {
            Kind::Torrid => true,
            Kind::Crow | Kind::Phantom | Kind::WayOut | Kind::ScriptZone | Kind::SmartCover => false,
            _ => kind.level() != Level::Zone,
        }
    }

    /// `GetMass`: that of its body, or of the player as they walk. 0 for what has none
    pub(crate) unsafe fn mass(self) -> f32 {
        if !self.is(Part::PhysicsShellHolder) {
            return 0.0;
        }
        if self.is(Part::Actor) && crate::crews::is_alive(self) {
            return (*(*self.support()).mover).mass;
        }
        self.body().map_or(0.0, |body| bodies::shell_mass(body))
    }
}
