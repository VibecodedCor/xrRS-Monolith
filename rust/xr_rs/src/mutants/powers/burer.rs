//! Burers: the wave that one sends, its shield, and how it takes the strength of the actor: `CBurer`

use crate::handles::Sound;
use crate::math::Vec3;
use crate::mutants::body::direction_to;
use crate::mutants::controls::host::{Place, Somebody};
use crate::mutants::kind::{Call, Deed, Shown};
use crate::mutants::settings::{self, change, take_count, FromScript};
use crate::rules::{questions, Game};
use core::cell::Cell;
use core::ffi::c_void;

/// `SBurerWave`
#[repr(C)]
struct Wave {
    from: Cell<Vec3>,
    place: Cell<Vec3>,
    to: Cell<Vec3>,
    /// When it moved last
    moved: Cell<u32>,
    /// `CEntityAlive`, or null
    whom: Cell<*const c_void>,
    goes_on: Cell<bool>,
}

/// `SBurer`
#[repr(C)]
pub struct Burer {
    settings: Cell<settings::Burer>,
    wave: Wave,
    last_hit_frame: Cell<u32>,
    pub(in crate::mutants) scanned: Cell<u32>,
    pub(crate) is_shielded: Cell<bool>,
    /// By a script: at once, or when it would send one anyway
    pub(crate) wave_is_forced: Cell<bool>,
    pub(crate) wave_is_asked: Cell<bool>,
}

/// What scripts change
impl Burer {
    pub(crate) fn set_wave(&self, [cooldown, min_dist, max_dist, speed, radius, hit_power]: [f32; 6]) {
        change(&self.settings, |all| {
            let wave = &mut all.gravi;
            wave.cooldown.take(cooldown);
            wave.min_dist.take(min_dist);
            wave.max_dist.take(max_dist);
            wave.speed.take(speed);
            wave.radius.take(radius);
            wave.hit_power.take(hit_power);
        });
    }

    pub(crate) fn set_lifting(&self, most_things: i32, [find_radius, min_distance, max_distance, fly_speed]: [f32; 4]) {
        change(&self.settings, |all| {
            take_count(&mut all.most_things, most_things);
            all.find_radius.take(find_radius);
            all.min_distance.take(min_distance);
            all.max_distance.take(max_distance);
            all.fly_speed.take(fly_speed);
        });
    }

    pub(crate) fn set_shield(&self, cooldown: f32, time: f32) {
        change(&self.settings, |all| {
            all.shield_cooldown.take(cooldown);
            all.shield_time.take(time);
        });
    }
}

questions! {
    /// `EBurerAsk`: the strength of the actor
    pub enum BurerAsk {
        IsGod,
        HasWeapon,
        /// Of the weapon (float)
        Weight,
        /// Of the actor (float)
        Power,
        /// By so much (float)
        Tire,
        MayDropWeapon,
        /// So fast (float)
        LoosenWeapon,
        DropWeapon,
        LetGo,
    }
}

type Host<'a> = Game<'a, BurerAsk>;

/// `EPushed`: what C++ knows about a thing that something could push
pub(in crate::mutants) mod thing {
    pub const IS_SOLID: u32 = 1;
    pub const IS_FOR_QUEST: u32 = 1 << 1;
    /// Something else than the mutant itself
    pub const IS_OTHER: u32 = 1 << 2;

    pub fn is_pushed(what: u32) -> bool {
        what & (IS_SOLID | IS_FOR_QUEST) == IS_SOLID
    }
}

/// `EBurerHit`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blow {
    Lands,
    Sparks,
    IsHeldOff,
}

impl Wave {
    /// None: it is over. False: it has not moved yet.
    fn next(&self, now: u32, speed: f32, step: f32) -> Option<(Vec3, bool)> {
        let (from, place, to) = (self.from.get(), self.place.get(), self.to.get());
        if from.distance_to(place) > from.distance_to(to) {
            return None;
        }
        let distance = now.wrapping_sub(self.moved.get()) as f32 * speed / 1000.0;
        if distance < step {
            return Some((place, false));
        }
        Some((place.mad(to.sub(place).normalize(), distance), true))
    }
}

impl Burer {
    pub(in crate::mutants) fn settings(&self) -> settings::Burer {
        self.settings.get()
    }

