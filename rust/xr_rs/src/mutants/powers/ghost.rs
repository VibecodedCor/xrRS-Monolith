//! Poltergeists: how one notices the actor, hides, floats and flies along its path: `CPoltergeist`

use super::energy::Energy;
use super::flames::Flames;
use super::throws::Throws;
use super::{approach, seconds};
use crate::handles::{Particles, Sound};
use crate::math::scalar::clamp;
use crate::math::scalar::is_zero;
use crate::math::{crt, Vec3, EPS, EPS_L, EPS_S};
use crate::mutants::controls::host::Ask;
use crate::mutants::kind::{noise, sound, Call, Deed, Shown};
use crate::mutants::settings::{self, change, FromScript, Settings};
use crate::navigation::detail_path::Point;
use crate::weather_config::Section;
use core::cell::{Cell, OnceCell, RefCell};

/// `SPoltergeist`
#[repr(C)]
pub struct Ghost {
    pub(in crate::mutants) settings: Cell<settings::Poltergeist>,
    /// How high it floats over its place, and how high it will
    height: Cell<f32>,
    target_height: Cell<f32>,
    /// When it chooses another one
    next_height: Cell<u32>,
    /// On the ground, while it is hidden
    pub(in crate::mutants) place: Cell<Vec3>,
    /// How well it has noticed the actor, and when and where that was
    level: Cell<f32>,
    noticed: Cell<u32>,
    actor: Cell<Vec3>,
    /// The effect on the screen of the actor, or 0
    effect: Cell<u32>,
    last_hit_frame: Cell<u32>,
    stays_visible: Cell<bool>,
    pub(crate) ignores_actor: Cell<bool>,
}

/// What scripts change
impl Ghost {
    pub(crate) fn set_detection(&self, [near_factor, far_factor, far_range, speed_factor, loose_speed]: [f32; 5]) {
        change(&self.settings, |all| {
            all.near_factor.take(near_factor);
            all.far_factor.take(far_factor);
            all.far_range.take(far_range);
            all.speed_factor.take(speed_factor);
            all.loose_speed.take(loose_speed);
        });
    }

    /// `speed`: how fast it changes, `min_time` and `max_time`: how long it stays so high
    pub(crate) fn set_heights(&self, [min, max, speed, min_time, max_time]: [f32; 5]) {
        change(&self.settings, |all| {
            all.height_min.take(min);
            all.height_max.take(max);
            all.height_speed.take(speed);
            all.height_min_time.take(min_time);
            all.height_max_time.take(max_time);
        });
    }
}

/// `SGhostSenses`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Senses {
    pub(in crate::mutants) actor: Vec3,
    pub(in crate::mutants) place: Vec3,
    /// Of the actor
    pub(in crate::mutants) immunity: f32,
    pub(in crate::mutants) now: u32,
    /// Both are alive.
    pub(in crate::mutants) works: bool,
    pub(in crate::mutants) has_actor: bool,
}

const LOWEST: f32 = 0.3;

impl Ghost {
    /// `detected_enemy`: so well that it flies around it
    pub(in crate::mutants) fn detects(&self) -> bool {
        self.level.get() > self.settings.get().fly_around_level
    }

    /// `get_post_process_factor`
    fn seen(&self) -> f32 {
        clamp(self.level.get() / self.settings.get().success_level, 0.0, 1.0)
    }

    /// Not the opposite of [`Self::notices`] if a script or a config brings in NaN
    pub(super) fn is_unaware(&self) -> bool {
        self.level.get() < self.settings.get().success_level
    }

    pub(super) fn notices(&self) -> bool {
        self.level.get() >= self.settings.get().success_level
    }

    pub(super) fn ignores_actor(&self) -> bool {
        self.ignores_actor.get()
    }

