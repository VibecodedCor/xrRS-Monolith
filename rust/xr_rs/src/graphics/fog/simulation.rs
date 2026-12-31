//! One step of the fog: it flows, whirls, gets thinner, goes around things and is added to. The graphics card does it, one
//! drawing for each rule, into all slices of the grid at once. Ported from `dx103DFluidManager.cpp`, `dx103DFluidObstacles.cpp`,
//! `dx103DFluidEmitters.cpp` and `dx103DFluidGrid.cpp`.

use super::host::{Host, Mesh, Now, Shader, Texture};
use super::numbers::{bounds, sides, slices, speed, to_grid};
use super::volume::{Field, Volume, BLACK, BYTE, HALF, HALVES};
use crate::gpu::dx11::card::Card;
use crate::gpu::dx11::context::Object;
use crate::graphics::blenders::effects::Effect;
use crate::math::{Matrix, Vec3, Vec4};

const NOTHING: Object = core::ptr::null_mut();
/// `fTimeStep`: the same for each frame, whatever the time
const STEP: f32 = 2.0;
/// `m_nIterations`: how often the pressure is made better
const PRESSURE_STEPS: u32 = 6;

/// A field that all volumes use one after the other, and its name in the shaders
struct Shared {
    field: Field,
    texture: Texture,
}
impl Shared {
    fn new(host: &'static Host, card: &Card, name: &core::ffi::CStr, cells: [u32; 3], format: u32) -> Option<Self> {
        let field = Field::new(card, cells, format)?;
        let texture = Texture::new(host, name);
        texture.show(&field.cells, &field.view);
        Some(Self { field, texture })
    }
}

pub struct Simulation {
    cells: [u32; 3],
    advect: Shader,
    advect_velocity: Shader,
    rules: Shader,
    obstacle: Shader,
    emitter: Shader,
    slices: Mesh,
    new_velocity: Shared,
    /// Goes to the volume in the end, for its old one
    new_color: Shared,
    obstacles: Shared,
    obstacle_velocity: Shared,
    temporary: Shared,
    temporary_velocity: Shared,
    /// The names for what is the volume's own
    velocity: Texture,
    pressure: Texture,
    pub color: Texture,
    /// Where the shaders that move the color read it, for fog and for fire
    color_places: [u32; 2],
    pressure_place: u32,
}
/// Elements of the shaders
mod element {
    /// Of `advect`. Fire is the next but one.
    pub const ADVECT: u32 = 0;
    pub const ADVECT_CORRECTED: u32 = 1;
    /// Of `rules`
    pub const VORTICITY: u32 = 0;
    pub const CONFINEMENT: u32 = 1;
    pub const DIVERGENCE: u32 = 2;
    pub const JACOBI: u32 = 3;
    pub const PROJECT: u32 = 4;
    /// Of `obstacle`
    pub const STANDS: u32 = 0;
    pub const MOVES: u32 = 1;
}
/// Of what is simulated, to the element
fn kind(is_fire: bool) -> u32 {
    if is_fire { 2 } else { 0 }
}

impl Simulation {
    /// None if there is no memory for it
    pub fn new(host: &'static Host, card: &Card, cells: [u32; 3]) -> Option<Self> {
        const COLOR: &core::ffi::CStr = c"$user$Texture_color";
        const PRESSURE: &core::ffi::CStr = c"$user$Texture_pressure";
        let advect = Shader::new(host, Effect::FogAdvect);
        let rules = Shader::new(host, Effect::FogSimulate);
        let shared = |name, format| Shared::new(host, card, name, cells, format);
        Some(Self {
            cells,
            advect_velocity: Shader::new(host, Effect::FogVelocity),
            obstacle: Shader::new(host, Effect::FogObstacles),
            emitter: Shader::new(host, Effect::FogEmitter),
            slices: Mesh::slices(host, &slices(cells)),
            new_velocity: shared(c"$user$Texture_velocity1", HALVES)?,
            new_color: shared(c"$user$Texture_color_out", HALF)?,
            obstacles: shared(c"$user$Texture_obstacles", BYTE)?,
            obstacle_velocity: shared(c"$user$Texture_obstvelocity", HALVES)?,
            temporary: shared(c"$user$Texture_tempscalar", HALF)?,
            temporary_velocity: shared(c"$user$Texture_tempvector", HALVES)?,
            velocity: Texture::new(host, c"$user$Texture_velocity0"),
            pressure: Texture::new(host, PRESSURE),
            color: Texture::new(host, COLOR),
            color_places: [false, true].map(|is_fire| advect.place_of(host, element::ADVECT + kind(is_fire), COLOR)),
            pressure_place: rules.place_of(host, element::JACOBI, PRESSURE),
            advect,
            rules,
        })
    }

