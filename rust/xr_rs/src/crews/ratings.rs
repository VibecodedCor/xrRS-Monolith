//! Who and what is rated, with the rules of [`rules::ratings`](crate::rules::ratings). Takes the place of `CEF_Storage`.

use super::{being, condition};
use crate::entities::answers::{rated, Rated};
use crate::entities::fields::{
    ALifeCreatureAbstractFields, ALifeGroupAbstractFields, ALifeInventoryItemFields, ALifeMonsterAbstractFields, ALifeObjectFields, AbstractFields, Entity,
    Fields,
};
use crate::entities::kinds::Kind as Record;
use crate::items::bag::{BagKept, Carried, KNIFE_SLOT};
use crate::items::device::HandDevice;
use crate::items::guns::Gun;
use crate::items::missile::missile;
use crate::items::owner::Owner;
use crate::items::small::Dressed;
use crate::navigation::here;
use crate::object::{Kind, Object};
use crate::rules::ratings::{Ask, Ratings};
use crate::rules::Game;
use crate::zones;
use core::cell::UnsafeCell;
use core::ffi::CStr;
use std::sync::OnceLock;

/// `XrRsRating`: the ratings that the engine itself asks for. The number of a value, or 128 and the place of a file in `LEARNED`
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Rating {
    VictoryProbability = 133,
}

/// Kinds that a thing has in its section
#[derive(Clone, Copy)]
enum ItemNumber {
    Weapon,
    Detector,
    Equipment,
    MainWeapon,
}

/// `ef_weapon_type` and its likes
unsafe fn item_number(item: Object, which: ItemNumber) -> u32 {
    let gun = || Gun::of(item).map(|gun| gun.numbers());
    let known = match which {
        ItemNumber::Weapon => gun()
            .map(|gun| gun.kind)
            .or_else(|| missile(item).map(|it| (*it).seen.kind))
            .or_else(|| zones::weapon_kind(item))
            .or_else(|| item.is(Kind::EntityAlive).then(|| being(item).weapon_type))
            .or_else(|| item.is(Kind::InventoryItem).then_some(0)),
        ItemNumber::Detector => HandDevice::of(item).filter(|device| device.is_detector()).map(|_| 1),
        ItemNumber::Equipment => Dressed::of(item).filter(|_| item.is(Kind::Outfit)).map(|worn| worn.own.rank),
        ItemNumber::MainWeapon => gun().map(|gun| gun.main_kind),
    };
    known.unwrap_or_else(|| panic!("[{}] is no thing with such a number, which is wanted to rate it", item.name().c_str().unwrap_or_default().to_string_lossy()))
}

/// The weapon in a slot
unsafe fn weapon_of(owner: Object, slot: u32) -> Option<Gun> {
    let item = bag_of(owner).in_slot(slot as u16);
    if item.is_there() { Gun::of(item.object()) } else { None }
}

unsafe fn bag_of<'a>(owner: Object) -> &'a BagKept {
    Owner::bag(Owner::of(owner).expect("only of those with things"))
}

/// `XrRsRated`: whom it is about on the level, whom he fights, and by which items to go. Each may be missing.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Here {
    pub him: Option<Object>,
    pub enemy: Option<Object>,
    pub item: Option<Object>,
    pub enemy_item: Option<Object>,
}

type Known = Option<Entity<'static>>;

/// The same in A-Life
#[derive(Clone, Copy, Default)]
pub struct Away {
    pub him: Known,
    pub enemy: Known,
    pub item: Known,
    pub enemy_item: Known,
}

/// `CEF_Storage`
pub struct Judge {
    ratings: Ratings,
    here: UnsafeCell<Here>,
    away: UnsafeCell<Away>,
}
// SAFETY: only one thread at a time rates somebody.
unsafe impl Sync for Judge {}
unsafe impl Send for Judge {}

static JUDGE: OnceLock<Judge> = OnceLock::new();

pub fn judge() -> &'static Judge {
    JUDGE.get_or_init(|| {
        let mut ratings = Ratings::default();
        learn(&mut ratings);
        Judge { ratings, here: UnsafeCell::default(), away: UnsafeCell::default() }
    })
}

/// What the files of the game say
#[cfg(windows)]
fn learn(ratings: &mut Ratings) {
    use crate::rules::ratings::{Fault, LEARNED};
    let files = crate::file_system::system::of_the_game().expect("the game has files");
    for name in LEARNED {
        let name = name.to_bytes();
        let shown = String::from_utf8_lossy(name);
        let path = files.path_if_there(b"$game_ai$", name);
        let path = path.unwrap_or_else(|| panic!("Evaluation function : File not found \"{shown}\""));
        let file = files.open_in(None, &path).unwrap_or_else(|| panic!("Evaluation function : can't read \"{shown}\""));
        match ratings.learn(&path, &file) {
            Ok(()) => {}
            Err(Fault::Version) => panic!("Evaluation function ({shown}) : Not supported version of the Evaluation Function Contructor"),
            Err(Fault::Damaged) => panic!("Evaluation function ({shown}) : the file is damaged"),
        }
    }
}

