//! Running effects and groups: what happens to them from frame to frame. A port of the parts of
//! `ParticleEffect.cpp`, `ParticleEffectDef.cpp` and `ParticleGroup.cpp` in `src/Layers/xrRender`
//! that do not draw.
//!
//! An [`EffectRun`] (`CParticleEffect`) steps one effect of the [`Library`]: its actions, then the
//! frame animation of the sprites, then collisions with the level. A [`GroupRun`]
//! (`CParticleGroup`) starts and stops the effects of a group on a time line, and starts child
//! effects when particles are born, live and die.
//!
//! What the C++ stops the game for comes back as a [`Fault`] here. All of it was compared with
//! the C++.

// see particles.rs
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::def::{effect_flags as df, group_effect_flags as gf, name_bytes, EffectDef, GroupDef, GroupEffect, Library, Name};
use super::simd::{std_max, std_min, word, F4};
use super::{i_floor, v3, ActionList, Context, Dice, DrawOrder, Effect, Events, Matrix, Noise, Particle, Vec3, EPS};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

const EPS_L: f32 = 0.001;

/// What a ray hit.
pub struct Hit {
    /// How far along the ray.
    pub range: f32,
    /// The corners of the level triangle, or `None` for an object.
    pub triangle: Option<[Vec3; 3]>,
}

/// What particles need to know about the world around them.
pub trait World {
    /// `ObjectSpace.RayPick`: what is hit first within `range`. Objects count only if `objects`.
    fn ray_pick(&mut self, start: Vec3, dir: Vec3, range: f32, objects: bool) -> Option<Hit>;
    /// `ViewBase.testSphere_dirty`: may any of the sphere be on screen?
    fn in_view(&mut self, center: Vec3, radius: f32) -> bool;
}

/// What a frame needs from outside the effect or group.
pub struct FrameContext<'a, D: Dice> {
    pub dice: &'a mut D,
    pub world: &'a mut dyn World,
    /// See [`Context`].
    pub order: DrawOrder,
    pub update_coeff: f32,
    pub noise: &'a OnceLock<Noise>,
    /// `Device.fTimeDelta`: the length of the frame in seconds, for effects in [`run_flags::LIVE`].
    pub time_delta: f32,
}

/// Something in the effect files that cannot be run. The C++ stops the game for the first two and
/// reads past the end of the data for the third.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No effect (or, for [`System::new`], no effect or group) has this name.
    Unknown(Name),
    /// An effect without a time limit cannot be started by a birth or a death.
    Looped(Name),
    /// The actions of this effect are damaged.
    BadActions(Name),
}

/// `vis_data`: how much space an effect takes up.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
    pub center: Vec3,
    pub radius: f32,
}

impl Default for Bounds {
    /// A box around nothing.
    fn default() -> Bounds {
        let mut b = Bounds { min: Vec3::default(), max: Vec3::default(), center: Vec3::default(), radius: 0.0 };
        b.invalidate();
        b
    }
}

impl Bounds {
    /// Makes the box one around nothing; the sphere stays.
    fn invalidate(&mut self) {
        self.min = v3(f32::MAX, f32::MAX, f32::MAX);
        self.max = v3(-f32::MAX, -f32::MAX, -f32::MAX);
    }

    /// Becomes `new`. Returns whether that is any different.
    fn replace(&mut self, new: Bounds) -> bool {
        let bits = |b: &Bounds| {
            [b.min, b.max, b.center, v3(b.radius, 0.0, 0.0)].map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()])
        };
        let differs = bits(self) != bits(&new);
        *self = new;
        differs
    }

    fn is_valid(&self) -> bool {
        self.max.x >= self.min.x && self.max.y >= self.min.y && self.max.z >= self.min.z
    }

    /// Makes the box hold `p`.
    fn add(&mut self, p: Vec3) {
        // std::min and std::max: the first argument when equal or not comparable
        let min = |a: f32, b: f32| if b < a { b } else { a };
        let max = |a: f32, b: f32| if a < b { b } else { a };
        self.min = v3(min(self.min.x, p.x), min(self.min.y, p.y), min(self.min.z, p.z));
        self.max = v3(max(self.max.x, p.x), max(self.max.y, p.y), max(self.max.z, p.z));
    }

    /// Makes the box hold that of `other`, unless that one is around nothing.
    fn merge(&mut self, other: &Bounds) {
        if other.is_valid() {
            self.add(other.min);
            self.add(other.max);
        }
    }

    /// Moves the sides of the box out by `by`.
    fn grow(&mut self, by: f32) {
        let by = v3(by, by, by);
        self.min -= by;
        self.max += by;
    }

    /// Puts the sphere around the box.
    fn fit_sphere(&mut self) {
        self.center = (self.min + self.max) * 0.5;
        self.radius = (self.center - self.max).length();
    }

    /// The bounds of something at `p` that is not running. (`EPS_L` keeps the box from being flat.)
    fn idle(p: Vec3) -> Bounds {
        let mut b = Bounds { min: p, max: p, ..Bounds::default() };
        b.grow(EPS_L);
        b.fit_sphere();
        b
    }
}

