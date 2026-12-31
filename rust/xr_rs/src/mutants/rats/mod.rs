//! Rats, from `src/xrGame/ai/monsters/rats`. They have a machine of their own and are no `CBaseMonster`.
//!
//! - `mind`: what a rat thinks, its morale, its home, its group and its squad
//! - `running`: how it moves in each frame
//! - `small`: what it hears, bites, eats and looks like
//!
//! - `face`: what happens to it from its birth to its end
//! - `world`: what its body, its voice and its group do for it
//!
//! A [`Rat`] is the whole of one. The game knows it by `CAI_Rat` in `src/xrGame/ai/monsters/rat.h`.

pub(crate) mod face;
mod mind;
mod running;
mod small;
mod world;

use super::beast::{game, Who};
use super::controls::ffi::Turned;
use super::settings;
use crate::alive::Being;
use crate::condition::Condition;
use crate::math::Vec3;
use crate::navigation::game_graph::terrain_fits;
use crate::navigation::paths::Way;
use crate::navigation::steering_ffi::CNpc;
use crate::npc_memory::mind::Mind as Memory;
use crate::object::Object;
use crate::rules::living::Present;
use crate::whole::Me;
use core::cell::{Cell, RefCell};
use core::ffi::{c_void, CStr};
use core::ptr::null;

/// What the server knows of a rat
#[derive(Clone, Copy, Debug, Default)]
struct Spawn {
    // Its speeds
    slow: f32,
    fast: f32,
    attack: f32,
    pursuit: f32,
    home_radius: f32,
    bite: f32,
    bite_interval: u32,
    attack_distance: f32,
    attack_angle: f32,
    /// Of an attack to succeed
    luck: f32,
    morale_success: f32,
    morale_death: f32,
    morale_fear: f32,
    morale_restore: f32,
    morale_interval: u32,
    morale_least: f32,
    morale_most: f32,
    morale_normal: f32,
    /// How often an active one thinks
    active_min: u32,
    active_max: u32,
}

/// What a rat knows and is about to do
#[derive(Clone, Copy, Debug)]
struct Own {
    /// Who made the last sound that counts, and when. That one may be gone if the sound is older than its last thought.
    source: Who,
    heard_at: u32,
    home: Vec3,
    hpb: Vec3,
    speed: f32,

    heard: u32,
    loudness: f32,
    /// Its goals are around here
    start: Vec3,
    goal: Vec3,
    variation: Vec3,
    /// Where it goes in this frame, and where it was before
    next: Vec3,
    before: Vec3,
    drift: f32,
    pitch_ahead: f32,
    turn_speed: f32,
    goal_time: f32,
    goal_delta: f32,
    // When something happened
    queried: u32,
    recoiled: u32,
    morale_at: u32,
    no_way_at: u32,
    rebuilt_at: u32,
    bitten_at: u32,
    moves_home_at: u32,
    squad_count: u32,
    path_at: u32,
    /// Where it was on the map of the game, and where it goes
    here: u32,
    there: u32,
    last_state: u32,
    pose: u32,
    attack: Attack,
    is_dead: bool,
    is_active: bool,
    bites: bool,
    adjusts: bool,
    is_straight: bool,
    turns_round: bool,
    is_stuck: bool,
    rebuilds: bool,
    on_path: bool,
}

/// `ERatAction`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Attack {
    None,
    Begins,
    Ends,
}

const NONE: u32 = u32::MAX;

impl Own {
    fn new() -> Own {
        Own {
            home: Vec3::ZERO,
            hpb: Vec3::ZERO,
            speed: 0.0,
            heard_at: 0,
            source: null(),
            heard: 0,
            loudness: 0.0,
            start: Vec3::ZERO,
            goal: Vec3::ZERO,
            variation: Vec3::ZERO,
            next: Vec3::ZERO,
            before: Vec3::ZERO,
            drift: 0.0,
            pitch_ahead: 0.0,
            turn_speed: 0.0,
            goal_time: 0.0,
            goal_delta: 0.0,
            queried: 0,
            recoiled: 0,
            morale_at: 0,
            no_way_at: 0,
            rebuilt_at: 0,
            bitten_at: 0,
            moves_home_at: 0,
            squad_count: NONE,
            path_at: NONE,
            here: 0,
            there: 0,
            last_state: NONE,
            pose: NONE,
            attack: Attack::None,
            is_dead: false,
            is_active: false,
            bites: false,
            adjusts: false,
            is_straight: false,
            turns_round: false,
            is_stuck: false,
            rebuilds: false,
            on_path: false,
        }
    }
}

/// What the classes around it have of it. It is there as long as the rat.
#[derive(Clone, Copy)]
struct Links {
    being: *mut Being,
    condition: *mut Condition,
    /// Where it may go
    zones: *const CNpc,
    memory: *const Memory,
    present: *const Present,
    movement: *const crate::navigation::movement::Movement,
    turned: *const Turned,
    voice: *const crate::game_sound::voices::Player,
}

/// `CGroupHierarchyHolder` from `m_dwLastActionTime` on
#[repr(C)]
struct Group {
    acted_at: Cell<u32>,
    last_action: Cell<u32>,
    active: Cell<u32>,
    alive: Cell<u32>,
}

/// The last hit, for the body that it gets when it is dead
#[derive(Clone, Copy)]
struct Fall {
    impulse: f32,
    place: Vec3,
    dir: Vec3,
    kind: u32,
    /// Of the body
    mass: f32,
}

