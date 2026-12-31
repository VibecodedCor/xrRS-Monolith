//! What the artefacts on the belt, the outfit, the helmet and the backpack do for the player: what they give back in a second, how much
//! of a hit they take and how much more they let the player carry. From `CActor` (`UpdateArtefactsOnBeltAndOutfit`,
//! `HitArtefactsOnBelt`, `GetProtection_ArtefactsOnBelt`, `GetRestoreSpeed`, `get_additional_weight`).

use super::bag::{Bag, Carried, BACKPACK_SLOT, HELMET_SLOT, OUTFIT_SLOT};
use super::carried::{Artefact, Use, Worn, HITS};
use crate::actor_condition::{absorb, wear, who, Effect};
use crate::condition::Condition;
use crate::player_update::Update;

/// `EConditionRestoreType`
mod gives {
    pub const HEALTH: u32 = 0;
    pub const SATIETY: u32 = 1;
    pub const POWER: u32 = 2;
    pub const BLEEDING: u32 = 3;
    pub const RADIATION: u32 = 4;
}

impl Carried {
    fn artefact<'a>(self) -> Option<(&'a Artefact, &'a [f32; HITS], f32)> {
        // SAFETY: C++ keeps the thing, which is what it says, for as long as it is in the bag.
        unsafe {
            let thing = self.what()?;
            (thing.is == Use::Artefact).then(|| (&*thing.of.cast::<Artefact>(), &*thing.immunities, thing.condition))
        }
    }

    fn worn<'a>(self, as_what: Use) -> Option<&'a Worn> {
        // SAFETY: see above
        unsafe {
            let thing = self.what()?;
            (thing.is == as_what).then(|| &*thing.of.cast::<Worn>())
        }
    }
}

impl Bag {
    /// How well the artefacts protect from this kind of hit
    pub(crate) fn holds_off(&self, hit: u32) -> f32 {
        self.with_artefacts(0.0, |_, immunities| immunities[hit as usize])
    }

    fn artefacts<'a>(&'a self) -> impl Iterator<Item = (&'a Artefact, &'a [f32; HITS], f32)> {
        self.belt.iter().filter_map(Carried::artefact)
    }

    pub(crate) fn outfit(&self) -> Option<&Worn> {
        self.thing_in(OUTFIT_SLOT).worn(Use::Outfit)
    }

    /// `own`, and what each artefact adds by its condition
    fn with_artefacts(&self, own: f32, of: impl Fn(&Artefact, &[f32; HITS]) -> f32) -> f32 {
        self.artefacts().fold(own, |sum, (a, immunities, condition)| sum + of(a, immunities) * condition)
    }

    fn work(&self, condition: &mut Condition, flags: u32, time: f32) {
        let artefacts = self.artefacts().map(|(a, _, condition)| Effect {
            condition,
            bleeding: a.bleeding,
            health: a.health,
            power: a.power,
            satiety: a.satiety,
            radiation: a.radiation,
        });
        let effect = |w: &Worn| Effect {
            condition: 1.0,
            bleeding: w.bleeding,
            health: w.health,
            power: w.power,
            satiety: w.satiety,
            radiation: w.radiation,
        };
        let artefacts: Vec<Effect> = artefacts.collect();
        let outfit = self.outfit().map(effect);
        let helmet = self.thing_in(HELMET_SLOT).worn(Use::Helmet).map(effect);
        for a in &artefacts {
            condition.heal(a.bleeding * a.condition * time);
        }
        if outfit.is_some() || helmet.is_some() {
            condition.heal((outfit.map_or(0.0, |x| x.bleeding) + helmet.map_or(0.0, |x| x.bleeding)) * time);
        }
        wear(&mut who(condition, flags), &artefacts, outfit.as_ref(), helmet.as_ref(), time);
    }

    /// How much less an effort costs with the outfit, the helmet and the backpack: `m_fPowerLoss`
    pub fn losses(&self) -> [Option<f32>; 3] {
        let worn = [(OUTFIT_SLOT, Use::Outfit), (HELMET_SLOT, Use::Helmet), (BACKPACK_SLOT, Use::Backpack)];
        worn.map(|(slot, what)| self.thing_in(slot).worn(what).map(|w| w.power_loss))
    }

    /// `get_additional_weight`. `own`: what a medicine adds
    pub(crate) fn more_weight(&self, own: f32) -> f32 {
        let backpack = self.thing_in(BACKPACK_SLOT).worn(Use::Backpack);
        let own = [self.outfit(), backpack].into_iter().flatten().fold(own, |sum, worn| sum + worn.more_weight[0]);
        self.with_artefacts(own, |a, _| a.more_weight)
    }

    /// `CActor::MaxCarryWeight`
    pub fn most_weight(&self, own: f32) -> f32 {
        self.max_weight() + self.more_weight(own)
    }

    /// `GetRestoreSpeed`
    pub(crate) fn gives_back(&self, condition: &Condition, asleep: bool, what: u32) -> f32 {
        let change = condition.change_v(asleep);
        let Some(player) = &condition.player else { return 0.0 };
        let player = &player.actor;
        let (own, artefact, outfit): (f32, fn(&Artefact) -> f32, fn(&Worn) -> f32) = match what {
            gives::HEALTH => {
                let by_satiety = player.v_satiety_health.at(asleep) * if player.satiety > 0.0 { 1.0 } else { -1.0 };
                (change.health_restore + by_satiety, |a| a.health, |w| w.health)
            }
            gives::RADIATION => (0.0, |a| a.radiation, |w| w.radiation),
            gives::SATIETY => (player.v_satiety.at(asleep), |a| a.satiety, |w| w.satiety),
            gives::POWER => (player.v_satiety_power.at(asleep) * player.satiety, |a| a.power, |w| w.power),
            gives::BLEEDING => (change.wound_incarnation, |a| a.bleeding, |w| w.bleeding),
            _ => return 0.0,
        };
        let worn = self.outfit();
        let sum = self.with_artefacts(own, |a, _| artefact(a));
        let sum = worn.map_or(sum, |w| sum + outfit(w));
        if what == gives::POWER { sum / worn.map_or(0.5, |w| w.power_loss) } else { sum }
    }
}

// ---- for C++: `src/xrGame/xr_rs_wearing.h` ----

/// `UpdateArtefactsOnBeltAndOutfit`: all that is worn works for the time since the last time, now and then.
///
/// # Safety
/// `condition` is that of the player.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_wearing_work(bag: &Bag, update: &mut Update, condition: &mut Condition, flags: u32, dt: f32) {
    if let Some(time) = update.wear(dt) {
        bag.work(condition, flags, time);
    }
}

/// What the artefacts leave of a hit
#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_wearing_leave(bag: &Bag, power: f32, hit: u32) -> f32 {
    absorb(power, bag.artefacts().map(|(_, immunities, _)| immunities[hit as usize]))
}