/// `m_RT_Flags`. The C++ has the same bits.
pub mod run_flags {
    pub const PLAYING: u8 = 1 << 0;
    /// Plays until the last particle is gone, and starts nothing new.
    pub const DEFERRED_STOP: u8 = 1 << 1;
    /// Particles are relative to the matrix of the effect, not to the world.
    pub const XFORM: u8 = 1 << 2;
    /// Drawn in the hands of the player.
    pub const HUD: u8 = 1 << 3;
    /// Steps once per frame by the length of the frame, not in steps of fixed length.
    pub const LIVE: u8 = 1 << 4;
}
use run_flags as rf;

fn set_flag(flags: &mut u8, flag: u8, on: bool) {
    *flags = if on { *flags | flag } else { *flags & !flag };
}

// ---------------------------------------------------------------------------------------------
// One effect

/// `Particle::ANIMATE_CCW`: the frames run backwards.
const ANIMATE_CCW: u16 = 1 << 0;

/// The frame of a particle is kept in this many parts.
const FRAME_PARTS: f32 = 255.0;

/// `OnEffectParticleBirth`: picks a frame and a direction to animate in.
fn choose_frame(def: &EffectDef, m: &mut Particle, dice: &mut dyn Dice) {
    // Random.randI(max)
    let mut below = |max: i32| if max <= 0 { 0 } else { dice.random_i() % max };
    if def.flags & df::RANDOM_FRAME != 0 {
        m.frame = i_floor(below(def.frame.count) as f32 * FRAME_PARTS) as u16;
    }
    const RANDOM_DIRECTION: u32 = df::ANIMATED | df::RANDOM_PLAYBACK;
    if def.flags & RANDOM_DIRECTION == RANDOM_DIRECTION && below(2) != 0 {
        m.flags |= ANIMATE_CCW;
    }
}

/// `ExecuteAnimate`
fn animate(def: &EffectDef, particles: &mut [Particle], dt: f32) {
    let step = def.frame.speed * dt;
    let count = def.frame.count as f32;
    for m in particles {
        let sign = if m.flags & ANIMATE_CCW != 0 { -1.0 } else { 1.0 };
        let mut f = m.frame as f32 / FRAME_PARTS + sign * step;
        if f > count {
            f -= count;
        }
        if f < 0.0 {
            f += count;
        }
        m.frame = i_floor(f * FRAME_PARTS) as u16;
    }
}

/// `ExecuteCollision`: stops particles at the first thing between their last position and this one.
///
/// (The C++ can also ask a callback about each collision, but nothing in the engine sets one.)
fn collide(def: &EffectDef, pool: &mut Effect, dt: f32, world: &mut dyn World, events: &mut dyn Events) {
    let objects = def.flags & df::COLLISION_DYN != 0;
    for i in (0..pool.count).rev() {
        // after bouncing off one thing a particle may hit another
        for _ in 0..2 {
            let m = &mut pool.particles[i];
            let way = m.pos - m.pos_b;
            let dist = way.length();
            if !(dist >= EPS) {
                m.pos = m.pos_b;
                break;
            }
            let dir = v3(way.x / dist, way.y / dist, way.z / dist);
            let Some(hit) = world.ray_pick(m.pos_b, dir, dist, objects) else { break };
            if def.flags & df::COLLISION_DEL != 0 {
                pool.remove(i, events);
                break;
            }
            let n = match hit.triangle {
                Some([a, b, c]) => (b - a).cross(c - b).normalize_safe(),
                None => v3(0.0, 1.0, 0.0),
            };
            let vn = n * m.vel.dot(n);
            let vt = m.vel - vn;
            m.vel = if vt.length2() <= def.collide_sqr_cutoff {
                vt - vn * def.collide_resilience
            } else {
                vt * def.collide_one_minus_friction - vn * def.collide_resilience
            };
            m.pos = m.pos_b + m.vel * dt;
        }
    }
}

/// The part of [`EffectRun`] that changes.
struct State {
    pool: Effect,
    list: ActionList,
    /// See [`run_flags`].
    flags: u8,
    /// Seconds until the time limit.
    time_left: f32,
    /// Milliseconds not simulated yet.
    pending: i32,
    idle_position: Vec3,
    xform: Matrix,
    bounds: Bounds,
}

impl State {
    fn stop(&mut self, deferred: bool) {
        self.list.stop();
        if deferred {
            self.flags |= rf::DEFERRED_STOP;
        } else {
            self.pool.clear();
            self.flags &= !rf::PLAYING;
        }
    }

    /// Counts down the time limit. True if this stopped the effect.
    fn time_is_up(&mut self, def: &EffectDef, dt: f32) -> bool {
        if def.flags & df::TIME_LIMIT == 0 || self.flags & rf::DEFERRED_STOP != 0 {
            return false;
        }
        self.time_left -= dt;
        if !(self.time_left < 0.0) {
            return false;
        }
        self.time_left = def.time_limit;
        self.stop(true);
        true
    }

