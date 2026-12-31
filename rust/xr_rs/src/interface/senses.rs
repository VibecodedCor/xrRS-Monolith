//! What the HUD remembers of the player's state (`CUIHudStatesWnd`): how strong each zone is felt and how far, how far
//! health had fallen when its bar blinked last. And how well the player is protected, for the bars of the inventory
//! (`ui_actor_state_wnd`).
//!
//! The C++ asks the player, the clothes and the zones, and shows the answers. The rules are in [`super::hud`].

use super::hud::{danger, fade, is_felt, sticks, stronger, tick, vital, wound_light, zone_of, Danger, Near, Tick, ZONES};

/// How far a detector hears zones of a kind it does not know
const UNKNOWN_REACH: f32 = 5.0;

/// Kept by the window with the bars
#[derive(Clone, Copy, Default)]
pub struct Senses {
    /// Health when its bar blinked last, and how much it has to change to do so again
    last_health: f32,
    blink: f32,
    /// The radiation in the player and what the place adds
    radiation: f32,
    radiation_here: f32,
    /// For each kind of zone: how strong it is felt now, how far it reaches, from which power on it harms
    power: [f32; ZONES],
    reach: [f32; ZONES],
    limit: [f32; ZONES],
    farthest: f32,
    /// The frame in which the zones were felt last
    frame: u32,
}

const _: () = assert!(size_of::<Zone>() == 28 && size_of::<Clothes>() == 36 && size_of::<Player>() == 168);

/// A zone nearby, as C++ hands it over
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Zone {
    pub hit: u32,
    pub dist: f32,
    pub radius: f32,
    pub power: f32,
    pub fast: f32,
    pub slow: f32,
    pub since: f32,
}

impl Senses {
    pub fn new(blink: f32) -> Self {
        Senses { blink: blink.clamp(0.0, 1.0), reach: [1.0; ZONES], ..Default::default() }
    }

    /// From the detector's section.
    pub fn set_zone(&mut self, zone: usize, reach: f32, limit: f32) {
        let reach = if reach <= 0.0 { 1.0 } else { reach };
        self.reach[zone] = reach;
        self.limit[zone] = limit;
        if self.farthest < reach {
            self.farthest = reach;
        }
    }

    /// How far the detectors hear
    pub fn farthest(&self) -> f32 {
        self.farthest
    }
    /// The radiation that the place adds
    pub fn here(&self) -> f32 {
        self.radiation_here
    }

    pub fn forget(&mut self) {
        self.power = [0.0; ZONES];
    }

    /// What the bar of health shows, and if it blinks.
    pub fn health(&mut self, health: f32) -> (f32, bool) {
        let blinks = is_felt(health, self.last_health, self.blink);
        if blinks {
            self.last_health = health;
        }
        (vital(health, false), blinks)
    }

    /// If the zones were not felt in this frame yet.
    pub fn is_new(&mut self, frame: u32) -> bool {
        core::mem::replace(&mut self.frame, frame) != frame
    }

    /// `harm` comes from the ground the player stands on, `most` is the most there can be.
    pub fn radiation(&mut self, radiation: f32, harm: f32, most: f32) {
        self.radiation = radiation;
        self.power[0] = stronger(self.power[0], harm / most);
        self.radiation_here = self.power[0];
    }

    pub fn fade(&mut self, dt: f32) {
        for power in &mut self.power {
            *power = fade(*power, dt);
        }
    }

    /// A zone is near: it is felt, and the detector may tick.
    pub fn feel(&mut self, zone: &Zone, dt: f32) -> Tick {
        let kind = zone_of(zone.hit) as usize;
        let is_known = kind < ZONES;
        if is_known {
            self.power[kind] = stronger(self.power[kind], zone.power);
        }
        let Zone { dist, radius, power, fast, slow, since, .. } = *zone;
        let reach = if is_known { self.reach[kind] } else { UNKNOWN_REACH };
        tick(&Near { dist, radius, reach, power, fast, slow, since, is_known: is_known as u32 }, dt)
    }

    /// The light of a zone. `faked`: the power that a script gives, as a part of `most`.
    pub fn danger(&self, zone: usize, faked: Option<f32>, protection: f32, most: f32) -> Danger {
        danger(faked.unwrap_or(self.power[zone]), protection, self.limit[zone], most, faked.is_some())
    }
}

// ---- the bars of the inventory ----

/// How many sticks the bars have
const HEALTH_STICKS: f32 = 55.0;
const SHIELD_STICKS: f32 = 31.0;

/// What a suit or a helmet holds off. All 0: none is worn
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Clothes {
    /// Fire, radiation, chemicals, mind, wounds, electricity
    pub of: [f32; 6],
    /// Against bullets, at the body and at the head
    pub body: f32,
    pub head: f32,
    pub condition: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Player {
    pub health: f32,
    pub bleeding: f32,
    pub radiation: f32,
    pub suit: Clothes,
    pub helmet: Clothes,
    /// As in [`Clothes::of`]: medicine, artefacts, and the most there can be
    pub medicine: [f32; 6],
    pub belt: [f32; 6],
    pub most: [f32; 6],
    pub most_bullets: f32,
    pub rest: f32,
    pub most_rest: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Shown {
    pub health: f32,
    /// As in [`Clothes::of`]
    pub shields: [f32; 6],
    pub bullets: f32,
    pub rest: f32,
    /// 0: out, 1: green, 2: yellow, 3: red
    pub bleeding: u32,
    pub radiation: u32,
}

/// `ui_actor_state_wnd::UpdateActorInfo`
pub fn shown(p: &Player) -> Shown {
    let shield = |i: usize| sticks(p.medicine[i] + p.suit.of[i] + p.helmet.of[i] + p.belt[i], p.most[i], SHIELD_STICKS);
    let bullets = 0.0 + p.suit.body * p.suit.condition + p.suit.head * p.suit.condition + p.helmet.head * p.helmet.condition;
    Shown {
        health: sticks(p.health, 1.0, HEALTH_STICKS),
        shields: core::array::from_fn(shield),
        bullets: sticks(bullets, p.most_bullets, SHIELD_STICKS),
        rest: sticks(p.rest, p.most_rest, SHIELD_STICKS),
        bleeding: wound_light(p.bleeding),
        radiation: wound_light(p.radiation),
    }
}
