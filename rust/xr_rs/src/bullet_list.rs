//! All bullets of a level: `CBulletManager` with `SBullet::Init`, `Load`, `UpdateWorkload` and the list of what has happened to
//! them, from `src/xrGame/Level_Bullet_Manager.cpp`. How a bullet flies is in [`crate::bullet`], and what is done with
//! them in the level is in [`crate::shots`]. Scripts are called while the bullets fly, and may fire more. So nothing here is borrowed over a
//! call to the game.

use crate::area::{Found, Object};
use crate::bullet::{flags, Bullet, Force, Level, Person, Settings, World, NOT_DRAWN};
use crate::game_sound::{item, item_count};
use crate::gear::blasts::{Drawn, Trail};
use crate::items::magazine::Numbers;
use crate::math::Vec3;
use crate::mutants::settings::{if_there, needed};
use crate::weather_config::Section;
use core::ffi::c_char;
use core::mem::take;
use std::ffi::CString;

/// Only such bullets whine.
pub(crate) use crate::hit::kind::FIRE_WOUND;
/// A list of names in a config takes this much of each.
const LONGEST_NAME: usize = 4096;

/// `XrRsShot`: what a weapon knows of a bullet
#[repr(C)]
pub struct Shot {
    pub pos: Vec3,
    pub dir: Vec3,
    pub speed: f32,
    pub force: Force,
    pub distance: f32,
    pub air_resistance: f32,
    pub hit_type: u32,
    /// How many shots the weapon fired in a row
    pub number: i32,
    pub id: u32,
    pub frame: u32,
    pub time: u32,
    pub parent: u16,
    pub weapon: u16,
    /// Of the cartridge
    pub material: u16,
    pub cartridge_flags: u8,
    pub one_tracer_in_five: bool,
    pub sends_hit: bool,
    /// `aim_bullet`: the first one after a pause
    pub aimed: bool,
    /// The weapon has a silencer, and the player wants no tracers then
    pub is_silenced: bool,
    /// But this weapon shows them
    pub shows_silenced: bool,
    pub section: *const c_char,
    pub numbers: *const Numbers,
}

/// `CCartridge::cf...`
pub(crate) mod cartridge {
    pub const TRACER: u8 = 1 << 0;
    pub const RICOCHET: u8 = 1 << 1;
    pub const EXPLOSIVE: u8 = 1 << 3;
    pub const MAGNETIC_BEAM: u8 = 1 << 4;
}

/// `SBullet::Init`
pub fn fire(shot: &Shot, numbers: &Numbers) -> Bullet {
    let speed = shot.speed * numbers.speed;
    let has = |flag| shot.cartridge_flags & flag != 0;
    let mut tracer = has(cartridge::TRACER) && !(shot.one_tracer_in_five && shot.number % 5 != 0);
    if shot.is_silenced && numbers.tracer_silenced == 0 {
        tracer = shot.shows_silenced;
    }
    let flags = [
        (flags::EXPLOSIVE, has(cartridge::EXPLOSIVE)),
        (flags::ALLOW_TRACER, tracer),
        (flags::ALLOW_RICOCHET, has(cartridge::RICOCHET)),
        (flags::ALLOW_SENDHIT, shot.sends_hit),
        (flags::AIM_BULLET, shot.aimed),
        (flags::MAGNETIC_BEAM, has(cartridge::MAGNETIC_BEAM)),
    ];
    Bullet {
        init_frame: shot.frame,
        flags: flags.iter().filter(|f| f.1).map(|f| f.0).sum(),
        material: shot.material,
        pos: shot.pos,
        dir: shot.dir.normalize(),
        speed,
        parent: shot.parent,
        weapon: shot.weapon,
        cartridge: shot.section,
        id: shot.id,
        fly_dist: 0.0,
        tracer_start: shot.pos,
        start: shot.pos,
        start_velocity: shot.dir.mul(speed),
        born: shot.time,
        life: 0.0,
        turns: 0,
        force: Force { power: shot.force.power * numbers.hit, impulse: shot.force.impulse * numbers.impulse },
        air_resistance: numbers.air_resistance * shot.air_resistance,
        max_speed: speed,
        max_dist: shot.distance * numbers.distance,
        armor_piercing: numbers.armor_piercing,
        wallmark_size: numbers.mark_size,
        color: numbers.color,
        hit_type: shot.hit_type,
        whine: -1,
        target: 0,
        density_mode: 0,
        density: 0.0,
        density_begin: Vec3::ZERO,
        luck: NOT_DRAWN,
    }
}

/// `XrRsBulletEvent`: a hit, or the end of a bullet
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Event {
    /// As it was then
    pub bullet: Bullet,
    pub hit: Found,
    pub force: Force,
    pub normal: Vec3,
    pub point: Vec3,
    /// Its place in the list, if it is gone
    pub place: u32,
    pub material: u16,
    pub is_gone: bool,
    pub repeated: bool,
}

impl Event {
    /// It hits something. What that does to it comes later.
    pub fn hit(b: &Bullet, at: Vec3, hit: &Found, material: u16) -> Event {
        let force = Force { power: 0.0, impulse: 0.0 };
        Event { bullet: *b, hit: *hit, force, normal: Vec3::ZERO, point: at, place: 0, material, is_gone: false, repeated: false }
    }