    /// Ends a deferred stop once the last particle is gone.
    fn end_if_empty(&mut self, count: usize) -> bool {
        let end = self.flags & rf::DEFERRED_STOP != 0 && count == 0;
        if end {
            self.flags &= !(rf::PLAYING | rf::DEFERRED_STOP);
        }
        end
    }

    /// Actions, animation and collisions. Returns how many particles there were before collisions
    /// killed any. The C++ goes on with that number, so it looks at the dead ones once more.
    fn step<D: Dice>(&mut self, def: &EffectDef, dt: f32, cx: &mut FrameContext<D>, children: Option<&mut Children>) -> usize {
        let mut events = Births {
            def,
            emitter: Emitter { flags: self.flags, xform: self.xform },
            children: children.map(|c| (c, StepTime { update_coeff: cx.update_coeff, time_delta: cx.time_delta })),
        };
        self.list.update(
            &mut self.pool,
            &mut Context {
                dice: cx.dice,
                order: cx.order,
                update_coeff: cx.update_coeff,
                noise: cx.noise,
                events: &mut events,
            },
            dt,
        );
        let count = self.pool.count;
        const FRAMES: u32 = df::FRAMED | df::ANIMATED;
        if def.flags & FRAMES == FRAMES {
            animate(def, self.pool.particles_mut(), dt);
        }
        if def.flags & df::COLLISION != 0 {
            collide(def, &mut self.pool, dt, cx.world, &mut events);
        }
        count
    }

    /// Puts the bounds around the first `count` particles, if there are any.
    fn measure(&mut self, count: usize, use_particle: impl Fn(&Particle) -> bool) {
        if count == 0 {
            return;
        }
        let (mut min, mut max) = (F4::all(f32::MAX), F4::all(-f32::MAX));
        let mut size = F4::all(0.0);
        for m in self.pool.particles[..count].iter().filter(|m| use_particle(m)) {
            let pos = F4::of::<{ word::POS }>(m);
            (min, max) = (std_min(min, pos), std_max(max, pos));
            size = std_max(size, F4::of::<{ word::SIZE }>(m));
        }
        // The largest of all. A side that is no number never gets in.
        let largest = size.vec3();
        let largest = [largest.y, largest.z].into_iter().fold(largest.x, |a, b| if b > a { b } else { a });
        (self.bounds.min, self.bounds.max) = (min.vec3(), max.vec3());
        self.bounds.grow(largest);
        self.bounds.fit_sphere();
    }

    /// `CParticleEffect::OnFrame`. Returns whether anything may have changed that the renderer reads.
    fn frame<D: Dice>(&mut self, def: &EffectDef, ms: u32, cx: &mut FrameContext<D>, mut children: Option<&mut Children>) -> bool {
        if self.flags & rf::PLAYING == 0 {
            return self.bounds.replace(Bounds::idle(self.idle_position));
        }
        if self.flags & rf::LIVE != 0 {
            let count = self.step(def, cx.time_delta, cx, children);
            self.measure(count, |m| m.pos.x.is_finite() && m.pos.y.is_finite() && m.pos.z.is_finite());
            if !self.time_is_up(def, cx.time_delta) {
                self.end_if_empty(count);
            }
            return true;
        }

        self.pending = self.pending.wrapping_add(ms as i32);
        let (time, step_ms) = (self.pending as u32, (def.u_step as f32 * cx.update_coeff) as i64 as u32);
        // steps of no length: the C++ divides by zero
        let steps = time.checked_div(step_ms).unwrap_or(0);
        if steps != 0 {
            self.pending = (time % step_ms) as i32;
        }
        let dt = def.f_step * cx.update_coeff;
        // three steps at most, so that the game does not crawl after loading
        for _ in 0..(steps as i32).clamp(0, 3) {
            if self.time_is_up(def, dt) {
                break;
            }
            let count = self.step(def, dt, cx, children.as_deref_mut());
            // what is on screen gets its drawn position from the renderer, which smooths it
            if count != 0 && !cx.world.in_view(self.bounds.center, self.bounds.radius) {
                for m in &mut self.pool.particles[..count] {
                    (m.pos_i, m.rot_i, m.vel_i, m.size_i) = (m.pos, m.rot, m.vel, m.size);
                }
            }
            self.measure(count, |_| true);
            if self.end_if_empty(count) {
                break;
            }
        }
        steps != 0
    }
}

/// `CParticleEffect`: one effect, playing or not.
pub struct EffectRun {
    library: Arc<Library>,
    /// Which effect of the library this is.
    index: usize,
    id: u64,
    state: State,
}

static LAST_ID: AtomicU64 = AtomicU64::new(0);

