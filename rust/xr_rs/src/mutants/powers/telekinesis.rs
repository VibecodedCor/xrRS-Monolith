//! `CTelekinesis`, `CTelekineticObject` and `CTeleWhirlwind`: what holds things in the air and throws them. [`lifted`](super::lifted) decides
//! when, and this does it with their bodies. A burer and a poltergeist have one, and a meat grinder, whose [`Whirlwind`] says how things move.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on objects of the game, which leave when they go.

use super::lifted::{hold, lift, Host, LiftedAsk, Lifting, State, Thing};
use crate::anomalies::whirlwinds::{is_tearable, Whirlwind};
use crate::handles::{Sound, ONCE};
use crate::math::Vec3;
use crate::mutants::beast::game;
use crate::mutants::control::velocity_to;
use crate::mutants::kind::{Hits, Raising};
use crate::object::Object;
use crate::physics::hands;
use crate::physics::objects::{Own, Updated};
use crate::rules::Game;
use crate::weather_config::Section;
use core::cell::UnsafeCell;
use core::ffi::{c_char, CStr};
use core::ptr::null;

pub struct Telekinesis {
    updated: UnsafeCell<Updated>,
    pub(crate) lifting: Lifting,
    whirlwind: Option<Whirlwind>,
}

/// `CTelekineticObject`, `CTeleWhirlwindObject`
#[repr(C)]
struct Lifted {
    thing: Thing,
    hold: Option<Sound>,
    throw: Option<Sound>,
    /// It could be torn when it came.
    is_tearable: bool,
}

static OWN: Own = Own {
    tune: |who| unsafe { (*who.cast::<Telekinesis>()).run(Lifting::prepare) },
    update: |who| unsafe { (*who.cast::<Telekinesis>()).run(Lifting::advance) },
    forget: |_, _| {},
};

impl Telekinesis {
    /// It stays where it is, as the world of the physics knows it.
    fn with(whirlwind: Option<Whirlwind>) -> Box<Telekinesis> {
        let mut made = Box::new(Telekinesis { updated: Updated::of(&OWN).into(), lifting: Lifting::new(), whirlwind });
        let itself = &raw mut *made;
        made.updated.get_mut().game = itself.cast();
        made
    }

    pub(crate) fn new() -> Box<Telekinesis> {
        Telekinesis::with(None)
    }

    pub(crate) unsafe fn of_anomaly(from: &Section) -> Box<Telekinesis> {
        let mut whirlwind = Whirlwind::new();
        whirlwind.read(from);
        Telekinesis::with(Some(whirlwind))
    }

    /// What a meat grinder has
    pub(crate) fn whirlwind(&self) -> &Whirlwind {
        self.whirlwind.as_ref().expect("an anomaly that whirls")
    }

    unsafe fn run(&self, act: impl FnOnce(&Lifting, Host)) {
        let answer = |what, i, _| unsafe { self.does(what, i) };
        act(&self.lifting, Game(&answer));
    }

    unsafe fn does(&self, what: LiftedAsk, i: u32) -> u32 {
        if what == LiftedAsk::Rest {
            hands::hear_steps(self.updated.get(), false);
            return 0;
        }
        let Some(thing) = self.lifting.thing(i) else { return 0 };
        // Every thing in the list is the first member of one of these.
        let lifted = (&raw const *thing).cast_mut().cast::<Lifted>();
        match what {
            LiftedAsk::Height => return thing.object().map_or(0.0, |object| object.position().y).to_bits(),
            LiftedAsk::Turn => {
                if let Some(shell) = thing.solid() {
                    let dir = game().random().draw(Vec3::random_dir).normalize();
                    hands::hit(shell, &dir, 2.5 * hands::shell_mass(shell));
                }
            }
            LiftedAsk::Release => self.release(&*lifted),
            LiftedAsk::Raise => self.raise(&*lifted),
            LiftedAsk::Hold => self.hold(&*lifted),
            LiftedAsk::Wake => {
                if let Some(shell) = thing.object().and_then(Object::body) {
                    hands::wake(shell, true);
                }
            }
            LiftedAsk::IsGone => {
                let is_whirled = self.whirlwind.is_some();
                return thing.object().is_none_or(|object| object.goes() || !is_whirled && thing.solid().is_none()).into();
            }
            LiftedAsk::Delete => {
                let lifted = Box::from_raw(lifted);
                // They are heard to their end.
                for sound in [lifted.hold, lifted.throw].into_iter().flatten() {
                    sound.leave();
                }
            }
            LiftedAsk::Throw | LiftedAsk::Rest => {} // nobody throws them all at once
        }
        0
    }

    // ---- what happens to one of them

    unsafe fn raise(&self, it: &Lifted) {
        let game = game();
        if let Some(whirlwind) = &self.whirlwind {
            return whirlwind.raise(&it.thing, it.is_tearable, game.now(), game.random());
        }
        if let Some(shell) = it.thing.solid() {
            let up = lift(hands::part_count(shell).into(), it.thing.strength.get(), game.lifts_corpses());
            hands::pull_part(hands::part(shell, 0), &up);
            it.sounds();
        }
    }

    unsafe fn hold(&self, it: &Lifted) {
        let game = game();
        if let Some(whirlwind) = &self.whirlwind {
            return whirlwind.hold(&it.thing, game.now());
        }
        if let (Some(object), Some(shell)) = (it.thing.object(), it.thing.solid()) {
            let anywhere = || {
                let draw = || game.random().rand_f_range(-1.0, 1.0);
                Vec3::new(draw(), draw(), draw())
            };
            hands::pull_part(hands::part(shell, 0), &hold(object.position().y, it.thing.height.get(), anywhere));
            it.sounds();
        }
    }

