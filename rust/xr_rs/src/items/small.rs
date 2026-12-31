//! Small things that are Rust as a whole ([`crate::whole`]): food and medicine, bottles, boxes of cartridges, and what is worn. From
//! `CEatableItem`, `CBottleItem`, `CWeaponAmmo`, `CCustomOutfit`, `CHelmet` and `CBackpack`. Their numbers and what the configs say are in
//! [`super::carried`]; what every thing is to who carries it is in [`super::item`].
//!
//! The game may come back to a thing while it is asked, so nothing keeps a
//! reference to one meanwhile.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on things and objects of C++.

use crate::player::Player;
use super::bag::{BagKept, BACKPACK_SLOT, HELMET_SLOT};
use super::bones::Bones;
use super::carried::{Cartridges, Food, Kind as Of, Text, Thing, Use, Worn, WornTexts, WEARS};
use super::item::Item;
use super::magazine;
use super::numbers::Upgrade;
use super::on_screen::Hands;
use crate::actor_condition::{through_armor, Armor};
use crate::configs::SharedStr;
use crate::core_math::start::is_given;
use crate::entities::fields::{ALifeItemAmmoFields, ALifeItemDocumentFields};
use crate::game_object::wants_to_go;
use crate::game_server::events::ev;
use crate::gear::items::{self as rules, box_cost, box_weight, is_food};
use crate::gear::small::bottle_breaks;
use crate::graphics::hands as models;
use crate::handles::{Particles, Sound, ONCE};
use crate::materials::xr_rs_materials_index_of;
use crate::math::{Matrix, Vec3};
use crate::object::{Kind as Part, Object};
use crate::text_and_console::settings::say;
use crate::things::viewer;
use crate::weather_config::Section;
use crate::whole::{self, Deed, Kind, Me, What, Whole};
use core::ffi::{c_char, c_void, CStr};
use std::ffi::CString;

// ---- what others ask ----

pub const BACKPACK: u32 = 1;
/// A medkit, or something against radiation
pub const MEDICINE: u32 = 2;
pub const BOTTLE: u32 = 4;

/// Of which of these classes it is
pub fn sorts(thing: Object) -> u32 {
    match thing.whole_kind() {
        Some(Kind::Backpack) => BACKPACK,
        Some(Kind::Medkit | Kind::Antirad) => MEDICINE,
        Some(Kind::Bottle) => BOTTLE,
        _ => 0,
    }
}
/// None: nobody can eat it.
pub unsafe fn food<'a>(thing: Object) -> Option<&'a mut Food> {
    thing.whole::<Edible>().map(|it| &mut (*it).food)
}
pub(crate) unsafe fn rounds(thing: Object) -> Option<*mut Cartridges> {
    thing.whole::<AmmoBox>().map(|it| &raw mut (*it).rounds)
}
/// See [`super::boxes::take`].
pub(super) unsafe fn take(a_box: Object, one: &mut magazine::Cartridge) -> bool {
    const TRACER: u8 = 1;
    let AmmoBox { item, .. } = *a_box.whole::<AmmoBox>().expect("a box of cartridges");
    let rounds = rounds(a_box).expect("a box of cartridges");
    let any = (*rounds).take();
    if any {
        *one = magazine::Cartridge {
            section: a_box.section().c_text(),
            short_name: (*item).short_name.c_text(),
            numbers: (*rounds).numbers,
            material: xr_rs_materials_index_of(super::boxes::MATERIAL.as_ptr()),
            one_tracer_in_five: (*rounds).one_tracer_in_five.into(),
            flags: if (*rounds).tracer { one.flags | TRACER } else { one.flags & !TRACER },
            ..*one
        };
        if let Some(bag) = (*item).bag.as_ref() {
            bag.has_changed();
        }
    }
    any
}
pub unsafe fn cartridges<'a>(thing: Object) -> Option<&'a mut Cartridges> {
    thing.whole::<AmmoBox>().map(|it| &mut (*it).rounds)
}
/// What is worn: a suit, a helmet or a backpack
pub unsafe fn worn<'a>(thing: Object) -> Option<&'a mut Worn> {
    thing.whole::<Dress>().map(|it| &mut *(*it).worn)
}
/// Of a suit or a helmet
#[derive(Clone, Copy)]
pub struct Dressed<'a> {
    pub own: &'a Worn,
    bones: Option<&'a Bones>,
    pub condition: f32,
}
impl Dressed<'_> {
    pub unsafe fn of(thing: Object) -> Option<Self> {
        let it = thing.whole::<Dress>().filter(|it| (**it).me.kind != Kind::Backpack)?;
        Some(Dressed { own: &(*it).worn, bones: (*it).bones.as_deref(), condition: (*(*it).item).thing.condition })
    }
    /// `GetDefHitTypeProtection`
    pub fn holds_off(&self, hit: usize) -> f32 {
        rules::protection(self.own.protection[hit], self.condition, 1.0)
    }
    /// `GetBoneArmor`, of who wears it or would
    pub unsafe fn at(&self, bone: &CStr, wearer: Object) -> f32 {
        let bone = models::find(models::bones(wearer.visual().cast()), bone.as_ptr());
        self.bones.map_or(0.0, |bones| bones.of(bone as i16).armor)
    }
}

