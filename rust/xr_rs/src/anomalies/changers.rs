//! The zones of scripts: `CScriptZone`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::{Matrix, Vec3};

/// Where the ball around a zone is in the world.
pub fn ball(zone: &Matrix, center: Vec3) -> Vec3 {
    zone.transform_tiny(center)
}