    pub fn gone(b: &Bullet, place: u16) -> Event {
        let nothing = Found { object: core::ptr::null_mut(), range: 0.0, element: 0 };
        Event { place: place.into(), is_gone: true, ..Event::hit(b, Vec3::ZERO, &nothing, 0) }
    }
}

/// `XrRsTracer`: what is seen of a bullet
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Tracer {
    pub pos: Vec3,
    pub center: Vec3,
    pub dir: Vec3,
    pub length: f32,
    pub width: f32,
    pub speed: f32,
    pub parent: u16,
    pub color: u8,
}

/// What Rust holds of `CBulletManager`
#[derive(Default)]
pub struct Bullets {
    pub(crate) settings: Settings,
    tracer_width: f32,
    tracer_longest: f32,
    tracer_shortest: f32,
    /// Sounds of near misses
    pub(crate) whines: Vec<CString>,
    /// Particles of explosive rounds
    pub(crate) explosions: Vec<CString>,
    pub(crate) bullets: Vec<Bullet>,
    /// Fired while the others fly
    pub(crate) waiting: Vec<Bullet>,
    in_flight: bool,
    /// All of them were cleared away while they flew.
    cleared: bool,
    pub(crate) events: Vec<Event>,
}

impl Bullets {
    /// `Load`: `bullet_velocity_time_factor`, if the config has one
    pub fn read(&mut self, from: &Section) -> Option<f32> {
        self.tracer_width = needed(from, c"tracer_width");
        self.tracer_longest = needed(from, c"tracer_length_max");
        self.tracer_shortest = needed(from, c"tracer_length_min");
        self.settings = Settings {
            gravity: needed(from, c"gravity_const"),
            air_resistance: needed(from, c"air_resistance_k"),
            collision_energy_min: needed(from, c"collision_energy_min"),
            collision_energy_max: needed(from, c"collision_energy_max"),
            aim_distance: needed(from, c"hit_probability_max_dist"),
        };
        let factor = if_there(from, c"bullet_velocity_time_factor");
        [self.whines, self.explosions] = [c"whine_sounds", c"explode_particles"].map(|line| {
            let list = from.text(line);
            (0..item_count(list)).map(|i| CString::new(item(list, i, LONGEST_NAME)).unwrap_or_default()).collect()
        });
        factor
    }

    /// `AddBullet`
    pub fn add(&mut self, bullet: Bullet) {
        if self.in_flight { &mut self.waiting } else { &mut self.bullets }.push(bullet);
    }

    /// `Clear`
    pub fn clear(&mut self) {
        self.bullets.clear();
        self.waiting.clear();
        self.events.clear();
        self.cleared = true;
    }

    /// `net_Relcase`: an object is gone
    pub fn forget(&mut self, object: Object) {
        self.events.retain(|e| e.hit.object != object);
    }

    /// `add_fired_in_flight`: in the order in which they were fired
    fn land(&mut self) {
        self.in_flight = false;
        self.bullets.append(&mut self.waiting);
    }

    /// After the event [`Event::is_gone`]: the last one takes its place.
    pub fn remove(&mut self, place: usize) {
        if place < self.bullets.len() {
            self.bullets.swap_remove(place);
        }
    }

    /// `Render`: what is seen of a bullet
    pub fn tracer(&self, index: usize, eye: Vec3, frame: u32, shows_short: bool) -> Option<Tracer> {
        let b = self.bullets.get(index).filter(|b| b.flags & flags::ALLOW_TRACER != 0 && frame > b.init_frame)?;
        let trail = Trail {
            eye,
            at: b.pos,
            from: b.tracer_start,
            shortest: self.tracer_shortest,
            longest: self.tracer_longest,
            shows_short,
            width: self.tracer_width,
        };
        let Drawn { center, dir, length, width } = trail.drawn()?;
        Some(Tracer { pos: b.pos, center, dir, length, width, speed: b.speed, parent: b.parent, color: b.color })
    }
}

/// `UpdateWorkload`: moves all bullets on by so many milliseconds, times a factor. `fly` lets these fly for so many of them, and says what has
/// happened and whether it came to its end. The scripts that it calls may use `m` too.
///
/// # Safety
/// `m` is one that no other thread uses.
pub unsafe fn update(m: *mut Bullets, level: Level, time: u32, factor: f32, fly: impl FnOnce(&World, &mut [Bullet], u32) -> (Vec<Event>, bool)) {
    // SAFETY: each borrow of `m` ends before the game is called.
    let (mut flying, world) = unsafe {
        (*m).land(); // some are left if a script threw
        if time == 0 || (*m).bullets.is_empty() {
            return;
        }
        ((*m).in_flight, (*m).cleared) = (true, false);
        (take(&mut (*m).bullets), World { settings: (*m).settings, level })
    };
    let (mut events, done) = fly(&world, &mut flying, (time as f32 * factor) as i64 as u32);
    let m = unsafe { &mut *m };
    if !m.cleared {
        m.bullets = flying;
        m.events.append(&mut events);
    }
    if done {
        m.land();
    }
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Bullet>() == 168 && offset_of!(Bullet, whine) == 140 && offset_of!(Bullet, density) == 148);
    assert!(size_of::<Shot>() == 96 && size_of::<Event>() == 224);
    assert!(size_of::<Person>() == 84 && size_of::<Level>() == 40);
};