    /// `update_detection`
    pub(in crate::mutants) fn sense(&self, call: &Call) {
        let mut senses = Senses { actor: Vec3::ZERO, place: Vec3::ZERO, immunity: 0.0, now: call.host.now, works: false, has_actor: false };
        call.tells(Deed::Senses, &mut senses);
        if !senses.works {
            self.end_effect(senses.has_actor, call);
            return;
        }
        self.notice(&senses);
        call.ask(Deed::TellSeen, self.seen().to_bits(), 0);

        // Every poltergeist has an effect of its own.
        let shows = self.level.get() > 0.01 && !self.settings.get().effect_name.is_null();
        let shown = self.effect.get() != 0;
        if shows && !shown {
            self.effect.set(call.ask(Deed::StartEffect, 0, 0));
        } else if !shows {
            self.end_effect(true, call);
        }
    }

    /// `remove_pp_effector`
    pub(in crate::mutants) fn end_effect(&self, has_actor: bool, call: &Call) {
        if self.effect.get() != 0 && has_actor {
            call.ask(Deed::EndEffect, self.effect.take(), 0);
        }
    }

    /// Whoever moves fast and close by is noticed.
    fn notice(&self, senses: &Senses) {
        let s = self.settings.get();
        let distance = senses.actor.distance_to(senses.place);
        let dt = seconds(self.noticed.replace(senses.now), senses.now);
        let mut level = self.level.get();

        if !self.ignores_actor.get() && dt > 0.0 && dt < 2.0 && distance < s.far_range {
            let far = distance / s.far_range;
            let range_factor = far * s.far_factor + (1.0 - far) * s.near_factor;
            let speed = crt::powf(1.0 + self.actor.get().distance_to(senses.actor) / dt, s.speed_factor) - 1.0;
            level += dt * 0.03 * senses.immunity * range_factor * speed;
        }
        level -= dt * s.loose_speed;
        if level < 0.0 {
            level = 0.0;
        }
        if level > s.max_level {
            level = s.max_level;
        }
        self.level.set(level);
        if dt != 0.0 {
            self.actor.set(senses.actor);
        }
    }

    /// `Hit`. Does it spark? Once in a frame, where a bullet hits it.
    pub(in crate::mutants) fn is_hit(&self, by_actor: bool, by_bullet: bool, frame: u32) -> bool {
        if by_actor {
            self.level.set(self.settings.get().max_level);
        }
        self.last_hit_frame.replace(frame) != frame && by_bullet
    }

    /// `on_activate` and `on_deactivate`: when its energy allows it
    fn change(&self, hides: bool, is_hidden: bool, hide: impl FnOnce()) {
        if self.stays_visible.get() {
            return;
        }
        if hides != is_hidden {
            hide();
        }
        if hides {
            self.height.set(LOWEST);
            self.next_height.set(0);
        }
    }

    /// `UpdateHeight`
    fn choose_height(&self, call: &Call) {
        let now = call.host.now;
        if self.next_height.get() < now {
            let s = self.settings.get();
            self.next_height.set(now.wrapping_add(call.host.number(Ask::RollBetween, s.height_min_time, s.height_max_time)));
            self.target_height.set(call.draw(s.height_min, s.height_max));
        }
    }

    fn float(&self, dt: f32) {
        self.height.set(approach(self.height.get(), self.target_height.get(), self.settings.get().height_speed, dt));
    }

    /// `Load`
    fn load(&self, settings: settings::Poltergeist) {
        self.settings.set(settings);
        self.level.set(0.0);
        self.noticed.set(0);
        self.effect.set(0);
        self.last_hit_frame.set(0);
    }

    /// `reinit`
    fn begin_again(&self, place: Vec3) {
        self.place.set(place);
        self.height.set(LOWEST);
        self.target_height.set(LOWEST);
        self.next_height.set(0);
        self.stays_visible.set(true);
        self.ignores_actor.set(false);
    }

    /// `CalculateRealPosition`
    fn real_place(&self) -> Vec3 {
        let place = self.place.get();
        Vec3::new(place.x, place.y + self.height.get(), place.z)
    }
}