/// Something that is a [`Part::EatableItem`] has been eaten, or a part of it.
pub(super) unsafe fn eaten(object: Object) {
    if let Some(it) = object.whole::<Edible>() {
        (*it).food.eat(&mut (*(*it).item).thing);
    }
}

pub(super) unsafe fn item_of(me: Me) -> *mut Item {
    Item::of(me.object).expect("something to carry")
}

/// What an outfit or a helmet does for each bone
pub(crate) unsafe fn bones<'a>(thing: Object) -> Option<&'a Bones> {
    thing.whole::<Dress>().and_then(|it| (*it).bones.as_deref())
}

/// What the packets of a thing are too small for
const FULL: &str = "the packet of a thing is full";

unsafe fn leave(me: Me) {
    goes_away(me.object);
}

/// `DestroyObject`, if this is where it is decided
pub(super) unsafe fn goes_away(thing: Object) {
    if thing.is_local() {
        wants_to_go(thing);
    }
}

/// The number of the material that bullets and splinters usually are of
pub(super) unsafe fn usual_material() -> u16 {
    crate::materials::xr_rs_materials_index_of(super::boxes::MATERIAL.as_ptr())
}

unsafe fn text(name: Text) -> Option<CString> {
    (!name.is_null()).then(|| CStr::from_ptr(name).to_owned())
}

// ---- food, medicine and bottles ------------------------------------------------------------

pub struct Edible {
    me: Me,
    item: *mut Item,
    food: Food,
    /// Of a bottle: what is seen and heard when it breaks
    splinters: Option<CString>,
    crash: Option<Sound>,
}

impl Edible {
    unsafe fn is_useful(it: *mut Edible, deed: Deed) -> bool {
        let useful = (*it).me.also(What::Useful, deed);
        let food = (*it).food;
        is_food(useful, food.left.into(), food.goes_when_empty == 1)
    }

    unsafe fn read(it: *mut Edible, name: &CStr) {
        let me = (*it).me;
        me.with_section_of_game(name, |from| {
            (*it).food.read(from, &mut (*(*it).item).thing);
            if matches!(me.kind, Kind::Bottle) {
                // what the config does not name stays as it was
                if let Some(name) = from.ask_name(c"break_particles", false) {
                    (*it).splinters = Some(name.to_owned());
                }
                if let Some(name) = from.ask_name(c"break_sound", false) {
                    (*it).crash = Some(Sound::new(name));
                }
            }
        });
    }

    /// `BreakToPieces`
    pub(crate) unsafe fn breaks(it: *mut Edible) {
        let me = (*it).me;
        let at = me.object.position();
        if let Some(crash) = &(*it).crash {
            crash.play_at(&at, ONCE);
        }
        if let Some(name) = &(*it).splinters {
            let splinters = Particles::new(name, true);
            splinters.move_to(&Matrix { c: at, ..Matrix::IDENTITY }, &Vec3::ZERO);
            splinters.play();
            splinters.leave();
        }
        leave(me);
    }
}

/// `CInfoDocument`: papers that tell who takes them something
pub struct Document {
    me: Me,
    info: SharedStr,
}

impl Whole for Document {
    const IS: u32 = 0;
    const WANTS: u32 = What::AfterTaken.bit();

    unsafe fn new(me: Me) -> Document {
        Document { me, info: SharedStr::NULL }
    }

    unsafe fn does(it: *mut Document, deed: Deed) -> bool {
        let me = (*it).me;
        match deed.what {
            What::Comes => {
                let comes = me.usual(deed);
                (*it).info = me.record(deed).of::<ALifeItemDocumentFields>().doc;
                return comes;
            }
            What::AfterTaken => {
                me.usual(deed);
                let info = (*it).info;
                if let Some(who) = me.object.parent().filter(|who| who.is(Part::InventoryOwner) && !info.text().is_empty()) {
                    who.send_event(ev::INFO_TRANSFER, |packet| {
                        packet.w_u16(me.object.id()).expect(FULL);
                        packet.w_string_z(info.text()).expect(FULL);
                        packet.w_u8(1).expect(FULL);
                    });
                }
            }
            _ => return me.usual(deed),
        }
        true
    }
}

