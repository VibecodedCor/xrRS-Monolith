//! How NPCs rate each other, weapons and their chances. From `ef_base.h`, `ef_primary.*`, `ef_pattern.*` and
//! `ef_storage.cpp`.
//!
//! A rating is either a value that is read from somebody or something, or it was learned: that asks for a handful of
//! others, each cut into a few steps, and looks up what every pattern of those steps is worth. The learned ones come from
//! the game's `.efd` files. Whom it is about, C++ holds (`CEF_Storage`), since those are its objects.

use super::{questions, Game};
use crate::math::scalar::i_floor;
use core::ffi::CStr;

questions! {
    /// What the rules ask of the game. "Here" is whoever is on the level, the others are in A-Life.
    pub enum Ask {
        IsHere,
        /// (here) Is there an item to go by?
        HasItem,
        /// (here)
        ItemWeapon,
        /// (here) Does he fight with claws or the like?
        IsNaturallyArmed,
        /// (here)
        NaturalWeapon,
        HasInventory,
        FirstSlot,
        LastSlot,
        /// (slot)
        IsWeapon,
        /// (slot)
        AmmoCount,
        /// (slot)
        MagazineSize,
        /// (slot) Goes by this item from now on.
        ChooseItem,
        ForgetItem,
        HasBestWeapon,
        ChooseBestWeapon,
        /// (here) Does he notice anomalies by himself?
        IsNaturalDetector,
        /// (here)
        NaturalDetector,
        /// (here)
        ItemDetector,
        /// The enemy and his item take the places of the one it is about and of his, until `BeYourself`.
        BeTheEnemy,
        BeYourself,
        HasEnemy,
        /// (here)
        Distance,
        /// (here)
        Health,
        /// (here) As much as `Health` can be.
        FullHealth,
        /// (here)
        Morale,
        /// (here)
        Creature,
        /// (here)
        Accuracy,
        /// (here)
        Intelligence,
        /// Of somebody who is here
        CarriedWeight,
        EyeRange,
        /// Of a whole group together
        MostHealth,
        /// (here)
        Equipment,
        /// (here)
        Wear,
        /// (step of the equipment)
        EquipmentPreference,
        /// (here)
        MainWeapon,
        /// (step of the weapon)
        MainWeaponPreference,
        Cost,
        /// (here)
        Anomaly,
        /// The kind of the place on the map where the item is
        PlaceKind,
        /// From the enemy to the place on the map that he walks from
        WayWalked,
    }
}

/// What is read from somebody or something. The numbers are those that the `.efd` files know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Value {
    Distance,
    PlaceKind,
    Equipment,
    Wear,
    EquipmentPreference,
    MainWeapon,
    MainWeaponPreference,
    Cost,
    AmmoCount,
    Detector,
    Health(Who),
    Morale,
    Creature(Who),
    Weapon(Who),
    Accuracy,
    Intelligence,
    EyeRange(Who),
    MostHealth(Who),
    CarriedWeight,
    Anomaly,
    WayWalked,
    /// Nobody has ever worked it out.
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    Himself,
    Enemy,
}
use Who::*;