    /// `dx103DFluidManager::Update`
    pub fn step(&mut self, host: &Host, now: &Now, volume: &mut Volume) {
        let own = [(&self.velocity, &volume.velocity), (&self.pressure, &volume.pressure), (&self.color, &volume.color)];
        for (texture, field) in own {
            texture.show(&field.cells, &field.view);
        }
        let [w, h, _] = self.cells;
        now.card.set_viewport(1, &[0.0, 0.0, w as f32, h as f32, 0.0, 1.0]);
        host.no_depth();

        Step { s: self, host, now, volume }.run();

        // The new color becomes that of the volume, the old one is written to next time.
        core::mem::swap(&mut self.new_color.field, &mut volume.color);
        self.new_color.texture.show(&self.new_color.field.cells, &self.new_color.field.view);
        for texture in [&self.velocity, &self.pressure, &self.color] {
            texture.show_nothing();
        }
        host.into_scene(now);
        host.whole_view();
    }
}

struct Step<'a> {
    s: &'a Simulation,
    host: &'a Host,
    now: &'a Now,
    volume: &'a Volume,
}
impl Step<'_> {
    fn run(&self) {
        self.put_obstacles();
        self.move_color();
        self.move_velocity();
        self.whirl();
        self.emit();
        self.keep_volume();
    }

    fn clear(&self, field: &Field) {
        self.now.card.clear(field.target.0, &BLACK);
    }
    fn draw_into(&self, field: &Field) {
        self.host.set_target(0, field.target.0);
    }
    fn draw(&self) {
        self.s.slices.draw(self.host);
    }
    fn set(&self, name: &'static core::ffi::CStr, v: f32) {
        self.host.set_number(name, v);
    }
    /// How a shader moves something along with the flow. `fade` is what is left of it, `way` is -1 to go back.
    fn draw_moved(&self, fade: f32, way: f32) {
        self.set(c"timestep", STEP);
        self.set(c"modulate", fade);
        self.set(c"forward", way);
        self.draw();
    }

    /// `UpdateObstacles`: what is in the way, and how fast it is
    fn put_obstacles(&self) {
        let Self { s, host, volume, .. } = *self;
        self.clear(&s.obstacles.field);
        self.clear(&s.obstacle_velocity.field);
        host.set_target(0, s.obstacles.field.target.0);
        host.set_target(1, s.obstacle_velocity.field.target.0);

        let [w, h, d] = s.cells.map(|n| n as f32);
        let grid = to_grid(&volume.place, Vec3::new(w, h, d));
        let draw_box = |place: &Matrix, size| {
            host.set_vectors(c"OOBBClipPlane", &sides(&grid, place, size));
            self.draw();
        };
        let mut is_first = true;
        host.bodies(bounds(&volume.place), |body, boxes| {
            if core::mem::take(&mut is_first) {
                s.obstacle.set(host, element::MOVES);
                host.set_matrix(c"WorldToLocal", &grid);
                host.set_matrix(c"LocalToWorld", &grid.invert());
            }
            host.set_vector(c"MassCenter", &Vec4::new(body.center.x, body.center.y, body.center.z, 0.0));
            host.set_vector(c"OOBBWorldAngularVelocity", &speed(body.turn, STEP));
            host.set_vector(c"OOBBWorldTranslationVelocity", &speed(body.flow, STEP));
            boxes.iter().for_each(|b| draw_box(&b.place, b.size));
        });
        // Those of the level come last: where both are, nothing moves.
        s.obstacle.set(host, element::STANDS);
        volume.obstacles.iter().for_each(|place| draw_box(place, Vec3::new(1.0, 1.0, 1.0)));

        host.set_target(0, NOTHING);
        host.set_target(1, NOTHING);
    }

    /// `AdvectColorBFECC`: forward, back, and then once more without the error that this has shown
    fn move_color(&self) {
        let Self { s, host, volume, .. } = *self;
        let is_fire = volume.settings.is_fire;
        self.clear(&s.temporary_velocity.field);
        self.clear(&s.temporary.field);

        self.draw_into(&s.temporary_velocity.field);
        s.advect.set(host, element::ADVECT + kind(is_fire));
        self.draw_moved(1.0, 1.0);

        self.draw_into(&s.temporary.field);
        s.advect.set(host, element::ADVECT + kind(is_fire));
        // It reads the moved color. The next shader puts the texture back.
        s.temporary_velocity.texture.bind(s.color_places[is_fire as usize]);
        self.draw_moved(1.0, -1.0);

        self.draw_into(&s.new_color.field);
        s.advect.set(host, element::ADVECT_CORRECTED + kind(is_fire));
        let [w, h, d] = s.cells.map(|n| n as f32 / 2.0);
        host.set_vector(c"halfVolumeDim", &Vec4::new(w, h, d, 0.0));
        self.set(c"modulate", volume.settings.decay);
        self.set(c"forward", 1.0);
        self.draw();
    }
    /// `AdvectVelocity`
    fn move_velocity(&self) {
        let Self { s, host, volume, .. } = *self;
        let buoyancy = volume.settings.buoyancy;
        self.draw_into(&s.new_velocity.field);
        let rises = f64::from(buoyancy.abs()) >= 0.000_001 || buoyancy.is_nan();
        s.advect_velocity.set(host, rises as u32);
        if rises {
            self.set(c"GravityBuoyancy", buoyancy);
        }
        self.draw_moved(1.0, 1.0);
    }
    /// `ApplyVorticityConfinement`: small whirls that the coarse grid would lose
    fn whirl(&self) {
        let Self { s, host, volume, .. } = *self;
        self.clear(&s.temporary_velocity.field);
        self.draw_into(&s.temporary_velocity.field);
        s.rules.set(host, element::VORTICITY);
        self.draw();

        self.draw_into(&s.new_velocity.field);
        s.rules.set(host, element::CONFINEMENT);
        self.set(c"epsilon", volume.settings.confinement);
        self.set(c"timestep", STEP);
        self.draw();
    }
    /// `ApplyExternalForces`: new fog, and what blows it away
    fn emit(&self) {
        let Self { s, host, now, volume } = *self;
        self.draw_into(&s.new_color.field);
        for e in volume.emitters.iter().filter(|e| e.apply_density) {
            s.emitter.set(host, 0);
            let density = 1.5 * e.density;
            self.set(c"size", e.radius);
            host.set_vector(c"splatColor", &Vec4::new(density, density, density, 1.0));
            host.set_vector(c"center", &Vec4::new(e.position.x, e.position.y, e.position.z, 0.0));
            self.draw();
        }
        self.draw_into(&s.new_velocity.field);
        for e in volume.emitters.iter().filter(|e| e.apply_flow) {
            s.emitter.set(host, 0);
            let flow = e.flow_at(now.time);
            self.set(c"size", e.radius);
            host.set_vector(c"splatColor", &Vec4::new(flow.x, flow.y, flow.z, 0.0));
            // `lilrand`: up to two and a half cells beside it
            let beside = |at: f32| at + (host.chance() - 0.5) * 5.0;
            host.set_vector(c"center", &Vec4::new(beside(e.position.x), beside(e.position.y), beside(e.position.z), 0.0));
            self.draw();
        }
    }
    /// `ComputeVelocityDivergence`, `ComputePressure` and `ProjectVelocity`: what flows into a cell flows out of it
    fn keep_volume(&self) {
        let Self { s, host, volume, .. } = *self;
        self.clear(&s.temporary_velocity.field);
        self.draw_into(&s.temporary_velocity.field);
        s.rules.set(host, element::DIVERGENCE);
        self.draw();

        self.clear(&s.temporary.field);
        host.set_target(0, NOTHING);
        s.rules.set(host, element::JACOBI);
        for _ in 0..PRESSURE_STEPS / 2 {
            self.draw_into(&s.temporary.field);
            s.pressure.bind(s.pressure_place);
            self.draw();
            self.draw_into(&volume.pressure);
            s.temporary.texture.bind(s.pressure_place);
            self.draw();
        }

        self.draw_into(&volume.velocity);
        s.rules.set(host, element::PROJECT);
        self.set(c"modulate", 1.0);
        self.draw();
    }
}
