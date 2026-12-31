//! How the gun of a car or of the helicopter shoots: its bullets, what is seen of them and what is heard. When it shoots is told by whoever
//! has it. `CShootingObject`, as far as vehicles are one, and `CVehicleGun`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::world::Shot;
use crate::bullet::{random_dir, Force};
use crate::bullet_list::Shot as Bullet;
use crate::configs::shared;
use crate::math::crt::rand;
use crate::engine_device::data;
use crate::game_sound::calls::Who;
use crate::game_sound::ffi as sounds;
use crate::game_sound::weapon::{Item, Sounds};
use crate::items::flash::{at, Flash, MUZZLE};
use crate::items::boxes;
use crate::items::magazine::Cartridge;
use crate::items::numbers::{Numbers, ShotNames};
use crate::math::{Matrix, Vec3};
use crate::object::Object;
use crate::shooting::shell_seen;
use crate::shots::shoot;
use crate::weather_config::Section;
use crate::whole::{self, everybody, Me};
use core::ffi::CStr;
use core::ptr::null;

/// `ALife::eHitTypeFireWound`
const FIRE_WOUND: u32 = 8;
/// `ESoundTypes`
const SHOOTING: u32 = 0x8000_0000 | 0x0020_0000;
const EXPLODING: u32 = 0x0000_0100;
/// Nobody who shoots from there is the player: `difficulty`
const HARDEST: usize = 3;

pub struct Trigger {
    whose: Object,
    is_car: bool,
    numbers: Numbers,
    names: ShotNames,
    flash: Flash,
    round: Cartridge,
    works: bool,
    /// Seconds to its next bullet
    waits: f32,
    /// Where the fire is, and how the muzzle is turned. They move with the vehicle.
    from: *const Vec3,
    muzzle: *const Matrix,
    /// Of a car: that of a shot
    shot: Item,
    /// Of the helicopter
    sounds: Sounds,
}

// SAFETY of all of these: the vehicle is there as long as this, which is a part of it, and only the main thread works on it.
impl Trigger {
    pub unsafe fn new(of: Me, is_car: bool) -> Trigger {
        Trigger {
            whose: of.object,
            is_car,
            numbers: Numbers::default(),
            names: ShotNames::default(),
            flash: Flash::new(),
            round: Cartridge::NONE,
            works: false,
            waits: 0.0,
            from: null(),
            muzzle: null(),
            shot: Item::default(),
            sounds: Sounds::default(),
        }
    }

    /// `from` and `muzzle` stay where they are as long as this is used. All below only after this
    pub unsafe fn load(&mut self, section: &CStr, from: *const Vec3, muzzle: *const Matrix) {
        (self.from, self.muzzle) = (from, muzzle);
        let config = whole::config();
        let lines = Section::new(&config, section);
        self.numbers.read_shots(&lines);
        self.numbers.read_shooting(&lines, &mut self.names);
        if self.is_car {
            sounds::xr_rs_hand_sound_load(&mut self.shot, section.as_ptr(), c"snd_shoot".as_ptr(), SHOOTING as i32);
        } else {
            for (line, name, heard) in
                [(c"snd_shoot", c"sndShoot", SHOOTING), (c"snd_shoot_rocket", c"sndRocket", SHOOTING), (c"explode_sound", c"sndExplode", EXPLODING)]
            {
                let settings = core::mem::zeroed();
                sounds::xr_rs_hand_sounds_load(&mut self.sounds, settings, section.as_ptr(), line.as_ptr(), name.as_ptr(), false, heard as i32);
            }
        }
        let ammunition = lines.ask_text(c"ammo_class", true).unwrap_or_default();
        self.round = boxes::cartridge(shared(ammunition.to_bytes()).c_text(), 0, 1.0);
    }

    unsafe fn place(&self, from: Vec3) -> Matrix {
        at(&*self.muzzle, from)
    }

    /// Whether it has the light that a shot makes
    pub unsafe fn have_light(&mut self, on: bool) {
        if on {
            self.flash.make_light();
        } else {
            self.flash.drop_light();
            self.flame_goes();
        }
    }

    /// `StopFlameParticles`
    fn flame_goes(&mut self) {
        if !self.names.flame.is_empty() {
            self.flash.flame_goes(MUZZLE);
        }
    }