/// The number of a rating, its name for scripts, the range of its values, and what it is. Health goes up to as
/// much as somebody can have instead. The names of those about the
/// enemy are the same as his own, so scripts never get them.
const VALUES: [(usize, &CStr, f32, f32, Value); 31] = [
    (0, c"Distance", 3.0, 20.0, Value::Distance),
    (1, c"GraphPointType0", 0.0, 100.0, Value::PlaceKind),
    (2, c"EquipmentType", 1.0, 5.0, Value::Equipment),
    (3, c"ItemDeterioration", 0.0, 100.0, Value::Wear),
    (4, c"EquipmentPreference", 1.0, 3.0, Value::EquipmentPreference),
    (5, c"MainWeaponType", 1.0, 4.0, Value::MainWeapon),
    (6, c"MainWeaponPreference", 1.0, 3.0, Value::MainWeaponPreference),
    (7, c"ItemValue", 100.0, 2000.0, Value::Cost),
    (8, c"WeaponAmmoCount", 0.0, 10.0, Value::AmmoCount),
    (9, c"DetectorType", 0.0, 2.0, Value::Detector),
    (21, c"PersonalHealth", 0.0, 100.0, Value::Health(Himself)),
    (22, c"PersonalMorale", 0.0, 100.0, Value::Morale),
    (23, c"PersonalCreatureType", 1.0, 21.0, Value::Creature(Himself)),
    (24, c"PersonalWeaponType", 1.0, 12.0, Value::Weapon(Himself)),
    (25, c"PersonalAccuracy", 0.0, 100.0, Value::Accuracy),
    (26, c"PersonalIntelligence", 0.0, 100.0, Value::Intelligence),
    (27, c"PersonalRelation", 0.0, 100.0, Value::Unknown),
    (28, c"PersonalGreed", 0.0, 100.0, Value::Unknown),
    (29, c"PersonalAggressiveness", 0.0, 100.0, Value::Unknown),
    (30, c"PersonalEyeRange", 0.0, 100.0, Value::EyeRange(Himself)),
    (31, c"PersonalMaxHealth", 0.0, 1000.0, Value::MostHealth(Himself)),
    (41, c"PersonalHealth", 0.0, 100.0, Value::Health(Enemy)),
    (42, c"PersonalCreatureType", 1.0, 21.0, Value::Creature(Enemy)),
    (43, c"PersonalWeaponType", 1.0, 12.0, Value::Weapon(Enemy)),
    (44, c"EnemyEquipmentCost", 0.0, 12.0, Value::Unknown),
    (45, c"EnemyRukzakWeight", 1.0, 12.0, Value::CarriedWeight),
    (46, c"EnemyAnomality", 1.0, 12.0, Value::Unknown),
    (47, c"PersonalEyeRange", 0.0, 100.0, Value::EyeRange(Enemy)),
    (48, c"PersonalMaxHealth", 0.0, 1000.0, Value::MostHealth(Enemy)),
    (49, c"EnemyAnomalyType", 0.0, 7.0, Value::Anomaly),
    (50, c"EnemyDistanceToGraphPoint", 0.0, 4.0, Value::WayWalked),
];

/// The files, in the order of `XrRsRating` after [`KINDS`]. Which number each one gets, it says itself.
pub const LEARNED: [&CStr; 24] = [
    c"common\\WeaponEffectiveness.efd",
    c"common\\CreatureEffectiveness.efd",
    c"common\\IntCreatureEffectiveness.efd",
    c"common\\AccWeaponEffectiveness.efd",
    c"common\\FinCreatureEffectiveness.efd",
    c"common\\VictoryProbability.efd",
    c"common\\EntityCost.efd",
    c"common\\Expediency.efd",
    c"common\\SurgeDeathProbability.efd",
    c"common\\EquipmentValue.efd",
    c"common\\MainWeaponValue.efd",
    c"common\\SmallWeaponValue.efd",
    c"alife\\TerrainType.efd",
    c"alife\\WeaponAttackTimes.efd",
    c"alife\\WeaponSuccessProbability.efd",
    c"alife\\EnemyDetectability.efd",
    c"alife\\EnemyDetectProbability.efd",
    c"alife\\EnemyRetreatProbability.efd",
    c"alife\\AnomalyDetectProbability.efd",
    c"alife\\AnomalyInteractProbability.efd",
    c"alife\\AnomalyRetreatProbability.efd",
    c"alife\\BirthPercentage.efd",
    c"alife\\BirthProbability.efd",
    c"alife\\BirthSpeed.efd",
];

/// `AI_MAX_EVALUATION_FUNCTION_COUNT`: how many numbers there are for the files to name.
pub const KINDS: usize = 128;

/// What a file has learned.
struct Learned {
    /// Lower-case: the name of the file, as it is found
    name: Vec<u8>,
    min: f32,
    max: f32,
    /// The number of each rating that it asks for, and into how many steps it is cut
    variables: Vec<(u32, u32)>,
    /// Which steps go together, and where the worths of the pattern start
    patterns: Vec<(Vec<u32>, u32)>,
    worths: Vec<f32>,
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Version = 1,
    Damaged,
}

impl Learned {
    /// `CPatternFunction::vfLoadEF`: the number that it has, and what is in the file.
    fn read(name: Vec<u8>, file: &[u8]) -> Result<(usize, Learned), Fault> {
        const VERSION: u32 = 1;
        let mut words = file.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        let mut next = || words.next().ok_or(Fault::Damaged);
        if next()? != VERSION {
            return Err(Fault::Version);
        }
        next()?; // the format, which nobody asks for
        let count = next()?;
        let mut some = |n: u32| (0..n).map(|_| next()).collect::<Result<Vec<u32>, Fault>>();
        let steps = some(count)?;
        let kinds = some(count)?;
        let [kind, min, max, pattern_count] = some(4)?[..] else { return Err(Fault::Damaged) };
        let mut patterns = Vec::new();
        let mut worth_count = 0u32;
        for _ in 0..pattern_count {
            let size = some(1)?[0];
            let of = some(size)?;
            if of.is_empty() || of.iter().any(|&v| v >= count) {
                return Err(Fault::Damaged);
            }
            let places = of.iter().try_fold(1u32, |all, &v| all.checked_mul(steps[v as usize]));
            patterns.push((of, worth_count));
            worth_count = places.and_then(|n| n.checked_add(worth_count)).ok_or(Fault::Damaged)?;
        }
        let worths = some(worth_count)?.into_iter().map(f32::from_bits).collect();
        if kind as usize >= KINDS || kinds.iter().any(|&k| k as usize >= KINDS) {
            return Err(Fault::Damaged);
        }
        let variables = kinds.into_iter().zip(steps).collect();
        Ok((kind as usize, Learned { name, min: f32::from_bits(min), max: f32::from_bits(max), variables, patterns, worths }))
    }

