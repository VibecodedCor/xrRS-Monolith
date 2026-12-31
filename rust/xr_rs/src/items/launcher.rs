//! The rockets that are in a launcher: `CRocketLauncher`, and how `CWeaponSSRS::SyncRockets` keeps one of the right kind
//! for each round of the magazine.

use super::magazine::Ammo;
use super::rocket::{rocket_of as rocket_in, Rocket as Flying};
use crate::entities::for_game;
use crate::entities::fields::{set_own_text, AbstractFields, TemporaryFields};
use crate::entities::kinds::Kind;
use crate::game_server::events::ev;
use crate::math::{Matrix, Vec3};
use crate::mutants::settings::{if_there, needed};
use crate::object::Object;
use crate::weather_config::{Config, Section};
use crate::whole::game;
use core::ffi::{c_char, c_void, CStr};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Launcher {
    /// How fast a rocket leaves, unless its round has a speed of its own
    pub speed: f32,
    /// How many rockets are in there
    pub count: u32,
}

struct Rocket {
    thing: u64,
    id: u16,
    kind: CString,
}

/// `CRocketLauncher`
#[derive(Default)]
pub struct LauncherKept {
    pub launcher: Launcher,
    /// The last one is fired next.
    rockets: Vec<Rocket>,
    /// Kinds of rockets that are made and did not arrive yet. From here on it is for weapons with one rocket for each round.
    coming: Vec<CString>,
    /// Ids of rockets that were taken out and are not destroyed yet
    stripped: Vec<u16>,
    /// The rounds changed while rockets were on their way.
    owes: bool,
    /// So many of the rockets belong to the rounds that are loaded.
    kept: usize,
    /// The round that is looked at next
    round: usize,
    /// Rounds whose ammunition has no rocket
    without: usize,
    /// The round to be fired when the rockets were put right last
    top: Option<CString>,
    /// Ammunition without a rocket that the log does not know yet
    unknown: Vec<CString>,
}

/// Ammunition that the log knows to have no rocket
static KNOWN: Mutex<BTreeSet<CString>> = Mutex::new(BTreeSet::new());

/// The section of a round. A null name is an empty one.
fn section(name: *const c_char) -> &'static CStr {
    // SAFETY: names of rounds are shared texts of the game, which it keeps.
    if name.is_null() { c"" } else { unsafe { CStr::from_ptr(name) } }
}

/// The rocket of a kind of ammunition, none if it has none. `needed`: the config must say something, if only that.
pub fn rocket_of<'a>(ammo: &Section<'a>, needed: bool) -> Option<&'a CStr> {
    ammo.ask_text(c"fake_grenade_name", needed).filter(|name| !name.is_empty())
}

/// What `NextRocket` answers
pub const NO_ROCKET: u32 = 0;
pub const READY: u32 = 1;
pub const NOT_READY: u32 = 2;

impl LauncherKept {
    pub fn read(&mut self, from: &Section) {
        self.launcher.speed = needed(from, c"launch_speed");
    }

    /// `AttachRocket`
    pub fn put(&mut self, thing: u64, id: u16, kind: &CStr) {
        self.rockets.push(Rocket { thing, id, kind: kind.into() });
        self.launcher.count = self.rockets.len() as u32;
        if let Some(at) = self.coming.iter().position(|k| **k == *kind) {
            self.coming.remove(at);
        }
    }

    /// `DetachRocket`
    pub fn take(&mut self, thing: u64) {
        if let Some(at) = self.rockets.iter().position(|r| r.thing == thing) {
            self.rockets.remove(at);
            self.launcher.count = self.rockets.len() as u32;
        }
    }

    /// `getCurrentRocket`, 0 if there is none
    pub fn last(&self) -> u64 {
        self.rockets.last().map_or(0, |r| r.thing)
    }

    /// `dropCurrentRocket`
    pub fn drop_last(&mut self) {
        self.rockets.pop();
        self.launcher.count = self.rockets.len() as u32;
    }

    /// Was a rocket of this id taken out? It is forgotten then.
    pub fn is_stripped(&mut self, id: u16) -> bool {
        let at = self.stripped.iter().position(|&i| i == id);
        at.map(|at| self.stripped.remove(at)).is_some()
    }

    /// The rocket of a round. Ammunition without one goes to the log.
    fn rocket_for<'a>(&mut self, config: &'a Config, ammo: &'a CStr) -> Option<&'a CStr> {
        let rocket = rocket_of(&Section::new(config, ammo), false);
        if rocket.is_none() && KNOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(ammo.into()) {
            self.unknown.push(ammo.into());
        }
        rocket
    }

    /// Ammunition that the log should know to have no rocket
    pub fn unknown(&mut self) -> Option<CString> {
        self.unknown.pop()
    }