/// `SGhostFlight`: along the path
#[repr(C)]
pub struct Flight {
    pub(in crate::mutants) path: *const Point,
    pub(in crate::mutants) count: u32,
    /// The point of the path that is behind it
    pub(in crate::mutants) at: u32,
    pub(in crate::mutants) speed: f32,
    /// How fast it wants to be
    pub(in crate::mutants) wanted: f32,
    pub(in crate::mutants) dt: f32,
    /// Where it really is now
    pub(in crate::mutants) place: Vec3,
    /// Or it has none
    pub(in crate::mutants) is_on_path: bool,
    pub(in crate::mutants) arrived: bool,
}

impl Flight {
    pub(in crate::mutants) fn new(path: &[Point], at: u32, speed: f32, wanted: f32, dt: f32, is_on_path: bool) -> Flight {
        Flight { path: path.as_ptr(), count: path.len() as u32, at, speed, wanted, dt, place: Vec3::ZERO, is_on_path, arrived: false }
    }

    /// `CPoltergeisMovementManager::move_along_path`. True: it has moved.
    pub(in crate::mutants) fn go(&mut self, ghost: &Ghost, path: &[Point]) -> bool {
        self.place = ghost.real_place();
        if !self.is_on_path || self.at >= (path.len() as u32).wrapping_sub(1) || is_zero(self.wanted, EPS_S) {
            self.speed = 0.0;
            return false;
        }
        if self.dt < EPS {
            return false;
        }
        let Some(place) = self.advance(ghost.place.get(), path) else {
            self.arrived = true;
            self.speed = 0.0;
            return false;
        };
        ghost.place.set(place);
        self.place = ghost.real_place();
        true
    }

    /// No physics, just along the path. None: it has arrived.
    fn advance(&mut self, mut place: Vec3, path: &[Point]) -> Option<Vec3> {
        let count = path.len() as u32;
        let point = |i: u32| path[i as usize].position;
        let whole = self.wanted * self.dt;
        let mut left = whole;

        while self.at < count.wrapping_sub(2) {
            let (here, next) = (point(self.at), point(self.at + 1));
            let passed = place.distance_to(here);
            if !(passed > here.distance_to(next) && passed > place.distance_to(next)) {
                break;
            }
            self.at += 1;
        }

        let mut target = point(self.at + 1);
        let mut way = target.sub(place);
        let mut distance = way.magnitude();
        while left > distance {
            place = target;
            left -= distance;
            self.at += 1;
            if self.at + 1 >= count {
                break;
            }
            target = point(self.at + 1);
            way = target.sub(place);
            distance = way.magnitude();
        }

        if distance < EPS_L {
            return None;
        }
        let motion = way.mul(left / distance);
        let real = (motion.magnitude() + whole - left) / self.dt;
        self.speed = 0.5 * self.wanted + 0.5 * real;
        Some(place.add(motion))
    }
}

/// `CPoltergeist`: the ghost with what it does to the actor, and what is seen and heard of it
#[repr(C)]
pub struct Haunt {
    pub(in crate::mutants) ghost: Ghost,
    energy: Energy,
    loaded: OnceCell<Loaded>,
    /// While it is hidden
    seen: RefCell<[Option<Particles>; 2]>,
}

struct Loaded {
    settings: settings::Ghost,
    sound: Sound,
    attack: Attack,
}

enum Attack {
    Burns(Flames),
    Throws(Throws),
}

impl Haunt {
    pub(in crate::mutants) fn new(ghost: Ghost, energy: Energy) -> Haunt {
        Haunt { ghost, energy, loaded: OnceCell::new(), seen: RefCell::default() }
    }

    /// `Load`
    pub(in crate::mutants) fn load(&self, from: &Section) {
        let settings = settings::Poltergeist::read(from);
        self.loaded.get_or_init(|| {
            let look = settings::Ghost::read(from);
            Loaded {
                settings: look,
                sound: sound(look.sound, noise::TALKING),
                attack: if settings.burns {
                    Attack::Burns(Flames::new(Settings::read(from)))
                } else {
                    Attack::Throws(Throws::new(Settings::read(from)))
                },
            }
        });
        self.energy.load(Settings::read(from));
        self.ghost.load(settings);
    }