    pub fn works(&self) -> bool {
        self.works
    }

    /// `FireStart` and `FireEnd`
    pub fn work(&mut self, on: bool) {
        self.works = on;
        if !on {
            self.flame_goes();
        }
    }

    /// The fire at its muzzle and the light of it go on.
    pub unsafe fn glow(&mut self) {
        if !self.names.flame.is_empty() && self.flash.burns(MUZZLE) {
            let place = self.place(*self.from);
            self.flash.move_flame(MUZZLE, &place);
        }
        self.flash.fades(&mut self.numbers.light, (*data()).time.delta);
    }

    /// `RenderLight`
    pub unsafe fn draw(&self) {
        if self.flash.shines(&self.numbers.light) {
            self.flash.show_light(&self.numbers.light, &*self.from);
        }
    }

    pub unsafe fn shoot(&mut self, shot: &Shot) {
        self.fire_bullet(shot);
        let place = self.place(shot.from);
        let puff = |name: &CStr| {
            if !name.is_empty() {
                self.flash.puff(name, &place, None, false, true);
            }
        };
        puff(&self.names.shot);
        if self.numbers.has_light {
            self.flash.lights_up(&mut self.numbers.light, (*data()).frame, everybody().random());
        }
        if !self.names.flame.is_empty() {
            let fire = self.place(*self.from);
            self.flash.flares(MUZZLE, &self.names.flame, &fire, false, true);
        }
        if !self.names.smoke.is_empty() {
            self.flash.puff(&self.names.smoke, &place, None, false, true);
        }
        let camera = (*data()).numbers.position;
        if shot.has_shells && !self.names.shells.is_empty() && shell_seen(&camera, &shot.from) {
            self.flash.puff(&self.names.shells, &place, Some(&Vec3::ZERO), false, true);
        }
    }

    /// `FireBullet`
    unsafe fn fire_bullet(&self, shot: &Shot) {
        let n = &self.numbers;
        let dice = if n.spread / 3.0 == 0.0 { 0 } else { rand() };
        let dir = random_dir(shot.dir, n.spread, &mut *everybody().random_unlocked(), dice);
        let by = &n.silencer_now;
        shoot(&mut Bullet {
            pos: shot.from,
            dir,
            speed: n.bullet_speed * by.bullet_speed,
            force: Force { power: n.power[HARDEST] * by.power, impulse: n.impulse * by.impulse },
            distance: n.distance,
            air_resistance: n.air_resistance,
            hit_type: FIRE_WOUND,
            number: shot.number,
            id: 0,
            frame: 0,
            time: 0,
            parent: shot.owner,
            weapon: self.whose.id(),
            material: self.round.material,
            cartridge_flags: self.round.flags,
            one_tracer_in_five: self.round.one_tracer_in_five != 0,
            sends_hit: true,
            aimed: false,
            is_silenced: false,
            shows_silenced: false,
            section: self.round.section,
            numbers: &self.round.numbers,
        });
    }

    /// One of the sounds of the helicopter, or that of a shot of a car
    pub unsafe fn play(&mut self, name: Option<&CStr>, at: &Vec3) {
        let heard = sounds::Heard { place: *at, who: Who(self.whose.address()), in_hand: false, looped: false, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 1.0 };
        match name {
            Some(name) => sounds::xr_rs_hand_sounds_play(&mut self.sounds, name.as_ptr(), &heard),
            None => sounds::xr_rs_hand_sound_play(&mut self.shot, &heard),
        }
    }

    /// Seconds to its next bullet
    pub fn next(&mut self) -> *mut f32 {
        &raw mut self.waits
    }

    /// Seconds between two bullets
    pub fn pause(&self) -> f32 {
        self.numbers.shot_time
    }

    pub fn set_spread(&mut self, to: f32) {
        self.numbers.spread = to;
    }
}

impl Drop for Trigger {
    fn drop(&mut self) {
        sounds::xr_rs_hand_sound_free(Box::new(core::mem::take(&mut self.shot)));
        sounds::xr_rs_hand_sounds_free(Box::new(core::mem::take(&mut self.sounds)));
    }
}
