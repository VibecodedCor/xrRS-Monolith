//! The flames that a poltergeist lights around the actor: `CPolterFlame`

use super::ghost::Ghost;
use super::{fades, is_over};
use crate::handles::{Particles, Sound};
use crate::math::{Vec3, PI, PI_MUL_2};
use crate::mutants::controls::host::Ask;
use crate::mutants::kind::{noise, sound, Call, Deed, Player, Shown};
use crate::mutants::settings;
use core::cell::{Cell, RefCell};

/// `SFlame::EState`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Prepares,
    Fires,
    Stops,
}

struct Flame {
    /// While it burns
    fire: Option<Particles>,
    sound: Sound,
    place: Vec3,
    dir: Vec3,
    /// When this state began, and when it has hit somebody last
    since: u32,
    last_hit: u32,
    state: State,
}

pub struct Flames {
    settings: settings::Flame,
    /// When the last one began
    began: Cell<u32>,
    list: RefCell<Vec<Flame>>,
}

impl Flames {
    pub fn new(settings: settings::Flame) -> Flames {
        Flames { settings, began: 0.into(), list: RefCell::default() }
    }

    /// `select_state`
    fn enter(&self, i: usize, state: State, call: &Call) {
        let s = &self.settings;
        let mut list = self.list.borrow_mut();
        let Some(flame) = list.get_mut(i) else { return };
        flame.state = state;
        flame.since = call.host.now;
        let show = |name, shown| call.shows(name, flame.place, flame.dir, shown);
        match state {
            State::Prepares => {
                // SAFETY: that is the poltergeist.
                unsafe { flame.sound.play_from(call.me, &flame.place, 0) };
                show(s.prepare_particles, Shown::Once).leave();
            }
            State::Fires => flame.fire = Some(show(s.fire_particles, Shown::Stays)),
            State::Stops => {
                let fire = flame.fire.take();
                drop(fire);
                show(s.stop_particles, Shown::Once).leave();
            }
        }
    }

    /// `update_schedule`: goes on with all of them, and lights another one if the actor is noticed near by.
    pub fn update(&self, ghost: &Ghost, call: &Call) {
        let (s, now) = (&self.settings, call.host.now);
        let mut i = 0;
        loop {
            let Some((state, since, last_hit)) = self.list.borrow().get(i).map(|f| (f.state, f.since, f.last_hit)) else {
                break;
            };
            match state {
                State::Prepares if is_over(since, s.fire_delay, now) => self.enter(i, State::Fires, call),
                State::Fires if is_over(since, s.fire_time, now) => self.enter(i, State::Stops, call),
                State::Fires if is_over(last_hit, s.hit_delay, now) => self.burn(i, call),
                State::Stops => {
                    let gone = self.list.borrow_mut().remove(i);
                    drop(gone);
                    continue;
                }
                _ => {}
            }
            i += 1;
        }

        if !call.host.is(Ask::IsAlive, 0) {
            return;
        }
        let Some(actor) = call.player() else { return };
        if self.list.borrow().len() < s.count as usize
            && !ghost.ignores_actor()
            && ghost.notices()
            && actor.place.distance_to(call.host.place()) < s.aura_radius
            && call.at(Deed::MayGoTo, 0, 0, actor.place) != 0
            && is_over(self.began.get(), s.delay, now)
        {
            self.light(&actor, call);
        }
    }

    fn burn(&self, i: usize, call: &Call) {
        let s = &self.settings;
        let Some((place, dir)) = self.list.borrow().get(i).map(|flame| (flame.place, flame.dir)) else { return };
        let Some(actor) = call.player() else { return };
        let range = call.ray_to(actor.who, place, dir, s.length);
        if range < s.length {
            call.at(Deed::Burn, fades(s.hit, range, s.length).to_bits(), 0, dir);
            if let Some(flame) = self.list.borrow_mut().get_mut(i) {
                flame.last_hit = call.host.now;
            }
        }
    }

    /// `create_flame`
    fn light(&self, actor: &Player, call: &Call) {
        let Some(place) = find_place(&self.settings, actor, call) else { return };
        let dir = actor.head.sub(place).normalize();
        let sound = sound(self.settings.sound, noise::WORLD);
        let mut list = self.list.borrow_mut();
        list.push(Flame { sound, fire: None, place, dir, since: 0, last_hit: 0, state: State::Prepares });
        let last = list.len() - 1;
        drop(list);
        self.enter(last, State::Prepares, call);
        self.began.set(call.host.now);
    }

    /// `on_destroy`
    pub fn go_out(&self) {
        for flame in self.list.take() {
            if flame.sound.plays() {
                flame.sound.stop();
            }
        }
    }
}

/// `get_valid_flame_position`: around the actor. After some sides at random it tries the one without cover.
fn find_place(s: &settings::Flame, actor: &Player, call: &Call) -> Option<Vec3> {
    const TRIES: u32 = 5;
    let on_side = |heading: f32, pitch: f32| {
        let distance = call.draw(s.min_distance, s.max_distance);
        let mut place = call.node_towards(actor.node_place.mad(Vec3::from_hp(heading, pitch).normalize(), distance))?;
        place.y += call.draw(s.min_height, s.max_height);
        Some(place)
    };
    (0..TRIES).find_map(|_| on_side(call.draw(0.0, PI_MUL_2), actor.pitch)).or_else(|| on_side(f32::from_bits(call.ask(Deed::OpenSide, 0, 0)) + PI, 0.0))
}