/// `CAI_Rat`
pub struct Rat {
    /// In the game, with the C++ class of it
    thing: Me,
    object: Object,
    links: Cell<Option<Links>>,
    settings: Cell<settings::Rat>,
    spawn: Cell<Spawn>,
    own: Cell<Own>,
    /// What it does now is the last one
    states: RefCell<Vec<u32>>,
    /// Of a script, where it goes on and on
    path: Cell<*const Way>,
    poses: Cell<[u32; small::POSES]>,
    fall: Cell<Fall>,
}

/// How a rat stands, and what it knows of others
#[derive(Clone, Copy, Debug)]
struct Body {
    // Also answers
    at: Vec3,
    to_yaw: f32,
    to_pitch: f32,
    /// How fast its body turns
    now_speed: f32,
    morale: f32,

    ahead: Vec3,
    yaw: f32,
    pitch: f32,
    now: u32,
    thought_at: u32,
    dt: f32,
    is_alive: bool,
    enemy: Vec3,
    has_enemy: bool,
    enemy_lives: bool,
    /// Who made the last sound, if it is new
    is_source_foreign: bool,
}

/// A rat while it decides something
struct Mind<'a> {
    s: settings::Rat,
    k: Spawn,
    o: Own,
    b: Body,
    rat: &'a Rat,
}

impl Rat {
    /// `init`: some of it only
    fn starts(&self, goal: Vec3) {
        self.own.set(Own {
            attack: Attack::None,
            bites: false,
            queried: 0,
            goal,
            hpb: Vec3::ZERO,
            drift: 0.0,
            goal_time: 0.0,
            source: null(),
            heard_at: 0,
            heard: 0,
            is_stuck: false,
            morale_at: 0,
            is_active: false,
            bitten_at: 0,
            adjusts: false,
            is_straight: false,
            turns_round: false,
            no_way_at: 0,
            rebuilds: false,
            squad_count: NONE,
            path_at: NONE,
            pose: NONE,
            ..self.own.get()
        });
    }

    /// `init_state_manager`, after `init`
    fn wakes(&self) {
        self.states.replace(vec![mind::state::FREE_ACTIVE]);
        self.own.set(Own { attack: Attack::Ends, last_state: NONE, ..self.own.get() });
    }

    // ---- what it has in the game

    fn me(&self) -> Who {
        self.object.address()
    }
    fn links(&self) -> Links {
        self.links.get().expect("a rat has its parts from the beginning")
    }
    unsafe fn is_alive(&self) -> bool {
        (*self.links().condition).health > 0.0
    }
    unsafe fn enemy(&self) -> Option<Object> {
        Object::new((*self.links().memory).shown.enemy.get() as *mut c_void)
    }
    unsafe fn cell(&self) -> u32 {
        (*self.object.stands_on()).cell
    }
    /// How many of the kinds of terrain that it likes fit this one
    unsafe fn likes(&self, terrain: [u8; 4]) -> usize {
        let liked = (*self.links().movement).terrains();
        liked.iter().filter(|mask| terrain_fits(core::array::from_fn(|i| mask.0.at(i)), terrain)).count()
    }
    unsafe fn body(&self) -> Body {
        let links = self.links();
        let (place, turned, present) = (self.object.place(), &*links.turned, &*links.present);
        let mut body = Body {
            at: place.c,
            to_yaw: turned.wanted[0].get(),
            to_pitch: turned.wanted[1].get(),
            now_speed: present.speed.get(),
            morale: (*links.being).morale,
            ahead: place.k,
            yaw: turned.now[0].get(),
            pitch: turned.now[1].get(),
            now: game().now(),
            thought_at: present.thought_at.get(),
            dt: present.thinks_for.get(),
            is_alive: self.is_alive(),
            enemy: Vec3::ZERO,
            has_enemy: false,
            enemy_lives: false,
            is_source_foreign: false,
        };
        if let Some(enemy) = self.enemy() {
            body.has_enemy = true;
            body.enemy_lives = game().life_of(enemy.address()).is_some_and(|life| life.is_alive());
            body.enemy = enemy.position();
        }
        let own = self.own.get();
        // Whoever made an older sound may be gone.
        if own.heard_at >= body.thought_at && !own.source.is_null() {
            body.is_source_foreign = game().life_of(own.source).is_some_and(|life| (*life.being).team != (*links.being).team);
        }
        body
    }

    /// What it decides counts when it is done.
    unsafe fn decides<T>(&self, f: impl FnOnce(&mut Mind) -> T) -> T {
        let mut mind = Mind { s: self.settings.get(), k: self.spawn.get(), o: self.own.get(), b: self.body(), rat: self };
        let result = f(&mut mind);
        self.own.set(mind.o);
        let links = self.links();
        let turned = &*links.turned;
        turned.wanted[0].set(mind.b.to_yaw);
        turned.wanted[1].set(mind.b.to_pitch);
        (*links.present).speed.set(mind.b.now_speed);
        (*links.being).morale = mind.b.morale;
        result
    }
}

/// `vfNormalizeSafe`: towards x if there is no direction
fn direction(v: Vec3) -> Vec3 {
    let size = v.magnitude();
    if size > crate::math::EPS_L {
        Vec3::new(v.x / size, v.y / size, v.z / size)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_direction_is_x() {
        assert_eq!(direction(Vec3::ZERO), Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(direction(Vec3::new(0.0, 0.0, -4.0)), Vec3::new(0.0, 0.0, -1.0));
    }
}