impl EffectRun {
    /// `model_CreatePE`
    pub fn new(library: &Arc<Library>, name: &Name) -> Result<EffectRun, Fault> {
        let index = library.find_effect(name_bytes(name)).ok_or_else(|| Fault::Unknown(name.clone()))?;
        let def = &library.effects[index];
        let list = ActionList::load(&def.actions).map_err(|_| Fault::BadActions(def.name.clone()))?;
        let state = State {
            pool: Effect::new(def.max_particles as u32),
            list,
            flags: 0,
            time_left: if def.flags & df::TIME_LIMIT != 0 { def.time_limit } else { 0.0 },
            pending: 0,
            idle_position: Vec3::default(),
            xform: Matrix::IDENTITY,
            bounds: Bounds::default(),
        };
        Ok(EffectRun { library: library.clone(), index, id: LAST_ID.fetch_add(1, Ordering::Relaxed) + 1, state })
    }

    pub fn def(&self) -> &EffectDef {
        &self.library.effects[self.index]
    }

    /// Not 0, and never used for another one. Children change places; this tells them apart.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Where [`def`](EffectRun::def) is in the library.
    pub fn index(&self) -> usize {
        self.index
    }

    /// See [`run_flags`].
    pub fn flags(&self) -> u8 {
        self.state.flags
    }

    pub fn is_playing(&self) -> bool {
        self.state.flags & rf::PLAYING != 0
    }

    pub fn set_hud(&mut self, on: bool) {
        set_flag(&mut self.state.flags, rf::HUD, on);
    }

    pub fn set_live(&mut self, on: bool) {
        set_flag(&mut self.state.flags, rf::LIVE, on);
    }

    pub fn xform(&self) -> &Matrix {
        &self.state.xform
    }

    pub fn bounds(&self) -> &Bounds {
        &self.state.bounds
    }

    pub fn particles(&self) -> &[Particle] {
        self.state.pool.particles()
    }

    pub fn particles_mut(&mut self) -> &mut [Particle] {
        self.state.pool.particles_mut()
    }

    /// `GetTimeLimit`: in seconds, negative for an effect that never ends.
    pub fn time_limit(&self) -> f32 {
        let def = self.def();
        if def.flags & df::TIME_LIMIT != 0 {
            def.time_limit
        } else {
            -1.0
        }
    }

    pub fn play(&mut self) {
        self.state.flags = self.state.flags & !rf::DEFERRED_STOP | rf::PLAYING;
        self.state.list.play();
    }

    /// Stops. If `deferred`, the particles there are live out their lives first.
    pub fn stop(&mut self, deferred: bool) {
        self.state.stop(deferred);
    }

    /// `UpdateParent`: moves what the effect belongs to. With `xform` the particles move along,
    /// without it only the places where they appear and the forces on them do.
    pub fn update_parent(&mut self, m: &Matrix, velocity: Vec3, xform: bool) {
        set_flag(&mut self.state.flags, rf::XFORM, xform);
        if xform {
            self.state.xform = *m;
        } else {
            self.state.idle_position = m.row(3);
            self.state.list.transform(m, velocity);
        }
    }

    /// `OnFrame`: `ms` milliseconds have passed. Returns false if that made no difference to what the
    /// renderer reads: many frames are shorter than a step.
    pub fn frame<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>) -> bool {
        self.frame_with(ms, cx, None)
    }

    fn frame_with<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>, children: Option<&mut Children>) -> bool {
        self.state.frame(&self.library.effects[self.index], ms, cx, children)
    }

    /// The velocity of `particle`, going by its last step and the length of a step of this effect.
    fn velocity_of(&self, particle: &Particle, time: StepTime) -> Vec3 {
        let step = if self.state.flags & rf::LIVE != 0 { time.time_delta } else { self.def().f_step * time.update_coeff };
        let way = particle.pos - particle.pos_b;
        v3(way.x / step, way.y / step, way.z / step)
    }
}

// ---------------------------------------------------------------------------------------------
// Groups

/// What decides the length of a step.
#[derive(Clone, Copy)]
struct StepTime {
    update_coeff: f32,
    time_delta: f32,
}

/// What a child effect takes over from the effect that starts it.
struct Emitter {
    flags: u8,
    xform: Matrix,
}

/// Listens to the births and deaths of an effect.
struct Births<'a> {
    def: &'a EffectDef,
    emitter: Emitter,
    /// For an effect of a group.
    children: Option<(&'a mut Children, StepTime)>,
}

impl Events for Births<'_> {
    fn birth(&mut self, particle: &mut Particle, _index: usize, dice: &mut dyn Dice) {
        choose_frame(self.def, particle, dice);
        if let Some((children, time)) = &mut self.children {
            if children.def().flags & gf::ON_BIRTH_CHILD != 0 {
                children.start_free(|d| &d.on_birth, &self.emitter, particle, *time);
            }
            if children.def().flags & gf::ON_PLAY_CHILD != 0 {
                children.start_related(&self.emitter, particle, *time);
            }
        }
    }

    fn death(&mut self, particle: &mut Particle, index: usize) {
        if let Some((children, time)) = &mut self.children {
            if children.def().flags & gf::ON_PLAY_CHILD != 0 {
                children.stop_related(index);
            }
            if children.def().flags & gf::ON_DEAD_CHILD != 0 {
                children.start_free(|d| &d.on_dead, &self.emitter, particle, *time);
            }
        }
    }
}