    /// `reinit`: it is hidden at first.
    pub(in crate::mutants) fn begins(&self, call: &Call) {
        self.energy.begins(call.host.now);
        call.ask(Deed::Vanish, 0, 0);
        self.ghost.begin_again(call.host.place());
    }

    /// `net_Spawn`, and whenever it hides: `on_hide`
    pub(in crate::mutants) fn glimmers(&self, call: &Call) {
        let Some(own) = self.loaded.get() else { return };
        if call.host.is(Ask::IsAlive, 0) {
            let show = |name| Some(call.shows(name, call.host.place(), Vec3::new(0.0, 0.1, 0.0), Shown::Stays));
            *self.seen.borrow_mut() = [show(own.settings.hidden_particles), show(own.settings.idle_particles)];
        }
    }

    /// `UpdateCL`
    pub(in crate::mutants) fn frame(&self, call: &Call) {
        self.ghost.float(call.host.passed);
        self.seen.borrow().iter().flatten().for_each(|particles| particles.place(&call.host.form()));
    }

    /// `shedule_Update`
    pub(in crate::mutants) fn goes(&self, call: &Call) {
        let is_hidden = || call.host.mutant().is_invisible.get();
        self.energy.update(call.host.now, |on| {
            self.ghost.change(on, is_hidden(), || {
                if on {
                    self.ghost.place.set(call.host.place());
                }
                call.at(Deed::Hide, on.into(), 0, self.ghost.place.get());
                if on {
                    self.glimmers(call);
                } else {
                    self.fades();
                }
            })
        });
        if is_hidden() {
            self.ghost.choose_height(call);
        }

        let Some(own) = self.loaded.get() else { return };
        if call.host.is(Ask::IsAlive, 0) {
            let place = call.host.place();
            if own.sound.plays() {
                own.sound.move_to(&place);
            } else {
                // SAFETY: that is the poltergeist.
                unsafe { own.sound.play_from(call.me, &place, 0) };
            }
        }
        match &own.attack {
            Attack::Burns(flames) => flames.update(&self.ghost, call),
            Attack::Throws(throws) => throws.update(&self.ghost, call),
        }
    }

    /// `on_show`
    fn fades(&self) {
        let [hidden, idle] = self.seen.take();
        drop(hidden);
        drop(idle);
    }

    /// `Hit`
    pub(in crate::mutants) fn is_hit(&self, by_actor: bool, by_bullet: bool, call: &Call) {
        if self.ghost.is_hit(by_actor, by_bullet, call.frame) {
            let mut place = Vec3::ZERO;
            call.tells(Deed::TellWound, &mut place);
            if let Some(own) = self.loaded.get() {
                call.shows(own.settings.damage_particles, place, Vec3::new(0.0, 1.0, 0.0), Shown::Once).leave();
            }
        }
    }

    /// `Die`
    pub(in crate::mutants) fn dies(&self, call: &Call) {
        self.energy.stays();
        if let Some(own) = self.loaded.get() {
            let place = self.ghost.place.get();
            let place = Vec3::new(place.x, place.y + self.ghost.target_height.get(), place.z);
            call.shows(own.settings.death_particles, place, Vec3::new(0.0, 1.0, 0.0), Shown::OnceThere).leave();
        }
        let [hidden, idle] = self.seen.take();
        drop(idle);
        drop(hidden);
    }

    /// `net_Destroy`
    pub(in crate::mutants) fn leaves(&self) {
        self.energy.stays();
        if let Some(Loaded { attack: Attack::Burns(flames), .. }) = self.loaded.get() {
            flames.go_out();
        }
    }
}

// ---- C interface: src/xrGame/ai/monsters/poltergeist -------------------------------------

/// `get_post_process_factor`
#[no_mangle]
pub extern "C" fn xr_rs_mutant_ghost_seen(ghost: &Ghost) -> f32 {
    ghost.seen()
}

/// Is it so near that it is updated in every frame, seen as it is?
#[no_mangle]
pub extern "C" fn xr_rs_mutant_ghost_is_near(distance: f32) -> bool {
    distance < 85.0
}
