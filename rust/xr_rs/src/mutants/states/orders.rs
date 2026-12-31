//! What a mutant does now: what a state has it do.

use super::Haste;
use crate::mutants::controls::{Controls, Covers, Search};
use crate::navigation::steering::Spot;
use crate::math::Vec3;

/// Which of the [`Orders`] are meant
#[rustfmt::skip]
mod bit {
    pub const ACTS: u32 = 1 << 0;
    pub const ACCELERATES: u32 = 1 << 1;
    pub const COASTS: u32 = 1 << 2;
    pub const BRAKES: u32 = 1 << 3;
    pub const GOES_TO: u32 = 1 << 4;
    pub const GOES_TO_NODE: u32 = 1 << 5;
    pub const GOES_AWAY_FROM: u32 = 1 << 6;
    pub const GOES_ANYWHERE: u32 = 1 << 7;
    pub const REBUILDS: u32 = 1 << 8;
    pub const ENDS: u32 = 1 << 9;
    pub const COVERS: u32 = 1 << 10;
    pub const COVER_PARAMS: u32 = 1 << 11;
    pub const MIN_TIME: u32 = 1 << 12;
    pub const EXTRAPOLATES: u32 = 1 << 13;
    pub const TURNED: u32 = 1 << 14;
    pub const TURNED_TO: u32 = 1 << 15;
    pub const SAYS: u32 = 1 << 16;
    pub const SAYS_ONCE: u32 = 1 << 17;
    pub const SAYS_AFTER: u32 = 1 << 18;
    pub const LOOKS_AT: u32 = 1 << 19;
    pub const PLAYS: u32 = 1 << 20;
    pub const STOPS_PLAYING: u32 = 1 << 21;
    pub const ALONE: u32 = 1 << 22;
    pub const TURNED_FIRST: u32 = 1 << 23;
}

/// All zero means nothing.
#[derive(Clone, Copy, Default)]
pub struct Orders {
    /// Which of the rest is meant
    does: u32,
    action: u32,
    spec: u32,
    accel: u32,
    braking: bool,
    sound: u32,
    sound_delay: u32,
    look: Vec3,
    look_delay: u32,
    look_aside: f32,
    animation: u32,
    variant: u32,

    // Its way
    pub(super) to: Vec3,
    node: u32,
    rebuild: u32,
    path_end: f32,
    covers: bool,
    cover: Covers,
    min_time: bool,
    extrapolate: bool,
    turned: bool,
    dir: Vec3,
}

#[derive(Clone, Copy)]
pub(super) enum Voice {
    /// The more of them there are, the less often each is heard.
    Usual,
    Once,
    /// If it was silent for so long
    After(u32),
}

impl Orders {
    pub(super) fn act(&mut self, action: u32) {
        self.act_so(action, 0);
    }

    pub(super) fn act_so(&mut self, action: u32, manner: u32) {
        self.does |= bit::ACTS;
        self.action = action;
        self.spec = manner;
    }

    pub(super) fn hurry(&mut self, haste: Haste, braking: bool) {
        self.accelerate(haste as u32);
        self.brake(braking);
    }

    pub(super) fn accelerate(&mut self, haste: u32) {
        self.does |= bit::ACCELERATES;
        self.accel = haste;
    }

    pub(super) fn brake(&mut self, braking: bool) {
        self.does |= bit::BRAKES;
        self.braking = braking;
    }

    /// Goes on without accelerating.
    pub(super) fn coast(&mut self) {
        self.does |= bit::COASTS | bit::BRAKES;
    }

    pub(super) fn go_to(&mut self, to: Vec3, node: u32) {
        self.does |= bit::GOES_TO;
        self.to = to;
        self.node = node;
    }

    pub(super) fn go_to_node(&mut self, node: u32) {
        self.does |= bit::GOES_TO_NODE;
        self.node = node;
    }

    pub(super) fn go_away(&mut self, from: Vec3) {
        self.does |= bit::GOES_AWAY_FROM;
        self.to = from;
    }

    /// On the game graph
    pub(super) fn go_anywhere(&mut self) {
        self.does |= bit::GOES_ANYWHERE;
    }

    /// How often the path is built again
    pub(super) fn rebuild(&mut self, time: u32) {
        self.does |= bit::REBUILDS;
        self.rebuild = time;
    }

    /// At which distance the path has ended
    pub(super) fn end_path(&mut self, distance: f32) {
        self.does |= bit::ENDS;
        self.path_end = distance;
    }

    pub(super) fn use_covers(&mut self, nearest: f32, farthest: f32, aside: f32, radius: f32) {
        self.does |= bit::COVERS | bit::COVER_PARAMS;
        self.covers = true;
        self.cover = Covers { nearest, farthest, aside, radius };
    }

    pub(super) fn use_no_covers(&mut self) {
        self.does |= bit::COVERS;
        self.covers = false;
    }

    pub(super) fn use_usual_covers(&mut self) {
        self.use_covers(5.0, 30.0, 1.0, 30.0);
    }

    /// `set_generic_parameters`
    pub(super) fn go_usually(&mut self) {
        self.rebuild(5000);
        self.end_path(3.0);
        self.use_usual_covers();
    }

    pub(super) fn take_min_time(&mut self, takes: bool) {
        self.does |= bit::MIN_TIME;
        self.min_time = takes;
    }