#[cfg(not(windows))]
fn learn(_: &mut Ratings) {}

/// The part of what is rated that only those of a certain kind have
fn of_kind<T: Fields>(known: Known) -> &'static mut T {
    known.filter(|known| known.is(T::KIND)).expect("Invalid object passed to the evaluation function").of()
}

/// What the section of an object says
fn told(known: Known, what: Rated) -> u32 {
    let known = known.expect("nobody is rated");
    // SAFETY: the game has its configs as long as it is played.
    rated(known, what, unsafe { &crate::whole::config() }).unwrap_or_else(|trouble| panic!("{}", trouble.to_string_lossy()))
}

impl Judge {
    /// Not to be held while somebody is asked
    #[allow(clippy::mut_from_ref)]
    pub fn here(&self) -> &mut Here {
        // SAFETY: only one thread at a time rates somebody.
        unsafe { &mut *self.here.get() }
    }

    #[allow(clippy::mut_from_ref)]
    pub fn away(&self) -> &mut Away {
        // SAFETY: as above
        unsafe { &mut *self.away.get() }
    }

    /// `alife_evaluation`: those of the other world are not meant any more.
    pub fn begin(&self, is_away: bool) {
        if is_away {
            *self.here() = Here::default();
        } else {
            *self.away() = Away::default();
        }
    }

    pub fn find(&self, name: &CStr) -> Option<u32> {
        self.ratings.find(name)
    }

    pub fn rate(&self, number: u32) -> f32 {
        self.with(|game| self.ratings.of_number(number).map_or(0.0, |rating| self.ratings.rate(rating, game)))
    }

    pub fn step(&self, number: u32, steps: u32) -> u32 {
        self.with(|game| self.ratings.of_number(number).map_or(0, |rating| self.ratings.step(rating, steps, game)))
    }

    pub fn item_weapon(&self) -> u32 {
        self.with(crate::rules::ratings::item_weapon)
    }

    fn with<T>(&self, work: impl FnOnce(Game<Ask>) -> T) -> T {
        let before = UnsafeCell::new((Here::default(), Away::default(), false));
        work(Game(&|what, a, _| {
            // SAFETY: nobody else holds it, and nobody is asked meanwhile.
            let before = unsafe { &mut *before.get() };
            match what {
                Ask::BeTheEnemy => {
                    *before = (*self.here(), *self.away(), self.here().him.is_some());
                    if before.2 {
                        let here = self.here();
                        (here.him, here.item) = (here.enemy, here.enemy_item);
                    } else {
                        let away = self.away();
                        (away.him, away.item) = (away.enemy, away.enemy_item);
                    }
                    0
                }
                Ask::BeYourself => {
                    if before.2 {
                        *self.here() = before.0;
                    } else {
                        *self.away() = before.1;
                    }
                    0
                }
                _ => self.answer(what, a),
            }
        }))
    }