    /// `Load`
    pub(in crate::mutants) fn load(&self, settings: settings::Burer) {
        self.settings.set(settings);
        self.wave_is_forced.set(false);
        self.wave_is_asked.set(false);
    }

    /// `reinit`
    pub(in crate::mutants) fn begins(&self) {
        self.is_shielded.set(false);
        self.scanned.set(0);
    }

    /// `send_wave`: half a metre above the ground on both ends
    pub(in crate::mutants) fn send_wave(&self, whom: Somebody, call: &Call) {
        let above = |v: Vec3| Vec3::new(v.x, v.y + 0.5, v.z);
        let wave = &self.wave;
        wave.from.set(above(call.host.place()));
        wave.place.set(wave.from.get());
        wave.to.set(above(call.host.place_of(Place::Feet, whom)));
        wave.moved.set(call.host.now);
        wave.whom.set(whom);
        wave.goes_on.set(true);
    }

    pub(in crate::mutants) fn wave_begins_at(&self) -> Vec3 {
        self.wave.from.get()
    }

    /// `UpdateGraviObject`: the wave goes on until it is near its target or at its end, and pushes everything on its way.
    pub(in crate::mutants) fn update_wave(&self, call: &Call, sound: &Sound) {
        let wave = &self.wave;
        if !wave.goes_on.get() {
            return;
        }
        let whom = wave.whom.get();
        if whom.is_null() || call.is_about(Deed::IsGone, whom) {
            wave.goes_on.set(false);
            return;
        }
        let settings = self.settings.get();
        let gravi = settings.gravi;
        let Some((place, moves)) = wave.next(call.host.now, gravi.speed, gravi.step) else {
            wave.goes_on.set(false);
            return;
        };
        if !moves {
            return;
        }
        let way = direction_to(place, call.host.place_of(Place::Middle, whom), 0.0);
        if call.ray_to(whom, place, way, gravi.step) < gravi.step && call.is_about(Deed::IsSeen, whom) {
            call.about(Deed::Strike, gravi.hit_power.to_bits(), gravi.impulse_to_enemy.to_bits(), whom);
            wave.goes_on.set(false);
            return;
        }
        wave.place.set(place);
        wave.moved.set(call.host.now);
        call.shows(settings.wave_particles, place, way, Shown::OnceThere).leave();
        for i in 0..call.at(Deed::Look, gravi.radius.to_bits(), 0, place) {
            if thing::is_pushed(call.ask(Deed::Thing, i, 0)) {
                call.push(i, place, 0.0, gravi.impulse_to_objects);
            }
        }
        let above = Vec3::new(place.x, place.y + 0.5, place.z);
        if sound.plays() {
            sound.move_to(&above);
        } else {
            sound.play_at(&above, 0);
        }
    }

    /// `StaminaHit`: heavy weapons tire the actor more, until it drops them.
    pub(in crate::mutants) fn tire(&self, game: Host) {
        if game.is(BurerAsk::IsGod) || !game.is(BurerAsk::HasWeapon) {
            return;
        }
        let s = self.settings.get();
        let hit = game.float(BurerAsk::Weight) * s.weight_to_stamina_hit;
        let drops = game.float(BurerAsk::Power) < hit * s.weapon_drop_stamina;
        game.act(BurerAsk::Tire, hit.to_bits());
        if drops && game.is(BurerAsk::MayDropWeapon) {
            game.act(BurerAsk::LoosenWeapon, s.weapon_drop_speed.to_bits());
            if !game.is(BurerAsk::DropWeapon) {
                game.act(BurerAsk::LetGo, 0);
            }
        }
    }

    /// `Hit`: the shield sparks once in a frame.
    pub(in crate::mutants) fn is_hit(&self, by_bullet: bool, frame: u32) -> Blow {
        let is_new = self.last_hit_frame.replace(frame) != frame;
        if !self.is_shielded.get() {
            Blow::Lands
        } else if by_bullet && is_new {
            Blow::Sparks
        } else {
            Blow::IsHeldOff
        }
    }
}

/// The weapon flies up and never down.
pub(in crate::mutants) fn drop_velocity(dir: Vec3, speed: f32) -> Vec3 {
    let up = if dir.y < 0.0 { -dir.y } else { dir.y };
    Vec3::new(dir.x, up, dir.z).normalize().mul(speed)
}

// ---- C interface: src/xrGame/ai/monsters/burer/burer.cpp ---------------------------------