impl Whole for Edible {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::BeforeLetGo.bit() | What::AfterLetGo.bit();

    unsafe fn new(me: Me) -> Edible {
        Edible { me, item: item_of(me), food: Food::NEW, splinters: None, crash: None }
    }

    unsafe fn does(it: *mut Edible, deed: Deed) -> bool {
        let me = (*it).me;
        let food = &raw mut (*it).food;
        let is_bottle = matches!(me.kind, Kind::Bottle);
        match deed.what {
            What::Reads => {
                me.usual(deed);
                Edible::read(it, deed.text());
            }
            What::Comes => {
                let comes = me.usual(deed);
                if comes {
                    (*food).renew(&mut (*(*it).item).thing);
                }
                return comes;
            }
            What::Save => {
                me.usual(deed);
                deed.packet().w_u8((*food).left).expect(FULL);
            }
            What::Load => {
                me.usual(deed);
                (*food).left = me.byte(deed);
            }
            What::Useful => return Edible::is_useful(it, deed),
            What::Weighs => *deed.answer() = (*food).weight(&(*(*it).item).thing),
            What::BeforeLetGo => {
                if !Edible::is_useful(it, deed) {
                    me.show(false, false);
                    (*me.object.life()).may_go = true;
                }
                me.usual(deed);
            }
            What::AfterLetGo => {
                me.usual(deed);
                if !Edible::is_useful(it, deed) {
                    leave(me);
                }
            }
            What::Event if is_bottle => {
                me.usual(deed);
                if deed.which == ev::GRENADE_EXPLODE.into() {
                    Edible::breaks(it);
                }
            }
            What::Hit if is_bottle => {
                me.usual(deed);
                if bottle_breaks(deed.blow().power) && me.object.is_local() {
                    me.object.send_event(ev::GRENADE_EXPLODE, |_| ());
                }
            }
            _ => return me.usual(deed),
        }
        true
    }
}

// ---- boxes of cartridges -------------------------------------------------------------------

pub struct AmmoBox {
    me: Me,
    item: *mut Item,
    rounds: Cartridges,
}

impl Whole for AmmoBox {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit() | What::BeforeLetGo.bit() | What::Drawn.bit();

    unsafe fn new(me: Me) -> AmmoBox {
        AmmoBox { me, item: item_of(me), rounds: Cartridges::NEW }
    }

    unsafe fn does(it: *mut AmmoBox, deed: Deed) -> bool {
        let AmmoBox { me, item, .. } = *it;
        let rounds = &raw mut (*it).rounds;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                me.with_section_of_game(deed.text(), |from| (*rounds).read(from));
                assert!((*rounds).numbers.mark_size > 0.0, "cartridges of {:?} leave no marks", deed.text());
            }
            What::Comes => {
                let comes = me.usual(deed);
                let record = me.record(deed).of::<ALifeItemAmmoFields>();
                record.elapsed = (*rounds).fill(record.elapsed);
                return comes;
            }
            What::Useful => return (*rounds).left != 0,
            What::BeforeLetGo => {
                if (*rounds).left == 0 {
                    leave(me);
                    (*me.object.life()).may_go = true;
                }
                me.usual(deed);
            }
            What::Drawn => {
                if !(*me.object.life()).may_go {
                    me.usual(deed);
                }
            }
            What::Tells => {
                me.usual(deed);
                deed.packet().w_u16((*rounds).left).expect(FULL);
            }
            What::Weighs => {
                *deed.answer() = box_weight((*item).thing.weight, (*rounds).left.into(), (*rounds).size.into());
            }
            What::Costs => *deed.answer() = box_cost((*item).thing.cost, (*rounds).left.into(), (*rounds).size.into()),
            _ => return me.usual(deed),
        }
        true
    }
}

// ---- what is worn --------------------------------------------------------------------------

/// What a section says of each bone of this model. `adds`: it is one of an upgrade, which changes what is there.
unsafe fn read_lines(bones: &mut Bones, from: &CStr, model: models::Bones, adds: bool) {
    if !adds {
        bones.clear();
    }
    let settings = whole::lines_of_config();
    let section = settings.section_any_case(from.to_bytes()).unwrap_or_else(|| panic!("Can't open section '{}'", from.to_string_lossy()));
    for line in section.lines() {
        bones.line(line.first.text(), line.second.text(), models::find(model, line.first.c_text()), adds);
    }
}

