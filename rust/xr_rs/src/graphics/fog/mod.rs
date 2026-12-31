//! Volumes of fog and fire that things and people stir. Each has a grid of cells, and the graphics card calculates how the fog
//! in them moves, one step for each picture. Ported from `src/Layers/xrRenderDX10/3DFluid`, which is gone.
//!
//! A volume is one of the models of a level. [`host`] knows what is near it.
//! The functions for C++ in here are for the comparison with the old code; the game has [`game`].

mod drawing;
pub(super) mod game;
pub(crate) mod host;
mod numbers;
mod simulation;
pub(super) mod volume;

use crate::math::{Box3, Matrix, Vec3};
use crate::configs::Config;
use crate::graphics::model::Visual;
use drawing::Drawing;
use host::{host, Host, Now, World};
use simulation::Simulation;
use std::ffi::{c_char, CStr};
use volume::Volume;

/// `XrRsFog`: what all volumes share
pub struct Fog {
    host: &'static Host,
    cells: [u32; 3],
    simulation: Simulation,
    drawing: Drawing,
}
/// Null if there is no memory for it. The screen has to be set next.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_fog_new(world: &World, now: &Now, cells: &[u32; 3]) -> Option<Box<Fog>> {
    let host = host(world);
    let simulation = Simulation::new(host, &now.card, *cells)?;
    let drawing = Drawing::new(host, &now.card, *cells)?;
    Some(Box::new(Fog { host, cells: *cells, simulation, drawing }))
}
#[no_mangle]
pub extern "C-unwind" fn xr_rs_fog_screen(fog: &mut Fog, screen: &[u32; 2]) {
    fog.drawing.set_screen(fog.host, *screen);
}

/// Makes a model that is a volume, and says where it is. `false` if there is no memory for it
///
/// # Safety
/// `place` is one matrix, `obstacles` are `count`, at any address: they are read from a file. `profile` is the name of a config.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_fog_volume_load(
    fog: &Fog,
    now: &Now,
    model: &mut Visual,
    place: *const Matrix,
    obstacles: *const Matrix,
    count: u32,
    profile: *const c_char,
) -> bool {
    let place = place.read_unaligned();
    let obstacles = (0..count as usize).map(|i| obstacles.add(i).read_unaligned()).collect();
    let bounds = Box3::new(Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 0.5, 0.5)).xform(&place);
    let volume = Volume::new(&now.card, fog.cells, place, obstacles, &Config::of_file(CStr::from_ptr(profile).to_bytes()).lines());
    volume.map(|v| model.set_fog(Box::new(v), bounds)).is_some()
}
/// `dx103DFluidVolume::Render`: one step, then it is drawn into the scene
#[no_mangle]
pub extern "C-unwind" fn xr_rs_fog_volume_draw(fog: &mut Fog, now: &Now, model: &mut Visual) {
    let Some(volume) = model.fog() else { return };
    let host = fog.host;
    fog.simulation.step(host, now, volume);
    fog.simulation.color.show(&volume.color.cells, &volume.color.view);
    fog.drawing.draw(host, now, volume);
    fog.simulation.color.show_nothing();
}