    /// Did the rounds change, so that the rockets have to follow?
    pub fn is_due(&self, ammo: &Ammo) -> bool {
        let top = ammo.rounds.last().map(|r| section(r.section));
        self.owes
            || self.rockets.len() + self.coming.len() + self.without != ammo.rounds.len()
            || (top.is_some() && top != self.top.as_deref())
    }

    /// The start of `SyncRockets`: false if it has to wait for rockets that are on their way
    pub fn begin(&mut self, config: &Config, ammo: &Ammo) -> bool {
        self.owes = !self.coming.is_empty();
        if self.owes {
            return false;
        }
        self.top = ammo.rounds.last().map(|r| section(r.section).into());
        (self.kept, self.round, self.without) = (0, 0, 0);
        for round in &ammo.rounds {
            match self.rocket_for(config, section(round.section)) {
                None => self.without += 1,
                Some(rocket) if self.rockets.get(self.kept).is_some_and(|r| *r.kind == *rocket) => self.kept += 1,
                Some(_) => break,
            }
            self.round += 1;
        }
        true
    }

    /// The next rocket that has to go, which is not in the launcher any more. 0 behind the last one
    pub fn strip(&mut self) -> u64 {
        if self.rockets.len() <= self.kept {
            return 0;
        }
        let rocket = &self.rockets[self.rockets.len() - 1];
        let thing = rocket.thing;
        self.stripped.push(rocket.id);
        self.drop_last();
        thing
    }

    /// The next rocket that has to be made, none behind the last one
    pub fn next<'a>(&mut self, config: &'a Config, ammo: &Ammo) -> Option<&'a CStr> {
        while let Some(round) = ammo.rounds.get(self.round) {
            self.round += 1;
            match self.rocket_for(config, section(round.section)) {
                None => self.without += 1,
                rocket => return rocket,
            }
        }
        None
    }

    /// A rocket is made
    pub fn is_coming(&mut self, kind: &CStr) {
        self.coming.push(kind.into());
    }

    /// `NextRocket`. There is a round in the magazine.
    pub fn next_ready(&mut self, config: &Config, ammo: &Ammo) -> u32 {
        let top = ammo.rounds.last().map_or(c"", |r| section(r.section));
        if self.rocket_for(config, top).is_none() {
            NO_ROCKET
        } else if !self.rockets.is_empty() && self.coming.is_empty() && !self.owes {
            READY
        } else {
            NOT_READY
        }
    }

    /// How fast a rocket for this ammunition leaves
    pub fn speed(&self, ammo: &Section) -> f32 {
        if_there(ammo, c"ammo_grenade_vel").unwrap_or(self.launcher.speed)
    }
}

// ---- in the level ----

/// `SpawnRocket`: the server makes one for whoever has the launcher.
pub unsafe fn spawn(holder: Object, kind: &CStr) {
    let record = holder.make_supply(kind).expect("a rocket");
    assert!(record.is(Kind::Temporary), "[{}] is no rocket", kind.to_string_lossy());
    let all = record.of::<AbstractFields>();
    set_own_text(&mut all.name_replace, c"".as_ptr());
    all.position = Vec3::ZERO;
    record.of::<TemporaryFields>().node_id = (*holder.stands_on()).cell;
    for_game::send(record.address());
}

/// `AttachRocket`: the one with this number arrives.
pub unsafe fn attach(it: *mut LauncherKept, holder: Object, id: u16) {
    let Some(thing) = game().find_any(id) else { return };
    game().hold(thing, Some(holder), false);
    if let Some(rocket) = rocket_in(Some(thing)) {
        (*rocket).owner = Some(holder.root());
        (*it).put(thing.address() as u64, id, thing.section().c_str().unwrap_or_default());
    }
}

/// `DetachRocket`
pub unsafe fn detach(it: *mut LauncherKept, id: u16, is_launched: bool) {
    let Some(thing) = game().find_any(id) else { return };
    let rocket = rocket_in(Some(thing));
    if let Some(rocket) = rocket {
        (*rocket).launched = is_launched;
    }
    game().hold(thing, None, false);
    if rocket.is_some() {
        (*it).take(thing.address() as u64);
    }
}

/// The one that is fired next
unsafe fn next_one(it: *mut LauncherKept) -> (Object, *mut Flying) {
    let thing = Object::new((*it).last() as *mut c_void);
    thing.zip(rocket_in(thing)).expect("a launcher without a rocket is fired")
}

/// `LaunchRocket`: how the next one will fly once its launcher lets go of it, and who has fired it
pub unsafe fn fire(it: *mut LauncherKept, start: &Matrix, velocity: Vec3, by: u16) {
    (*next_one(it).1).launch(start, velocity, by);
}

/// `TellLaunched`: the server hears of the next one.
pub unsafe fn tell(it: *mut LauncherKept, holder: Object) {
    let id = next_one(it).0.id();
    holder.send_event(ev::LAUNCH_ROCKET, |packet| packet.w_u16(id).expect("a number"));
}