struct Child {
    run: EffectRun,
    /// In `_children_destroy`: goes at the next [`GroupRun::remove_finished`].
    finished: bool,
}

impl Child {
    /// Runs a frame, and adds to `bounds` if still playing afterwards.
    fn frame<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>, bounds: &mut Bounds, changed: &mut bool) -> bool {
        *changed |= self.run.frame(ms, cx);
        let playing = self.run.is_playing();
        if playing {
            bounds.merge(self.run.bounds());
        }
        playing
    }
}

/// The child effects of one effect of a group.
struct Children {
    library: Arc<Library>,
    group: usize,
    /// Which effect of the group.
    index: usize,
    /// `_children_related`: one for each particle, which it follows, in the order of the
    /// particles. (After a stop that is not deferred there can be more, until they are removed.)
    related: Vec<Child>,
    /// `_children_free`: those that belong to no particle.
    free: Vec<Child>,
    /// `DelayDeleteChilds` is registered.
    remove_finished: bool,
    fault: Option<Fault>,
}

impl Children {
    fn def(&self) -> &GroupEffect {
        &self.library.groups[self.group].effects[self.index]
    }

    /// A new effect, playing where `particle` is.
    fn start(
        &self,
        name: impl Fn(&GroupEffect) -> &Name,
        may_loop: bool,
        emitter: &Emitter,
        particle: &Particle,
        time: StepTime,
    ) -> Result<Child, Fault> {
        let name = name(self.def());
        let mut run = EffectRun::new(&self.library, name)?;
        run.set_hud(emitter.flags & rf::HUD != 0);
        if !may_loop && run.time_limit() < 0.0 {
            return Err(Fault::Looped(name.clone()));
        }
        let mut velocity = run.velocity_of(particle, time);
        let mut m = Matrix::IDENTITY;
        if emitter.flags & rf::XFORM != 0 {
            m = emitter.xform;
            velocity = m.dir(velocity);
        }
        run.play();
        run.update_parent(&m.moved_to(m.point(particle.pos)), velocity, false);
        Ok(Child { run, finished: false })
    }

    /// `StartRelatedChild`
    fn start_related(&mut self, emitter: &Emitter, particle: &Particle, time: StepTime) {
        match self.start(|d| &d.on_play, true, emitter, particle, time) {
            Ok(child) => self.related.push(child),
            Err(fault) => self.fault = Some(fault),
        }
    }

    /// `StartFreeChild`
    fn start_free(&mut self, name: impl Fn(&GroupEffect) -> &Name, emitter: &Emitter, particle: &Particle, time: StepTime) {
        match self.start(name, false, emitter, particle, time) {
            Ok(child) => self.free.push(child),
            Err(fault) => self.fault = Some(fault),
        }
    }

    /// `StopRelatedChild`: the child of a particle that is gone. The last one takes its place, as
    /// the last particle takes that of the dead one.
    fn stop_related(&mut self, index: usize) {
        // there is none only after a fault
        if index < self.related.len() {
            let mut child = self.related.swap_remove(index);
            child.run.stop(true);
            self.free.push(child);
        }
    }

    fn stop(&mut self, deferred: bool) {
        for child in self.related.iter_mut().chain(&mut self.free) {
            child.run.stop(deferred);
            child.finished |= !deferred;
        }
    }
}

/// What an effect is to the group it runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// `_effect`: from the list of the group. An effect on its own has this role too.
    Own,
    /// `_children_related`: follows a particle.
    Related,
    /// `_children_free`
    Free,
}

/// `SItem`: one effect of a group.
struct Item {
    effect: EffectRun,
    children: Children,
}

impl Item {
    /// `SItem::OnFrame`. Returns whether anything is still playing.
    fn frame<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>, bounds: &mut Bounds, changed: &mut bool) -> bool {
        let Item { effect, children } = self;
        *changed |= effect.frame_with(ms, cx, Some(children));
        let mut playing = effect.is_playing();
        let flags = children.def().flags;
        if playing {
            bounds.merge(effect.bounds());
            if flags & gf::ON_PLAY_CHILD != 0 && !name_bytes(&children.def().on_play).is_empty() {
                let time = StepTime { update_coeff: cx.update_coeff, time_delta: cx.time_delta };
                for (particle, child) in effect.particles().iter().zip(&mut children.related) {
                    let velocity = child.run.velocity_of(particle, time);
                    child.run.update_parent(&Matrix::IDENTITY.moved_to(particle.pos), velocity, false);
                }
            }
        }
        for child in &mut children.related {
            if child.frame(ms, cx, bounds, changed) {
                playing = true;
            } else if flags & gf::ON_PLAY_CHILD_REWIND != 0 {
                child.run.play();
                *changed = true;
            }
        }
        for child in &mut children.free {
            if child.frame(ms, cx, bounds, changed) {
                playing = true;
            } else {
                child.finished = true;
            }
        }
        // finished related ones wait until there are free ones, as in C++
        if !children.free.is_empty() && children.related.iter().chain(&children.free).any(|c| c.finished) {
            children.remove_finished = true;
        }
        playing
    }

    fn runs_mut(&mut self) -> impl Iterator<Item = (Role, &mut EffectRun)> {
        let related = self.children.related.iter_mut().map(|c| (Role::Related, &mut c.run));
        let free = self.children.free.iter_mut().map(|c| (Role::Free, &mut c.run));
        std::iter::once((Role::Own, &mut self.effect)).chain(related).chain(free)
    }

    fn particle_count(&self) -> usize {
        let children = self.children.related.iter().chain(&self.children.free);
        self.effect.particles().len() + children.map(|c| c.run.particles().len()).sum::<usize>()
    }
}