/// `SBoneProtections::reload` for the skin of an NPC: `bones` are what he had, or null.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_bones_read(bones: Option<Box<Bones>>, from: *const c_char, look: *mut c_void) -> Box<Bones> {
    let mut bones = bones.unwrap_or_else(|| Box::new(Bones::NEW));
    read_lines(&mut bones, CStr::from_ptr(from), models::bones(look.cast()), false);
    bones
}

pub struct Dress {
    me: Me,
    item: *mut Item,
    /// Its [`Thing`] points to it.
    worn: Box<Worn>,
    of: Of,
    /// None for a backpack
    bones: Option<Box<Bones>>,
    /// The section of `bones`
    bones_from: CString,
    /// Empty if it has none
    night_vision: CString,
    /// The model of who wears it
    model: Option<CString>,
}

impl Dress {
    /// `ef_equipment_type`
    pub(crate) unsafe fn rank(&self) -> u32 {
        self.worn.rank
    }


    /// Reads or changes its numbers, the part of a hit that goes through anyway among them.
    unsafe fn change(it: *mut Dress, change: impl FnOnce(&mut Worn, &mut Thing, &mut f32) -> WornTexts) -> WornTexts {
        let mut none = 0.0;
        let passes = (*it).bones.as_deref_mut().map_or(&mut none, |bones| &mut bones.least_player);
        change(&mut (*it).worn, &mut (*(*it).item).thing, passes)
    }

    /// What it does for each bone, whose numbers are those of who the player sees through
    unsafe fn read_bones(it: *mut Dress, from: &CStr, adds: bool) {
        let Some(viewer) = viewer().map(|viewer| viewer.visual()).filter(|look| !look.is_null()) else { return };
        if (*it).bones_from.is_empty() {
            return;
        }
        let model = models::bones(viewer.cast());
        let Some(bones) = (*it).bones.as_deref_mut() else { return };
        read_lines(bones, from, model, adds);
    }

    /// `install_upgrade_impl`
    unsafe fn upgrade(it: *mut Dress, deed: Deed) -> bool {
        let Dress { me, of, .. } = *it;
        let before = me.usual(deed);
        let (texts, any) = me.with_section_of_game(deed.text(), |from: &Section| {
            let mut by = Upgrade { from: *from, name: from.name(), test: deed.which != 0, any: false, addons: false };
            let texts = Dress::change(it, |worn, _, passes| worn.upgrade(of, &mut by, passes));
            (texts, by.any)
        });
        if let Some(name) = text(texts.night_vision) {
            (*it).night_vision = name;
        }
        if let Some(name) = text(texts.bones) {
            (*it).bones_from = name.clone();
            Dress::read_bones(it, &name, false);
        }
        if let Some(name) = text(texts.more_bones) {
            Dress::read_bones(it, &name, true);
        }
        before | any
    }

    /// Null if nobody has it
    unsafe fn bag<'a>(it: *mut Dress) -> Option<&'a BagKept> {
        (*(*it).item).bag.as_ref()
    }

    /// The player who carries it, if it is in an inventory
    unsafe fn player(it: *mut Dress) -> Option<Object> {
        (*it).me.object.parent().filter(|holder| Dress::bag(it).is_some() && holder.is(Part::Actor))
    }

    /// `ApplySkinModel`: how the player looks with it, or without it. `only_arms`: others see no change
    pub(crate) unsafe fn show(it: *mut Dress, player: Object, puts_on: bool, only_arms: bool) {
        let me = (*it).me;
        if let (false, Some(model)) = (only_arms, (*it).model.as_ref().filter(|model| !model.is_empty())) {
            Player::of(player).expect("the player wears it").changes_look(if puts_on { Some(model) } else { None });
        }
        if viewer() == Some(player) {
            let hands = Hands::now().expect("the player has hands");
            if puts_on {
                let arms = me.with_section(|from| from.ask_text(c"player_hud_section", true).unwrap_or_default().to_owned());
                hands.load(&arms, false);
            } else {
                hands.load(c"actor_hud_05", true);
            }
        }
    }

