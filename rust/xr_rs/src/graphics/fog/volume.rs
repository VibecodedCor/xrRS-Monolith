//! One volume of fog: where it is, what the level and its profile say of it, and what is in its cells. Ported from
//! `dx103DFluidData.cpp`.

use super::numbers::{to_grid, Draught, Emitter};
use crate::gpu::api::Card;
use crate::math::{Matrix, Vec3, Vec4};
use crate::mutants::settings::{if_there, needed};
use crate::weather_config::{Config, Section};
use std::ffi::CString;

pub const HALF: u32 = 54;
pub const HALVES: u32 = 10;
pub const BYTE: u32 = 61;
pub const BLACK: Vec4 = Vec4::new(0.0, 0.0, 0.0, 0.0);

/// A number or some for each cell, on the graphics card
pub use crate::gpu::api::making::Deep as Field;

/// `Settings`
#[derive(Clone, Copy)]
pub struct Settings {
    pub is_fire: bool,
    /// How much of the sky's light it gets
    pub hemi: f32,
    /// How much it whirls
    pub confinement: f32,
    pub decay: f32,
    /// How fast it goes up
    pub buoyancy: f32,
}

pub struct Volume {
    /// From a box of 1 around 0
    pub place: Matrix,
    pub settings: Settings,
    pub emitters: Vec<Emitter>,
    /// Boxes of the level
    pub obstacles: Vec<Matrix>,
    pub velocity: Field,
    pub pressure: Field,
    pub color: Field,
}
impl Volume {
    pub fn new(card: &Card, cells: [u32; 3], place: Matrix, obstacles: Vec<Matrix>, profile: &Config) -> Option<Self> {
        let volume = Section::new(profile, c"volume");
        let settings = Settings {
            is_fire: volume.ask_text(c"Type", false).is_some_and(|t| t.to_bytes().eq_ignore_ascii_case(b"Fire")),
            hemi: if_there(&volume, c"Hemi").unwrap_or(0.2),
            confinement: if_there(&volume, c"ConfinementScale").unwrap_or(0.06),
            decay: if_there(&volume, c"Decay").unwrap_or(0.994),
            buoyancy: if_there(&volume, c"GravityBuoyancy").unwrap_or(0.0),
        };
        let [w, h, d] = cells.map(|n| n as f32);
        let grid = to_grid(&place, Vec3::new(w - 1.0, h - 1.0, d - 1.0));
        let count: u32 = needed(&volume, c"EmittersNum");
        let emitters = (0..count)
            .map(|i| {
                let name = CString::new(format!("emitter{i:02}")).unwrap_or_default();
                read_emitter(&Section::new(profile, &name), &grid)
            })
            .collect();
        let field = |format| Field::new(card, cells, format);
        Some(Self { place, settings, emitters, obstacles, velocity: field(HALVES)?, pressure: field(HALF)?, color: field(HALF)? })
    }
}

fn read_emitter(from: &Section, grid: &Matrix) -> Emitter {
    let vector = |[x, y, z]: [f32; 3]| Vec3::new(x, y, z);
    let is_draught = from.text(c"Type").eq_ignore_ascii_case(b"SimpleDraught");
    Emitter {
        // In cells or in the world
        position: match if_there(from, c"Position") {
            Some(cells) => vector(cells),
            None => grid.transform(vector(needed(from, c"WorldPosition"))),
        },
        radius: needed(from, c"Radius"),
        flow: vector(needed(from, c"FlowDirection")).mul(needed(from, c"FlowSpeed")),
        density: needed(from, c"Density"),
        draught: is_draught.then(|| Draught {
            period: needed(from, c"DraughtPeriod"),
            phase: needed(from, c"DraughtPhase"),
            amplitude: needed(from, c"DraughtAmp"),
        }),
        apply_density: needed(from, c"ApplyDensity"),
        apply_flow: needed(from, c"ApplyImpulse"),
    }
}