    /// `a`: most questions are about somebody on the level if it is not 0, else about somebody in A-Life.
    fn answer(&self, what: Ask, a: u32) -> u32 {
        let is_here = a != 0;
        let (here, away) = (*self.here(), *self.away());
        let him = || here.him.expect("nobody is rated");
        let creature = || of_kind::<ALifeCreatureAbstractFields>(away.him);
        let monster = || of_kind::<ALifeMonsterAbstractFields>(away.him);
        let goods = || of_kind::<ALifeInventoryItemFields>(away.item);
        // SAFETY of all calls: they are about objects that are there.
        let of_item = |which| unsafe { item_number(here.item.expect("no item is rated"), which) };
        let weapon = || unsafe { weapon_of(him(), a) };
        let armed = || weapon().expect("there is a weapon in the slot");
        // People have no weapon and no detector in them.
        let is_natural = || !(him().is(Kind::Actor) || him().is(Kind::Stalker) || him().is(Kind::Trader));
        match what {
            Ask::IsHere => here.him.is_some().into(),
            Ask::HasEnemy => here.enemy.is_some().into(),
            Ask::HasItem if is_here => here.item.is_some().into(),
            Ask::HasItem => away.item.is_some().into(),

            Ask::Distance if is_here => him().position().distance_to(here.enemy.expect("no enemy is rated").position()).to_bits(),
            Ask::Distance => {
                let place = |known: Known| known.expect("nobody is rated").of::<AbstractFields>().position;
                place(away.him).distance_to(place(away.enemy)).to_bits()
            }
            Ask::Health if is_here => condition(him()).health.to_bits(),
            Ask::Health => creature().health.to_bits(),
            Ask::FullHealth if is_here => condition(him()).max_health.to_bits(),
            Ask::FullHealth => monster().max_health.to_bits(),
            Ask::Morale if is_here => being(him()).morale.to_bits(),
            Ask::Morale => creature().morale.to_bits(),
            Ask::Creature if is_here => being(him()).creature_type,
            Ask::Creature => told(away.him, Rated::Creature),
            Ask::Accuracy if is_here => being(him()).accuracy.to_bits(),
            Ask::Accuracy => creature().accuracy.to_bits(),
            Ask::Intelligence if is_here => being(him()).intelligence.to_bits(),
            Ask::Intelligence => creature().intelligence.to_bits(),
            Ask::EyeRange => monster().eye_range.to_bits(),
            Ask::MostHealth => {
                let group = away.him.filter(|him| him.is(Record::ALifeGroupAbstract));
                group.map_or(monster().max_health, |group| monster().max_health * f32::from(group.of::<ALifeGroupAbstractFields>().count)).to_bits()
            }
            Ask::IsNaturallyArmed | Ask::IsNaturalDetector if is_here => is_natural().into(),
            Ask::IsNaturallyArmed | Ask::IsNaturalDetector => told(away.him, Rated::IsOwnWeapon),
            Ask::NaturalWeapon if is_here => being(him()).weapon_type,
            Ask::NaturalWeapon => told(away.him, Rated::OwnWeapon),
            Ask::NaturalDetector if is_here => being(him()).detector_type,
            Ask::NaturalDetector => told(away.him, Rated::Detector),
            Ask::HasBestWeapon => 0, // nobody ever chose one
            Ask::EquipmentPreference => human(away.him).equipment.at(a as usize).into(),
            Ask::MainWeaponPreference => human(away.him).main_weapon.at(a as usize).into(),

            Ask::Anomaly if is_here => panic!("nobody who can be fought is an anomaly"),
            Ask::Anomaly => told(away.enemy, Rated::Anomaly),
            Ask::WayWalked => of_kind::<ALifeObjectFields>(away.enemy).distance.to_bits(),

            Ask::ItemWeapon if is_here => of_item(ItemNumber::Weapon),
            Ask::ItemWeapon => told(away.item, Rated::Weapon),
            Ask::ItemDetector if is_here => of_item(ItemNumber::Detector),
            Ask::ItemDetector => told(away.item, Rated::Detector),
            Ask::Equipment if is_here => of_item(ItemNumber::Equipment),
            Ask::Equipment => told(away.item, Rated::Equipment),
            Ask::MainWeapon if is_here => of_item(ItemNumber::MainWeapon),
            Ask::MainWeapon => told(away.item, Rated::MainWeapon),
            Ask::Wear if is_here => unsafe { Gun::of(here.item.expect("no item is rated")).map_or(0.0, |gun| 1.0 - Carried::of(gun.object()).thing().condition) }.to_bits(),
            Ask::Wear => goods().deterioration_value.to_bits(),
            Ask::Cost => goods().cost,
            Ask::PlaceKind => {
                let at = of_kind::<ALifeObjectFields>(away.item).graph_id;
                let map = here::map().expect("A-Life has a map");
                map.graph().vertices()[usize::from(at)].terrain[0].into()
            }
            Ask::ChooseBestWeapon => {
                self.away().item = None;
                0
            }
            Ask::ForgetItem => {
                self.here().item = None;
                0
            }

            Ask::HasInventory => here.him.is_some_and(|him| him.is(Kind::InventoryOwner)).into(),
            Ask::FirstSlot => KNIFE_SLOT.into(),
            Ask::LastSlot => unsafe { bag_of(him()) }.last_slot().into(),
            Ask::CarriedWeight if him().is(Kind::InventoryOwner) => unsafe { bag_of(him()) }.weight().to_bits(),
            Ask::CarriedWeight => 0,
            Ask::IsWeapon => weapon().is_some().into(),
            Ask::AmmoCount => unsafe { armed().all_ammo_to_come() as u32 },
            Ask::MagazineSize => unsafe { armed().magazine_size() as u32 },
            Ask::ChooseItem => {
                self.here().item = weapon().map(|gun| gun.object());
                0
            }
            Ask::BeTheEnemy | Ask::BeYourself => 0,
        }
    }
}

fn human(known: Known) -> &'static crate::entities::fields::HumanPreferences {
    let human = known.filter(|known| known.is(Record::ALifeHumanAbstract));
    human.expect("Invalid object passed to the evaluation function").preferences()
}

/// How likely somebody is to win against another one, by what they carry
pub fn chance_to_win(him: Object, enemy: Option<Object>) -> f32 {
    let judge = judge();
    *judge.here() = Here { him: Some(him), enemy, ..Here::default() };
    judge.rate(Rating::VictoryProbability as u32) / 100.0
}