    /// `OnMoveToSlot` and `OnMoveToRuck`
    unsafe fn moves(it: *mut Dress, puts_on: bool, from_slot: bool) {
        let Dress { me, of, .. } = *it;
        let Some(player) = Dress::player(it) else { return };
        let worn = &(*it).worn;
        let what = match of {
            Of::Outfit => rules::dress(puts_on, from_slot, worn.takes_helmet, worn.takes_backpack),
            Of::Helmet => rules::dress_helmet(puts_on, from_slot),
            Of::Backpack => return,
        };
        if of == Of::Outfit {
            if what & rules::SKIN == 0 {
                return;
            }
            Dress::show(it, player, puts_on, false);
        }
        if what & (rules::NIGHT_VISION_AGAIN | rules::NIGHT_VISION_OFF) != 0 {
            Player::of(player).expect("the player wears it").night_vision_fits(puts_on);
        }
        for (bit, slot) in [(rules::HELMET_OFF, HELMET_SLOT), (rules::BACKPACK_OFF, BACKPACK_SLOT)] {
            if what & bit != 0 {
                if let Some(bag) = Dress::bag(it) {
                    let thing = bag.in_slot(slot);
                    if thing.is_there() {
                        bag.to_bag(thing, false);
                    }
                }
            }
        }
    }
}

impl Whole for Dress {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit();

    unsafe fn new(me: Me) -> Dress {
        let (item, worn) = (item_of(me), Box::new(Worn::NEW));
        let (of, wearing) = match me.kind {
            Kind::Outfit => (Of::Outfit, Use::Outfit),
            Kind::Helmet => (Of::Helmet, Use::Helmet),
            _ => (Of::Backpack, Use::Backpack),
        };
        let bones = (of != Of::Backpack).then(|| Box::new(Bones::NEW));
        let thing = &mut (*item).thing;
        (thing.is, thing.of) = (wearing, (&raw const *worn).cast());
        if of != Of::Backpack {
            thing.set(WEARS, true);
        }
        Dress { me, item, worn, of, bones, bones_from: CString::default(), night_vision: CString::default(), model: None }
    }

    unsafe fn does(it: *mut Dress, deed: Deed) -> bool {
        let Dress { me, of, .. } = *it;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                let texts = me.with_section_of_game(deed.text(), |from| {
                    Dress::change(it, |worn, thing, passes| worn.read(of, from, thing, passes))
                });
                (*it).night_vision = text(texts.night_vision).unwrap_or_default();
                (*it).bones_from = text(texts.bones).unwrap_or_default();
                (*it).model = text(texts.model);
            }
            What::Comes => {
                let from = (*it).bones_from.clone();
                Dress::read_bones(it, &from, false);
                return me.usual(deed);
            }
            What::Tells => {
                me.usual(deed);
                if of != Of::Backpack {
                    deed.packet().w_float_q8((*(*it).item).thing.condition, 0.0, 1.0).expect(FULL);
                }
            }
            What::Upgraded => return Dress::upgrade(it, deed),
            What::ToSlot => Dress::moves(it, true, deed.which != 0),
            What::ToBag => Dress::moves(it, false, deed.which != 0),
            _ => return me.usual(deed),
        }
        true
    }
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_worn_shown(it: *mut Dress, player: Object, puts_on: bool, only_arms: bool) {
    Dress::show(it, player, puts_on, only_arms);
}

/// The same for Rust
pub(crate) unsafe fn night_vision_of(worn: Object) -> CString {
    let it = worn.whole::<Dress>().filter(|_| worn.whole_kind() != Some(crate::whole::Kind::Backpack));
    it.map(|it| (*it).night_vision.clone()).unwrap_or_default()
}

/// How good it is, for the evaluation functions of NPCs
#[no_mangle]
pub unsafe extern "C" fn xr_rs_worn_rank(it: *mut Dress) -> u32 {
    (*it).worn.rank
}

/// `HitThroughArmor`: what a suit or a helmet leaves of a hit
pub(crate) unsafe fn stops(thing: Object, power: f32, bone: i16, piercing: f32, hit: u32) -> f32 {
    let it = thing.whole::<Dress>().expect("a suit or a helmet");
    let Some(bones) = (*it).bones.as_deref() else { return power };
    let (item, is_outfit) = ((*it).item, (*it).of == Of::Outfit);
    let condition = &raw mut (*item).thing.condition;
    // An outfit wears out even if its config says that it does not.
    let wears = is_outfit || (*item).thing.is(WEARS);
    let mut armor = Armor::of(&(*it).worn, bones, bone, (power, piercing, hit), ((*item).immunities[hit as usize], wears, *condition));
    let left = through_armor(&mut armor);
    if is_given("dbgbullet") {
        say(format!(
            "{}::HitThroughArmor hit_type={hit} hit_power={power:.6} AP({piercing:.6}) {} condition(was {:.6}) modified hit_power={left:.6}",
            if is_outfit { "CCustomOutfit" } else { "CHelmet" },
            armor.told(),
            *condition,
        ));
    }
    *condition = armor.condition();
    left
}