    pub(super) fn extrapolate(&mut self) {
        self.does |= bit::EXTRAPOLATES;
        self.extrapolate = true;
    }

    pub(super) fn stop_extrapolating(&mut self) {
        self.does |= bit::EXTRAPOLATES;
        self.extrapolate = false;
    }

    /// At the end of the path it looks wherever it does.
    pub(super) fn turn_nowhere(&mut self) {
        self.does |= bit::TURNED;
        self.turned = false;
    }

    pub(super) fn turn_to(&mut self, dir: Vec3) {
        self.does |= bit::TURNED | bit::TURNED_TO;
        self.turned = true;
        self.dir = dir;
    }

    pub(super) fn say(&mut self, sound: u32) {
        self.does |= bit::SAYS;
        self.sound = sound;
    }

    pub(super) fn say_once(&mut self, sound: u32) {
        self.does |= bit::SAYS_ONCE;
        self.sound = sound;
    }

    /// If it was silent for so long
    pub(super) fn say_after(&mut self, sound: u32, delay: u32) {
        self.does |= bit::SAYS_AFTER;
        self.sound = sound;
        self.sound_delay = delay;
    }

    pub(super) fn look_at(&mut self, at: Vec3, delay: u32) {
        self.look_past(at, delay, 0.0);
    }

    pub(super) fn look_past(&mut self, at: Vec3, delay: u32, aside: f32) {
        self.does |= bit::LOOKS_AT;
        self.look = at;
        self.look_delay = delay;
        self.look_aside = aside;
    }

    /// Only its head
    pub(super) fn turn_head(&mut self, to: Vec3) {
        self.look = to;
    }

    /// An animation instead of the one that goes with what it does
    pub(super) fn play(&mut self, animation: u32, variant: u32) {
        self.does |= bit::PLAYS;
        self.animation = animation;
        self.variant = variant;
    }

    /// Before it plays another one, or none
    pub(super) fn stop_playing(&mut self) {
        self.does |= bit::STOPS_PLAYING;
    }

    /// How often it may turn depends on how often the way is built: here still as before.
    pub(super) fn turn_before_rebuilding(&mut self) {
        self.does |= bit::TURNED_FIRST;
    }

    /// The state below does nothing this time.
    pub(super) fn leave_alone(&mut self) {
        self.does |= bit::ALONE;
    }

    pub(super) fn is_left_alone(&self) -> bool {
        self.does & bit::ALONE != 0
    }

    /// Where it looks
    pub(super) fn sight(&self) -> Vec3 {
        self.look
    }

    /// What it does with its body. `here` is where it is.
    pub(super) fn show(&self, controls: &Controls, now: u32, here: impl FnOnce() -> Vec3) {
        let does = |bit| self.does & bit != 0;
        if does(bit::ACTS) {
            controls.act(self.action, self.spec);
        }
        if does(bit::ACCELERATES) {
            controls.speed_up(self.accel);
        }
        if does(bit::COASTS) {
            controls.coast();
        }
        if does(bit::BRAKES) {
            controls.brake(self.braking);
        }
        if does(bit::STOPS_PLAYING) {
            controls.forget_ordered_motion();
        }
        if does(bit::PLAYS) {
            controls.order_motion(self.animation, self.variant);
        }
        if does(bit::LOOKS_AT) {
            controls.face(here(), self.look, now, self.look_delay, self.look_aside);
        }
    }

    /// What is heard of it: the sound, and how
    pub(super) fn speak(&self, mut say: impl FnMut(u32, Voice)) {
        for (bit, how) in [(bit::SAYS, Voice::Usual), (bit::SAYS_ONCE, Voice::Once), (bit::SAYS_AFTER, Voice::After(self.sound_delay))] {
            if self.does & bit != 0 {
                say(self.sound, how);
            }
        }
    }

    /// Where it goes. `place_of` a node
    pub(super) fn steer(&self, way: &Search, now: u32, place_of: impl FnOnce(u32) -> Vec3) {
        let does = |bit| self.does & bit != 0;
        let turn = || {
            if does(bit::TURNED) {
                way.turn_at_end(self.turned);
            }
            if does(bit::TURNED_TO) {
                way.turn_at_end_to(self.dir, now);
            }
        };
        if does(bit::TURNED_FIRST) {
            turn();
        }
        if does(bit::GOES_TO) {
            way.go_to(Spot { cell: self.node, place: self.to });
        }
        if does(bit::GOES_TO_NODE) {
            way.go_to(Spot { cell: self.node, place: place_of(self.node) });
        }
        if does(bit::GOES_AWAY_FROM) {
            way.flee(self.to);
        }
        if does(bit::GOES_ANYWHERE) {
            way.wander(None);
        }
        if does(bit::REBUILDS) {
            way.rebuild_after(self.rebuild);
        }
        if does(bit::ENDS) {
            way.end_within(self.path_end);
        }
        if does(bit::COVERS) {
            way.use_covers(self.covers);
        }
        if does(bit::COVER_PARAMS) {
            way.choose_covers(self.cover);
        }
        if does(bit::MIN_TIME) {
            way.hurry(self.min_time);
        }
        if does(bit::EXTRAPOLATES) {
            way.extrapolate(self.extrapolate);
        }
        if !does(bit::TURNED_FIRST) {
            turn();
        }
    }
}