/// `CParticleGroup`: one group, playing or not.
pub struct GroupRun {
    library: Arc<Library>,
    index: usize,
    /// One for each effect of the definition.
    items: Vec<Item>,
    /// Only `PLAYING` and `DEFERRED_STOP`.
    flags: u8,
    /// Seconds since [`play`](GroupRun::play).
    time: f32,
    idle_position: Vec3,
    bounds: Bounds,
}

impl GroupRun {
    pub fn new(library: &Arc<Library>, name: &Name) -> Result<GroupRun, Fault> {
        let group = library.find_group(name_bytes(name)).ok_or_else(|| Fault::Unknown(name.clone()))?;
        let item = |(index, e): (usize, &GroupEffect)| {
            let children = Children {
                library: library.clone(),
                group,
                index,
                related: Vec::new(),
                free: Vec::new(),
                remove_finished: false,
                fault: None,
            };
            Ok(Item { effect: EffectRun::new(library, &e.effect)?, children })
        };
        Ok(GroupRun {
            library: library.clone(),
            index: group,
            items: library.groups[group].effects.iter().enumerate().map(item).collect::<Result<_, _>>()?,
            flags: 0,
            time: 0.0,
            idle_position: Vec3::default(),
            bounds: Bounds::default(),
        })
    }

    pub fn def(&self) -> &GroupDef {
        &self.library.groups[self.index]
    }

    pub fn is_playing(&self) -> bool {
        self.flags & rf::PLAYING != 0
    }

    pub fn bounds(&self) -> &Bounds {
        &self.bounds
    }

    /// Every effect there is, in the order the renderer goes through them: each effect of the group,
    /// followed by its children. The number is that of the effect in the group.
    pub fn runs_mut(&mut self) -> impl Iterator<Item = (usize, Role, &mut EffectRun)> {
        self.items.iter_mut().enumerate().flat_map(|(i, item)| item.runs_mut().map(move |(role, run)| (i, role, run)))
    }

    pub fn particle_count(&self) -> usize {
        self.items.iter().map(Item::particle_count).sum()
    }

    /// The group's own effects, without children.
    pub fn effects(&self) -> impl Iterator<Item = &EffectRun> {
        self.items.iter().map(|i| &i.effect)
    }

    /// Changes the group's own effects. Children take over HUD mode when they start, live mode never.
    pub fn effects_mut(&mut self) -> impl Iterator<Item = &mut EffectRun> {
        self.items.iter_mut().map(|i| &mut i.effect)
    }

    /// Starts the clock. The effects follow in [`frame`](GroupRun::frame), when it is their time.
    pub fn play(&mut self) {
        self.time = 0.0;
        self.flags = self.flags & !rf::DEFERRED_STOP | rf::PLAYING;
    }

    pub fn stop(&mut self, deferred: bool) {
        if deferred {
            self.flags |= rf::DEFERRED_STOP;
        } else {
            self.flags &= !rf::PLAYING;
        }
        for item in &mut self.items {
            item.effect.stop(deferred);
            item.children.stop(deferred);
        }
    }

    /// `UpdateParent`. Children stay where they are, or follow their particle.
    pub fn update_parent(&mut self, m: &Matrix, velocity: Vec3, xform: bool) {
        self.idle_position = m.row(3);
        for effect in self.effects_mut() {
            effect.update_parent(m, velocity, xform);
        }
    }