    /// `ffEvaluate`: what all patterns of these steps are worth together. A step beyond the end of its range, which C++ took
    /// from whatever was there in memory, is worth nothing.
    fn worth(&self, steps: &[u32]) -> f32 {
        let one = |(variables, start): &(Vec<u32>, u32)| {
            let first = steps[variables[0] as usize];
            let place = variables[1..].iter().fold(first, |place, &v| {
                place.wrapping_mul(self.variables[v as usize].1).wrapping_add(steps[v as usize])
            });
            self.worths.get(place.wrapping_add(*start) as usize).copied().unwrap_or(0.0)
        };
        self.patterns.iter().fold(0.0, |all, pattern| all + one(pattern))
    }
}

/// `CEnemyFunction`: something about him, or the same about his enemy
fn about(who: Who, game: Game<Ask>, value: impl FnOnce() -> f32) -> f32 {
    if who == Himself {
        return value();
    }
    game.act(Ask::BeTheEnemy, 0);
    let value = value();
    game.act(Ask::BeYourself, 0);
    value
}

/// A rating: its place in [`VALUES`], or in those learned
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rating {
    Value(usize),
    Learned(usize),
}

/// `CEF_Storage`
pub struct Ratings {
    learned: Vec<Learned>,
    kinds: [Option<Rating>; KINDS],
}

impl Default for Ratings {
    fn default() -> Self {
        let mut kinds = [None; KINDS];
        for (i, value) in VALUES.iter().enumerate() {
            kinds[value.0] = Some(Rating::Value(i));
        }
        Ratings { learned: Vec::new(), kinds }
    }
}

impl Ratings {
    /// The next file of [`LEARNED`]. `path`: where it was found.
    pub fn learn(&mut self, path: &[u8], file: &[u8]) -> Result<(), Fault> {
        let name = path.rsplit(|&c| c == b'\\' || c == b'/').next().unwrap_or(path);
        let end = name.iter().rposition(|&c| c == b'.').unwrap_or(name.len());
        let (kind, learned) = Learned::read(name[..end].to_vec(), file)?;
        self.kinds[kind] = Some(Rating::Learned(self.learned.len()));
        self.learned.push(learned);
        Ok(())
    }

    /// The rating with a number of `XrRsRating`: that of a value, or [`KINDS`] and the place of the file.
    pub fn of_number(&self, number: u32) -> Option<Rating> {
        match (number as usize).checked_sub(KINDS) {
            Some(file) => (file < self.learned.len()).then_some(Rating::Learned(file)),
            None => self.kinds[number as usize],
        }
    }

    /// `CEF_Storage::function`: the first with this name, as a number for [`of_number`](Self::of_number)
    pub fn find(&self, name: &CStr) -> Option<u32> {
        let named = |kind: &Option<Rating>| match *kind {
            Some(Rating::Value(i)) => VALUES[i].1 == name,
            Some(Rating::Learned(i)) => self.learned[i].name == name.to_bytes(),
            None => false,
        };
        self.kinds.iter().position(named).map(|i| i as u32)
    }

    /// `ffGetValue`
    pub fn rate(&self, rating: Rating, game: Game<Ask>) -> f32 {
        match rating {
            Rating::Value(i) => self.value(VALUES[i].4, game),
            Rating::Learned(i) => {
                let learned = &self.learned[i];
                let step = |&(kind, steps): &(u32, u32)| {
                    let rating = self.kinds[kind as usize].unwrap_or_else(|| panic!("nothing rates number {kind}"));
                    self.step(rating, steps, game)
                };
                let steps: Vec<u32> = learned.variables.iter().map(step).collect();
                learned.worth(&steps)
            }
        }
    }

