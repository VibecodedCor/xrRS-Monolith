//! What a mutant does to the player who comes near: `monster_aura`

use super::super::powers::aura::{Aura, AuraAsk};
use super::super::settings;
use super::person::*;
use super::told::Told;
use super::*;
use crate::handles::{Sound, LOOPED, TWO_D};
use crate::rules::Game as Rules;

/// Scripts and C++ know them by this order.
const PSY: usize = 0;
const RADIATION: usize = 1;
const FIRE: usize = 2;
const BASE: usize = 3;

/// One of them
pub(super) struct Harm {
    pub(super) aura: Aura,
    whose: Object,
    sound: OnceCell<Sound>,
    detector: OnceCell<Sound>,
}

/// Heard in the head
const HEAD: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// `get_post_process_factor`
unsafe extern "C-unwind" fn share(harm: *const c_void) -> f32 {
    let harm = &*harm.cast::<Harm>();
    harm.aura.share(harm.distance())
}

unsafe fn player() -> Object {
    object(game().actor())
}

impl Harm {
    pub(super) fn new(whose: Object) -> Self {
        Harm { aura: Aura::none(), whose, sound: OnceCell::new(), detector: OnceCell::new() }
    }

    fn read(&self, from: &settings::Aura) {
        const AS_IT_SAYS: u32 = u32::MAX;
        self.aura.read(from);
        for (sound, name) in [(&self.sound, from.sound), (&self.detector, from.detector_sound)] {
            if !name.is_null() {
                // SAFETY: names of the config stay.
                sound.get_or_init(|| Sound::of_kind(unsafe { text(name) }, AS_IT_SAYS));
            }
        }
    }

    unsafe fn distance(&self) -> f32 {
        self.whose.position().distance_to(player().position())
    }

    /// Lets the rules act, with the game to answer.
    unsafe fn acts(&self, act: impl FnOnce(&Aura, Rules<AuraAsk>)) {
        let game = game();
        let lives = |who: Who| game.life_of(who).is_some_and(|life| life.is_alive());
        let answer = |what, a: u32, _: u32| {
            match what {
                AuraAsk::IsAlive => return lives(self.whose.address()).into(),
                AuraAsk::HasActor => return (!game.actor().is_null()).into(),
                AuraAsk::IsActorAlive => return lives(game.actor()).into(),
                AuraAsk::Distance => return self.distance().to_bits(),
                AuraAsk::Sound => {
                    if let Some(sound) = self.sound.get() {
                        if !sound.plays() {
                            sound.play_by_at(player().address(), &HEAD, LOOPED | TWO_D);
                        }
                        if sound.plays() {
                            sound.set_volume(f32::from_bits(a));
                        }
                    }
                }
                AuraAsk::StartEffect => {
                    return tints(0, self.aura.effect(), Power::Asked(share, (&raw const *self).cast()));
                }
                AuraAsk::EndEffect => {
                    tints_no_more(a);
                }
                AuraAsk::StopSounds => self.falls_silent(),
                AuraAsk::Beep => {
                    if let Some(sound) = self.detector.get() {
                        sound.play_by_at(player().address(), &HEAD, TWO_D);
                    }
                }
            }
            0
        };
        act(&self.aura, Rules(&answer));
    }

    fn falls_silent(&self) {
        [&self.sound, &self.detector].into_iter().filter_map(OnceCell::get).for_each(Sound::stop);
    }
}

impl Beast {
    pub(super) fn reads_harms(&self, auras: &[settings::Aura; 4]) {
        for (harm, from) in self.harms.iter().zip(auras) {
            harm.read(from);
        }
    }

    pub(super) unsafe fn harms(&self) {
        for which in [PSY, FIRE, BASE, RADIATION] {
            self.harms[which].acts(|aura, game| aura.update(game));
        }
    }

    /// When it dies
    pub(super) fn falls_silent(&self) {
        self.harms.iter().for_each(Harm::falls_silent);
    }

    /// When it goes. The player no longer sees them then.
    pub(super) unsafe fn harms_no_more(&self) {
        for harm in &self.harms {
            harm.acts(|aura, game| aura.end(game));
        }
    }
}

impl Told {
    /// `play_detector_sound`: seconds since the last time
    pub(crate) unsafe fn is_measured(self, passed: f32) {
        for which in [PSY, RADIATION, FIRE] {
            self.0.harms[which].acts(|aura, game| aura.detect(passed, game));
        }
    }
}

exports! {
    /// `get_psy_influence` and so on: how much it harms the player now
    fn xr_rs_beast_harm(beast: &Beast, which: u32) -> f32 {
        let harm = &beast.harms[which as usize];
        harm.aura.power(harm.distance())
    }
}