    unsafe fn release(&self, it: &Lifted) {
        let game = game();
        if let Some(whirlwind) = &self.whirlwind {
            return whirlwind.release(&it.thing, game.now(), game.random());
        }
        if let Some(shell) = it.thing.solid() {
            hands::fall(shell, true);
            hands::hit(shell, &Vec3::new(0.0, -1.0, 0.0), 0.5 * hands::shell_mass(shell));
            it.thing.enter(State::Free, game.now());
        }
    }

    // ---- what is wanted of it

    /// `activate`. It has a body, or an anomaly takes it as it is.
    unsafe fn take(&self, who: Object, strength: f32, height: f32, time: u32, turns: bool, sounds: [*const c_char; 2]) {
        let game = game();
        let is_whirled = self.whirlwind.is_some();
        self.lifting.begin();
        let body = who.body();
        if body.is_none() && !is_whirled {
            return;
        }
        if let Some(shell) = body {
            hands::fall(shell, false);
        }
        if is_whirled {
            if self.has(who) {
                return;
            }
            if let Some(shell) = body {
                hands::resist_air(shell, 0.0, 0.0);
                hands::fall(shell, true);
            }
        }
        const AS_IT_SAYS: u32 = u32::MAX;
        let sound = |name: *const c_char| (!name.is_null()).then(|| Sound::of_kind(CStr::from_ptr(name), AS_IT_SAYS));
        let lifted = Lifted {
            thing: Thing::new(who, who.position().y + height, strength, time, turns, is_whirled),
            hold: sound(sounds[0]),
            throw: sound(sounds[1]),
            is_tearable: is_whirled && is_tearable(who),
        };
        lifted.thing.enter(State::Rises, game.now());
        self.lifting.add(Box::into_raw(Box::new(lifted)).cast());
        hands::hear_steps(self.updated.get(), true);
    }

    pub(crate) unsafe fn whirl(&self, who: Object, strength: f32, height: f32, time: u32) {
        self.take(who, strength, height, time, true, [null(); 2]);
    }

    pub(crate) unsafe fn lift(&self, who: Object, how: &Raising) {
        self.take(who, how.speed, how.height, how.time, how.rotates, [how.hold_sound.cast(), how.throw_sound.cast()]);
    }

    pub(crate) fn has(&self, who: Object) -> bool {
        self.lifting.find_who(who.address()).is_some()
    }

    /// Those in the air and those that fly
    pub(crate) fn each(&self, mut act: impl FnMut(Object)) {
        self.lifting.each(|_, thing| {
            if let Some(object) = thing.object() {
                act(object);
            }
        });
    }

    /// The first one that does not fly yet
    pub(crate) fn first(&self) -> Option<Object> {
        self.lifting.first().and_then(|i| self.lifting.thing(i)?.object())
    }

    /// `schedule_update`
    pub(crate) unsafe fn update(&self) {
        self.run(|lifting, host| lifting.update(game().now(), host));
    }

    /// Lets them all fall, or leaves them to themselves.
    pub(crate) unsafe fn end(&self, releases: bool) {
        self.run(|lifting, host| lifting.end(releases, host));
    }

    /// `deactivate`: lets that one fall
    pub(crate) unsafe fn let_down(&self, who: Object) {
        if let Some(i) = self.lifting.find_who(who.address()) {
            self.does(LiftedAsk::Release, i);
            self.run(|lifting, host| lifting.remove(i, host));
        }
    }

    /// `remove_object`: it is gone, or about to go.
    pub(crate) unsafe fn forget(&self, who: Object) {
        if let Some(i) = self.lifting.find_who(who.address()) {
            game().hits(who, None, &Hits::Usually);
            self.run(|lifting, host| lifting.remove(i, host));
        }
    }

    /// `fire_t`: brings it there in time
    pub(crate) unsafe fn throw(&self, who: Object, to: Vec3, time: f32) {
        let Some(thing) = self.lifting.find_who(who.address()).and_then(|i| self.lifting.thing(i)) else { return };
        thing.enter(State::Flies, game().now());
        if let Some(shell) = thing.solid() {
            hands::fall(shell, true);
            hands::set_speed(shell, &velocity_to(who.position(), to, time, hands::gravity()));
            let it = &*(&raw const *thing).cast::<Lifted>();
            if let Some(sound) = it.throw.as_ref().filter(|sound| sound.exists()) {
                sound.play_by_at(who.address(), &who.position(), ONCE);
            }
            if let Some(sound) = it.hold.as_ref().filter(|sound| sound.plays()) {
                sound.stop();
            }
        }
    }
}

impl Lifted {
    /// `update_hold_sound`
    unsafe fn sounds(&self) {
        if let (Some(object), Some(sound)) = (self.thing.object(), self.hold.as_ref().filter(|sound| sound.exists())) {
            if sound.plays() {
                sound.move_to(&object.position());
            } else {
                sound.play_by_at(object.address(), &object.position(), ONCE);
            }
        }
    }
}

impl Drop for Telekinesis {
    fn drop(&mut self) {
        // SAFETY: what it holds is still in the game, or has been taken from it.
        unsafe { self.end(true) }
    }
}