    /// `dwfGetDiscreteValue`
    pub fn step(&self, rating: Rating, steps: u32, game: Game<Ask>) -> u32 {
        let value = self.rate(rating, game);
        let (min, max, kind) = match rating {
            Rating::Value(i) => (VALUES[i].2, VALUES[i].3, VALUES[i].4),
            Rating::Learned(i) => (self.learned[i].min, self.learned[i].max, Value::Unknown),
        };
        let range = Range { min, max, steps };
        match kind {
            Value::Distance => distance_step(value, range),
            Value::MostHealth(_) => health_step(value, range),
            Value::Health(who) => step(value, Range { max: about(who, game, || game.float_of(Ask::FullHealth, game.number(Ask::IsHere), 0)), ..range }),
            _ => step(value, range),
        }
    }

    fn step_of(&self, value: Value, steps: u32, game: Game<Ask>) -> u32 {
        let i = VALUES.iter().position(|v| v.4 == value).unwrap_or(0);
        self.step(Rating::Value(i), steps, game)
    }

    fn value(&self, value: Value, game: Game<Ask>) -> f32 {
        let is_here = || game.is(Ask::IsHere);
        // Of somebody, wherever he is
        let float = |what| game.float_of(what, is_here() as u32, 0);
        // Of an item
        let kind = |what| game.number_of(what, game.of(Ask::HasItem, 1) as u32) as f32;
        match value {
            Value::Distance => float(Ask::Distance),
            Value::PlaceKind => game.number(Ask::PlaceKind) as f32,
            Value::Equipment => kind(Ask::Equipment),
            Value::Wear => game.float_of(Ask::Wear, game.of(Ask::HasItem, 1) as u32, 0),
            Value::MainWeapon => kind(Ask::MainWeapon),
            // Only those in A-Life have preferences, and items a price
            Value::EquipmentPreference | Value::MainWeaponPreference | Value::Cost if is_here() => 0.0,
            Value::EquipmentPreference => game.number_of(Ask::EquipmentPreference, self.step_of(Value::Equipment, 2, game)) as f32,
            Value::MainWeaponPreference => game.number_of(Ask::MainWeaponPreference, self.step_of(Value::MainWeapon, 4, game)) as f32,
            Value::Cost => game.number(Ask::Cost) as f32,
            Value::Detector => detector(game),
            Value::Health(who) => about(who, game, || float(Ask::Health)),
            Value::Morale => float(Ask::Morale),
            Value::Creature(who) => about(who, game, || game.number_of(Ask::Creature, is_here() as u32) as f32),
            Value::Weapon(who) => about(who, game, || weapon(game)),
            Value::Accuracy => float(Ask::Accuracy),
            Value::Intelligence => float(Ask::Intelligence),
            Value::EyeRange(who) => about(who, game, || game.float(Ask::EyeRange)),
            Value::MostHealth(who) => about(who, game, || game.float(Ask::MostHealth)),
            Value::CarriedWeight => if is_here() { game.float(Ask::CarriedWeight) } else { 0.0 },
            Value::Anomaly => game.number_of(Ask::Anomaly, game.is(Ask::HasEnemy) as u32) as f32,
            Value::WayWalked => graph_distance(game.float(Ask::WayWalked)),
            // Nobody counts ammunition
            Value::AmmoCount | Value::Unknown => 0.0,
        }
    }
}

/// The range of a value and the number of its steps.
#[derive(Clone, Copy)]
struct Range {
    min: f32,
    max: f32,
    steps: u32,
}

impl Range {
    /// The first step up to the range, the last from its end on, and `within` between them.
    fn step(self, value: f32, within: impl FnOnce() -> u32) -> u32 {
        if value <= self.min {
            0
        } else if value >= self.max {
            self.steps.wrapping_sub(1)
        } else {
            within()
        }
    }

    /// The step after so many tenths of them.
    fn tenths(self, tenths: u32) -> u32 {
        i_floor(tenths as f32 * self.steps as f32 / 10.0 + 0.5) as u32
    }
}

/// `CBaseFunction::dwfGetDiscreteValue`: equal steps.
fn step(value: f32, range: Range) -> u32 {
    range.step(value, || {
        i_floor((value - range.min) / (range.max - range.min) * range.steps.wrapping_sub(1) as f32 + 0.5) as u32
    })
}

/// `CDistanceFunction::dwfGetDiscreteValue`: near, far, or between.
fn distance_step(value: f32, range: Range) -> u32 {
    range.step(value, || 1)
}

/// `CPersonalMaxHealth::dwfGetDiscreteValue`
fn health_step(value: f32, range: Range) -> u32 {
    const LIMITS: [f32; 8] = [30.0, 50.0, 80.0, 100.0, 150.0, 250.0, 500.0, 750.0];
    range.step(value, || {
        let passed = LIMITS.iter().take_while(|&&limit| !(value <= limit)).count() as u32;
        range.tenths(passed + 1)
    })
}