    /// `OnFrame`: `ms` milliseconds have passed.
    ///
    /// Returns whether it may have changed anything that the renderer reads, or the last fault, after
    /// which the group is not what the files ask for. The C++ would not have come back from it.
    pub fn frame<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>) -> Result<bool, Fault> {
        if !self.is_playing() {
            return Ok(self.bounds.replace(Bounds::idle(self.idle_position)));
        }
        let mut changed = false;
        let dt = ms as f32 / 1000.0;
        let (from, to) = (self.time, self.time + dt);
        let passes = |t: f32| from <= t && to >= t;
        let def = &self.library.groups[self.index];
        for (e, item) in def.effects.iter().zip(&mut self.items) {
            if e.flags & gf::ENABLED == 0 {
                continue;
            }
            if item.effect.is_playing() {
                if passes(e.time1) {
                    let deferred = e.flags & gf::DEFERRED_STOP != 0;
                    item.effect.stop(deferred);
                    item.children.stop(deferred);
                    changed = true;
                }
            } else if self.flags & rf::DEFERRED_STOP == 0 && passes(e.time0) {
                item.effect.play();
                changed = true;
            }
        }

        self.time = to;
        let time_limit = def.time_limit;
        if time_limit > 0.0 && self.time > time_limit && self.flags & rf::DEFERRED_STOP == 0 {
            self.stop(true);
            changed = true;
        }

        let mut playing = false;
        let mut bounds = Bounds::default();
        for item in &mut self.items {
            playing |= item.frame(ms, cx, &mut bounds, &mut changed);
        }
        if self.flags & rf::DEFERRED_STOP != 0 && !playing {
            self.flags &= !(rf::PLAYING | rf::DEFERRED_STOP);
            changed = true;
        }
        if bounds.is_valid() {
            bounds.fit_sphere();
            changed |= self.bounds.replace(bounds);
        }
        self.items.iter_mut().filter_map(|i| i.children.fault.take()).last().map_or(Ok(changed), Err)
    }

    /// Whether [`remove_finished`](GroupRun::remove_finished) has anything to do. The C++ registers
    /// `DelayDeleteChilds` with `Device.seqParallelBeforRender` then.
    pub fn has_finished(&self) -> bool {
        self.items.iter().any(|i| i.children.remove_finished)
    }

    /// `DelayDeleteChilds`: frees child effects that have finished. The renderer must not be using
    /// them. Until then they still count: one that is to be rewound may even start again.
    pub fn remove_finished(&mut self) {
        for c in self.items.iter_mut().map(|i| &mut i.children) {
            if std::mem::take(&mut c.remove_finished) {
                c.related.retain(|child| !child.finished);
                c.free.retain(|child| !child.finished);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Either

/// `IParticleCustom`: an effect or a group.
// the few hundred there are at a time live behind a pointer each
#[allow(clippy::large_enum_variant)]
pub enum System {
    Effect(EffectRun),
    Group(GroupRun),
}

impl System {
    /// `model_CreateParticles`: an effect, or if there is none of that name, a group.
    pub fn new(library: &Arc<Library>, name: &Name) -> Result<System, Fault> {
        if library.find_effect(name_bytes(name)).is_some() {
            EffectRun::new(library, name).map(System::Effect)
        } else {
            GroupRun::new(library, name).map(System::Group)
        }
    }

    pub fn library(&self) -> &Library {
        match self {
            System::Effect(e) => &e.library,
            System::Group(g) => &g.library,
        }
    }

    pub fn play(&mut self) {
        match self {
            System::Effect(e) => e.play(),
            System::Group(g) => g.play(),
        }
    }

    pub fn stop(&mut self, deferred: bool) {
        match self {
            System::Effect(e) => e.stop(deferred),
            System::Group(g) => g.stop(deferred),
        }
    }

    pub fn is_playing(&self) -> bool {
        match self {
            System::Effect(e) => e.is_playing(),
            System::Group(g) => g.is_playing(),
        }
    }

    pub fn update_parent(&mut self, m: &Matrix, velocity: Vec3, xform: bool) {
        match self {
            System::Effect(e) => e.update_parent(m, velocity, xform),
            System::Group(g) => g.update_parent(m, velocity, xform),
        }
    }

    /// See [`GroupRun::frame`].
    pub fn frame<D: Dice>(&mut self, ms: u32, cx: &mut FrameContext<D>) -> Result<bool, Fault> {
        match self {
            System::Effect(e) => Ok(e.frame(ms, cx)),
            System::Group(g) => g.frame(ms, cx),
        }
    }

    pub fn has_finished(&self) -> bool {
        matches!(self, System::Group(g) if g.has_finished())
    }

    pub fn remove_finished(&mut self) {
        if let System::Group(g) = self {
            g.remove_finished();
        }
    }

    pub fn bounds(&self) -> &Bounds {
        match self {
            System::Effect(e) => e.bounds(),
            System::Group(g) => g.bounds(),
        }
    }

    /// `GetTimeLimit`: `IsLooped` if negative.
    pub fn time_limit(&self) -> f32 {
        match self {
            System::Effect(e) => e.time_limit(),
            System::Group(g) => g.def().time_limit,
        }
    }

    fn set(&mut self, set: impl Fn(&mut EffectRun)) {
        match self {
            System::Effect(e) => set(e),
            System::Group(g) => g.effects_mut().for_each(set),
        }
    }

    pub fn set_hud(&mut self, on: bool) {
        self.set(|e| e.set_hud(on));
    }

    pub fn set_live(&mut self, on: bool) {
        self.set(|e| e.set_live(on));
    }

    /// `GetHudMode` and `GetLiveUpdate`: the flags `HUD` and `LIVE`. A group answers for its first
    /// effect.
    pub fn mode(&self) -> u8 {
        let first = match self {
            System::Effect(e) => Some(e),
            System::Group(g) => g.effects().next(),
        };
        first.map_or(0, |e| e.flags() & (rf::HUD | rf::LIVE))
    }

    /// Calls `visit` for everything there is to draw, in the order of `GetVisuals`: the number of the
    /// effect in the group, what this one is to it, and the running effect.
    /// The renderer changes the particles: it moves the drawn position towards the real one.
    pub fn for_each_run(&mut self, mut visit: impl FnMut(usize, Role, &mut EffectRun)) {
        match self {
            System::Effect(e) => visit(0, Role::Own, e),
            System::Group(g) => g.runs_mut().for_each(|(i, role, run)| visit(i, role, run)),
        }
    }

    /// `ParticlesCount`
    pub fn particle_count(&self) -> usize {
        match self {
            System::Effect(e) => e.particles().len(),
            System::Group(g) => g.particle_count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{chunk, source, TestDice};
    use super::*;

    /// A floor at height 0, and nothing on screen.
    struct Floor;

    impl World for Floor {
        fn ray_pick(&mut self, start: Vec3, dir: Vec3, range: f32, _objects: bool) -> Option<Hit> {
            let range_to_floor = -start.y / dir.y;
            let triangle = Some([v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0), v3(1.0, 0.0, 0.0)]);
            (dir.y < 0.0 && range_to_floor <= range).then_some(Hit { range: range_to_floor, triangle })
        }
        fn in_view(&mut self, _center: Vec3, _radius: f32) -> bool {
            false
        }
    }

    fn name(s: &str) -> Name {
        Some(std::ffi::CString::new(s).unwrap())
    }

    fn effect(called: &str, rate: f32, flags: u32) -> EffectDef {
        EffectDef { name: name(called), actions: chunk(&[source(rate)]), max_particles: 4, flags, time_limit: 0.05, ..Default::default() }
    }

    fn library(on_play: &str) -> Arc<Library> {
        let mut library = Library::default();
        library.effects = vec![effect("child", 0.0, df::TIME_LIMIT), effect("loop", 1000.0, 0)];
        library.groups = vec![GroupDef {
            name: name("group"),
            time_limit: 0.1,
            effects: vec![GroupEffect {
                flags: gf::ENABLED | gf::DEFERRED_STOP | gf::ON_PLAY_CHILD,
                effect: name("loop"),
                on_play: name(on_play),
                time1: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        }];
        Arc::new(library)
    }

    fn frame(system: &mut System, ms: u32) -> Result<bool, Fault> {
        let mut cx = FrameContext {
            dice: &mut TestDice { random: 1, crt: 1 },
            world: &mut Floor,
            order: DrawOrder::default(),
            update_coeff: 1.0,
            noise: &OnceLock::new(),
            time_delta: ms as f32 / 1000.0,
        };
        system.frame(ms, &mut cx)
    }

    #[test]
    fn an_effect_runs_in_fixed_steps_until_its_time_is_up() {
        let mut s = System::new(&library("child"), &name("child")).unwrap();
        s.play();
        for (ms, playing) in [(32, true), (1, true), (33, true), (33, false)] {
            frame(&mut s, ms).unwrap();
            assert_eq!(s.is_playing(), playing);
        }
    }

    #[test]
    fn a_group_gives_every_particle_its_child() {
        let mut s = System::new(&library("child"), &name("group")).unwrap();
        s.play();
        frame(&mut s, 33).unwrap();
        let mut runs = 0;
        s.for_each_run(|_, _, _| runs += 1);
        assert_eq!((runs, s.particle_count()), (5, 4));
        assert_eq!((s.time_limit(), s.bounds().min), (0.1, v3(-1.0, 1.0, -1.0)));
        s.stop(false);
        frame(&mut s, 33).unwrap();
        assert!(!s.is_playing() && s.particle_count() == 0);
    }

    #[test]
    fn missing_effects_are_reported() {
        let mut s = System::new(&library("nothing"), &name("group")).unwrap();
        s.play();
        assert_eq!(frame(&mut s, 33), Err(Fault::Unknown(name("nothing"))));
        assert_eq!(System::new(&library(""), &None).err(), Some(Fault::Unknown(None)));
    }

    #[test]
    fn particles_bounce_off_what_they_hit() {
        let def = EffectDef { collide_resilience: 0.5, ..Default::default() };
        let mut pool = Effect::new(1);
        pool.count = 1;
        pool.particles[0] =
            Particle { pos: v3(0.0, -1.0, 0.0), pos_b: v3(0.0, 1.0, 0.0), vel: v3(3.0, -2.0, 0.0), ..Default::default() };
        collide(&def, &mut pool, 1.0, &mut Floor, &mut super::super::NoEvents);
        assert_eq!((pool.particles[0].vel, pool.particles[0].pos), (v3(3.0, 1.0, 0.0), v3(3.0, 2.0, 0.0)));
    }
}