/// `CPersonalWeaponTypeFunction::dwfGetWeaponType`
pub fn item_weapon(game: Game<Ask>) -> u32 {
    let here = game.of(Ask::HasItem, 1) as u32;
    game.number_of(Ask::ItemWeapon, here)
}

/// `CPersonalWeaponTypeFunction::ffGetValue`: the best weapon that somebody has.
fn weapon(game: Game<Ask>) -> f32 {
    let here = game.is(Ask::IsHere) as u32;
    let kind = if game.of(Ask::IsNaturallyArmed, here) {
        game.number_of(Ask::NaturalWeapon, here)
    } else if here != 0 {
        if game.of(Ask::HasItem, 1) { item_weapon(game) } else { best_carried_weapon(game) }
    } else if game.is(Ask::HasBestWeapon) {
        game.act(Ask::ChooseBestWeapon, 0);
        item_weapon(game)
    } else {
        0
    };
    kind as f32
}

/// The best of the weapons in his slots that have ammunition for more than a tenth of a magazine.
fn best_carried_weapon(game: Game<Ask>) -> u32 {
    if !game.is(Ask::HasInventory) {
        return 0;
    }
    let mut best = 0;
    for slot in game.number(Ask::FirstSlot)..=game.number(Ask::LastSlot) {
        if !game.of(Ask::IsWeapon, slot) {
            continue;
        }
        let ammo = game.number_of(Ask::AmmoCount, slot) as i32;
        if ammo > game.number_of(Ask::MagazineSize, slot) as i32 / 10 {
            game.act(Ask::ChooseItem, slot);
            best = best.max(item_weapon(game));
            game.act(Ask::ForgetItem, 0);
        }
    }
    best
}

/// `CDetectorType::ffGetValue`
fn detector(game: Game<Ask>) -> f32 {
    let here = game.is(Ask::IsHere) as u32;
    if !game.of(Ask::HasItem, here) {
        0.0
    } else if game.of(Ask::IsNaturalDetector, here) {
        game.number_of(Ask::NaturalDetector, here) as f32
    } else {
        game.number_of(Ask::ItemDetector, here) as f32
    }
}

/// `CEnemyDistanceToGraphPoint::ffGetValue`
fn graph_distance(distance: f32) -> f32 {
    [5.0, 10.0, 15.0, 20.0].iter().take_while(|&&limit| !(distance < limit)).count() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file for `kind` that asks for the distance in three steps, each worth ten more
    fn file(kind: u32) -> Vec<u8> {
        let mut words = vec![1, 0, 1, 3, 0, kind, 0f32.to_bits(), 30f32.to_bits(), 1, 1, 0];
        words.extend([10f32, 20.0, 30.0].map(f32::to_bits));
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    fn rate(ratings: &Ratings, number: u32, distance: f32) -> f32 {
        let answer = |what, _, _| if what == Ask::Distance { distance.to_bits() } else { 1 };
        ratings.rate(ratings.of_number(number).unwrap(), Game(&answer))
    }

    #[test]
    fn a_file_rates_by_its_steps_and_takes_the_number_that_it_names() {
        let mut ratings = Ratings::default();
        ratings.learn(b"d:\\game.x\\ai\\near.or.far.efd", &file(60)).unwrap();
        assert_eq!([3.0, 9.0, 21.0].map(|d| rate(&ratings, 128, d)), [10.0, 20.0, 30.0]);
        assert_eq!(ratings.find(c"near.or.far"), Some(60));
        ratings.learn(b"other", &file(0)).unwrap(); // instead of the distance itself, but asks for itself then
        assert_eq!((ratings.find(c"Distance"), ratings.find(c"other"), ratings.find(c"none")), (None, Some(0), None));
        assert!(ratings.of_number(130).is_none() && ratings.of_number(100).is_none());
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let whole = file(60);
        for end in 0..whole.len() {
            assert_eq!(Ratings::default().learn(b"", &whole[..end]), Err(Fault::Damaged), "{end}");
        }
        for (word, value, fault) in [(0, 2, Fault::Version), (2, u32::MAX, Fault::Damaged), (4, 128, Fault::Damaged), (5, 128, Fault::Damaged),
            (9, 0, Fault::Damaged), (10, 1, Fault::Damaged)]
        {
            let mut file = whole.clone();
            file[word * 4..][..4].copy_from_slice(&u32::to_le_bytes(value));
            assert_eq!(Ratings::default().learn(b"", &file), Err(fault), "{word}");
        }
    }
}
