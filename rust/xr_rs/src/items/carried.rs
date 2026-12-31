//! What a thing that somebody can carry is: condition, weight, price, whether it may be taken, traded and worn on the
//! belt, its icon; what is left of food and of a box of cartridges; how outfits, helmets and backpacks protect and carry;
//! what an artefact does. What the configs say and what upgrades add. `CInventoryItem`, `CEatableItem`, `CWeaponAmmo`,
//! `CCartridge`, `CCustomOutfit`, `CHelmet`, `CBackpack` and `CArtefact`. The rules on these numbers are in
//! [`crate::gear::items`].
//!
//! The structures are bases of the classes, which use what is in them, too, and scripts read and write many of them.

use super::magazine;
use super::numbers::Upgrade;
use crate::gear::items::{base_slot, condition, food_condition, food_weight, power_loss, uses_after, wear};
use crate::handles::{Light, Sound, ONCE};
use crate::math::color::Color;
use crate::math::Vec3;
use crate::mutants::settings::{if_there, needed, Value};
use crate::num;
use crate::weather_config::Section;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

/// A text of the config, which stays as long as the config does. Null if there is none.
pub type Text = *const c_char;

fn text(from: &Section, key: &CStr) -> Text {
    from.ask_text(key, false).map_or(null(), Text::parse)
}

// ---- every thing ---------------------------------------------------------------------------

/// `EIIFlags`
pub const CAN_TAKE: u16 = 1 << 1;
pub const CAN_TRADE: u16 = 1 << 2;
pub const BELT: u16 = 1 << 3;
pub const BAG: u16 = 1 << 4;
/// It goes to the bag before a slot.
pub const BAG_FIRST: u16 = 1 << 5;
/// It wears out.
pub const WEARS: u16 = 1 << 6;
pub const LETS_SPRINT: u16 = 1 << 7;
pub const IS_FOR_A_QUEST: u16 = 1 << 11;

/// Where in `SInvItemPlace` the slot is that the thing is for. Before it are what kind of place it is in, and the slot.
const PLACE_OF_OWN_SLOT: u16 = 10;
/// `NO_ACTIVE_SLOT`
const NO_SLOT: u16 = 0;

/// `XrRsCarried`: what `CInventoryItem` has as a base
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing {
    /// The section and the number of its object. C++ sets them when somebody takes it.
    pub section: Text,
    /// Place in the picture of icons and size in cells. Below 0: as the section says.
    pub icon: [i32; 4],
    pub upgrade_icon: [i32; 4],
    pub can_trade: i32,
    pub cost: u32,
    pub weight: f32,
    pub condition: f32,
    /// A device with less in its battery does not work.
    pub least_charge: f32,
    /// How slowly the player turns with it
    pub inertia: f32,
    /// How much farther and wider somebody sees with it
    pub sight_range: f32,
    pub sight_fov: f32,
    pub flags: u16,
    pub place: u16,
    pub id: u16,
    /// The bag shows that one of its kind is in use.
    pub highlighted: bool,
    pub just_spawned: bool,
    /// What it is to somebody who wears it: [`super::wearing`]
    pub is: Use,
    /// Its [`Artefact`] or [`Worn`]
    pub of: *const c_void,
    /// Of an artefact, for each kind of hit
    pub immunities: *const [f32; HITS],
}

/// `XrRsUse`
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Use {
    #[default]
    Nothing,
    Outfit,
    Helmet,
    Backpack,
    Artefact,
}

/// `XrRsCarriedTexts`: what C++ keeps as shared strings. Null for what is not there; for an upgrade, what does not change.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThingTexts {
    pub name: Text,
    pub short_name: Text,
    pub description: Text,
    pub kind: Text,
    pub icon: Text,
    /// Sections of [`crate::condition`]
    pub immunities: Text,
    pub more_immunities: Text,
    pub has_kind: bool,
}

impl Thing {
    /// The slot that it is in now
    pub fn slot_now(&self) -> Option<u16> {
        (self.place & 0xf == 1).then_some(self.place >> 4 & 0x3f)
    }
}

impl ThingTexts {
    pub const NONE: ThingTexts = ThingTexts {
        name: null(),
        short_name: null(),
        description: null(),
        kind: null(),
        icon: null(),
        immunities: null(),
        more_immunities: null(),
        has_kind: false,
    };
}

const ICON: [&CStr; 4] = [c"inv_grid_x", c"inv_grid_y", c"inv_grid_width", c"inv_grid_height"];
const UPGRADE_ICON: [&CStr; 4] = [c"upgr_icon_x", c"upgr_icon_y", c"upgr_icon_width", c"upgr_icon_height"];

impl Thing {
    pub const NEW: Thing = Thing {
        section: null(),
        icon: [-1; 4],
        upgrade_icon: [-1; 4],
        can_trade: 1,
        cost: 0,
        weight: 0.0,
        condition: 1.0,
        least_charge: 0.0,
        inertia: 0.0,
        sight_range: 0.0,
        sight_fov: 0.0,
        flags: CAN_TAKE | CAN_TRADE | BAG | BAG_FIRST,
        place: 0,
        highlighted: false,
        just_spawned: false,
        is: Use::Nothing,
        of: null(),
        immunities: null(),
        id: 0,
    };

    pub(crate) fn set(&mut self, flag: u16, on: bool) {
        self.flags = if on { self.flags | flag } else { self.flags & !flag };
    }

    pub(super) fn is(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    fn own_slot(&self) -> u16 {
        self.place >> PLACE_OF_OWN_SLOT
    }

    /// `CInventoryItem::Load`
    pub fn read(&mut self, from: &Section) -> ThingTexts {
        let yes = |key, usual| if_there(from, key).unwrap_or(usual);
        let texts = ThingTexts {
            immunities: needed(from, c"immunities_sect"),
            name: needed(from, c"inv_name"),
            short_name: needed(from, c"inv_name_short"),
            description: needed(from, c"description"),
            kind: text(from, c"kind"),
            has_kind: from.ask_text(c"kind", false).is_some(),
            icon: text(from, c"icon_name"),
            more_immunities: null(),
        };
        self.weight = needed(from, c"inv_weight");
        self.cost = needed(from, c"cost");
        let slot = base_slot(needed(from, c"slot")) as u16;
        self.place = self.place & ((1 << PLACE_OF_OWN_SLOT) - 1) | slot << PLACE_OF_OWN_SLOT;

        self.set(BELT, yes(c"belt", false));
        self.can_trade = yes(c"can_trade", true).into();
        self.set(CAN_TAKE, yes(c"can_take", true));
        self.set(CAN_TRADE, self.can_trade != 0);
        self.set(IS_FOR_A_QUEST, yes(c"quest_item", false));
        self.set(WEARS, yes(c"use_condition", false));
        self.highlighted = yes(c"highlight_equipped", false);
        if self.own_slot() != NO_SLOT || self.is(BELT) {
            self.set(BAG_FIRST, needed(from, c"default_to_ruck"));
            self.set(LETS_SPRINT, needed(from, c"sprint_allowed"));
            self.inertia = needed(from, c"control_inertion_factor");
        }
        self.least_charge = if_there(from, c"power_critical").unwrap_or(0.03);
        texts
    }

    /// `CInventoryItem::reload`
    pub fn read_sight(&mut self, from: &Section) {
        self.sight_range = if_there(from, c"holder_range_modifier").unwrap_or(1.0);
        self.sight_fov = if_there(from, c"holder_fov_modifier").unwrap_or(1.0);
    }

    /// `CInventoryItem::install_upgrade_impl`. The line of an icon that is outside of the picture or has no size is an
    /// error.
    pub fn upgrade(&mut self, by: &mut Upgrade, texts: &mut ThingTexts) -> Result<(), &'static CStr> {
        by.add_whole(c"cost", &mut self.cost);
        by.add(c"inv_weight", &mut self.weight);
        for (keys, icon) in [(ICON, &mut self.icon), (UPGRADE_ICON, &mut self.upgrade_icon)] {
            for (i, key) in keys.into_iter().enumerate() {
                // even if this only asks whether it could be installed
                let Some(value) = Upgrade { test: false, ..*by }.value::<i32>(key) else { continue };
                if value < i32::from(i >= 2) {
                    return Err(key);
                }
                by.set(key, &mut icon[i]);
            }
        }
        by.set(c"inv_name", &mut texts.name);
        by.set(c"inv_name_short", &mut texts.short_name);
        by.set(c"description", &mut texts.description);
        if self.own_slot() != NO_SLOT {
            for (key, flag) in [(c"default_to_ruck", BAG_FIRST), (c"sprint_allowed", LETS_SPRINT)] {
                if let Some(on) = by.value(key) {
                    self.set(flag, on);
                }
            }
            by.add(c"control_inertion_factor", &mut self.inertia);
        }
        // these alone do not count as something for this thing
        let any = by.any;
        by.set(c"immunities_sect", &mut texts.immunities);
        by.set(c"immunities_sect_add", &mut texts.more_immunities);
        by.any = any;
        Ok(())
    }

    /// `GetInvGridRect`
    pub fn icon(&self, own: &Section) -> [i32; 4] {
        core::array::from_fn(|i| if self.icon[i] >= 0 { self.icon[i] } else { needed(own, ICON[i]) })
    }

    /// `GetUpgrIconRect`
    pub fn upgrade_icon(&self, own: &Section) -> [i32; 4] {
        let usual = |i: usize| if_there(own, UPGRADE_ICON[i]).unwrap_or(0);
        core::array::from_fn(|i| if self.upgrade_icon[i] >= 0 { self.upgrade_icon[i] } else { usual(i) })
    }

    /// `ChangeCondition`
    pub fn wear(&mut self, change: f32) {
        self.condition = condition(self.condition, change);
    }

    /// `Hit`
    pub fn hit(&mut self, power: f32, immunity: f32) {
        if self.is(WEARS) {
            self.wear(wear(power, immunity));
        }
    }
}

// ---- food ----------------------------------------------------------------------------------

/// `XrRsFood`: what `CEatableItem` has as a base
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Food {
    /// The empty box is thrown away.
    pub goes_when_empty: i32,
    pub full_weight: f32,
    pub empty_weight: f32,
    pub most: u8,
    pub left: u8,
}

impl Food {
    pub const NEW: Food = Food { goes_when_empty: 1, full_weight: 0.0, empty_weight: 0.0, most: 1, left: 1 };

    /// `CEatableItem::Load`, after that of every thing
    pub fn read(&mut self, from: &Section, thing: &mut Thing) {
        self.most = if_there(from, c"max_uses").unwrap_or(1);
        self.left = self.most;
        self.goes_when_empty = if_there(from, c"remove_after_use").unwrap_or(true).into();
        self.full_weight = thing.weight;
        self.empty_weight = if_there(from, c"empty_weight").unwrap_or(0.0);
        self.renew(thing);
    }

    /// Its condition only says that it is food.
    pub fn renew(&self, thing: &mut Thing) {
        if thing.is(WEARS) {
            thing.condition = food_condition(self.most.into());
        }
    }

    /// `UseBy`: one part of it is gone.
    pub fn eat(&mut self, thing: &mut Thing) {
        self.left = uses_after(self.left.into()) as u8;
        self.renew(thing);
    }

    /// `Weight`
    pub fn weight(&self, thing: &Thing) -> f32 {
        if thing.is(WEARS) {
            food_weight(self.full_weight, self.empty_weight, self.left.into(), self.most.into())
        } else {
            thing.weight
        }
    }
}

// ---- cartridges ----------------------------------------------------------------------------

/// `CCartridge::m_flags`
const TRACER: u8 = 1 << 0;
const RICOCHETS: u8 = 1 << 1;
const CAN_BE_UNLIMITED: u8 = 1 << 2;
const EXPLODES: u8 = 1 << 3;
const MAGNETIC: u8 = 1 << 4;

impl magazine::Numbers {
    /// `SCartridgeParam::Init`
    pub const NEW: Self = Self {
        distance: 1.0,
        spread: 1.0,
        hit: 1.0,
        impulse: 1.0,
        armor_piercing: 0.0,
        air_resistance: 0.0,
        speed: 1.0,
        recoil: 1.0,
        pellets: 1,
        wear: 1.0,
        mark_size: 0.0,
        color: 0,
        tracer_silenced: 0,
    };

    /// What a cartridge and a box of them read alike
    fn read(&mut self, from: &Section) {
        *self = Self {
            distance: needed(from, c"k_dist"),
            spread: needed(from, c"k_disp"),
            hit: needed(from, c"k_hit"),
            impulse: needed(from, c"k_impulse"),
            armor_piercing: needed(from, c"k_ap"),
            color: if_there(from, c"tracer_color_ID").unwrap_or(0),
            speed: if_there(from, c"k_bullet_speed").unwrap_or(1.0),
            air_resistance: if_there(from, c"k_air_resistance")
                .unwrap_or_else(|| needed(&from.other(c"bullet_manager"), c"air_resistance_k")),
            pellets: needed(from, c"buck_shot"),
            wear: needed(from, c"impair"),
            mark_size: needed(from, c"wm_size"),
            ..*self
        };
    }
}

/// What one cartridge of a kind has of its own
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cartridge {
    pub numbers: magazine::Numbers,
    pub flags: u8,
    pub one_tracer_in_five: bool,
    /// What the bullet is made of, null for the usual
    pub material: Text,
    pub short_name: Text,
}

impl From<magazine::Numbers> for Cartridge {
    fn from(numbers: magazine::Numbers) -> Cartridge {
        Cartridge { numbers, flags: 0, one_tracer_in_five: false, material: null(), short_name: null() }
    }
}

impl Cartridge {
    /// `CCartridge::Load`. `piercing`: what the weapon makes of it
    pub fn read(&mut self, from: &Section, piercing: f32) {
        self.numbers.read(from);
        self.numbers.armor_piercing *= piercing;
        self.numbers.recoil = if_there(from, c"k_cam_dispersion").unwrap_or(1.0);
        self.numbers.tracer_silenced = if_there(from, c"tracer_silenced").unwrap_or(false).into();
        let flags = [
            (TRACER, needed(from, c"tracer")),
            (RICOCHETS, if_there(from, c"allow_ricochet").unwrap_or(true)),
            (MAGNETIC, if_there(from, c"magnetic_beam_shot").unwrap_or(false)),
            (CAN_BE_UNLIMITED, if_there(from, c"can_be_unlimited").unwrap_or(true)),
            (EXPLODES, needed(from, c"explosive")),
        ];
        self.flags = flags.iter().fold(self.flags, |all, &(flag, on)| if on { all | flag } else { all & !flag });
        self.one_tracer_in_five = if_there(from, c"4to1_tracer").unwrap_or(self.one_tracer_in_five);
        self.material = text(from, c"bullet_material");
        self.short_name = needed(from, c"inv_name_short");
    }
}

/// `XrRsCartridges`: a box of them, what `CWeaponAmmo` has as a base
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cartridges {
    pub numbers: magazine::Numbers,
    pub size: u16,
    pub left: u16,
    pub tracer: bool,
    pub one_tracer_in_five: bool,
}

impl Cartridges {
    pub const NEW: Cartridges =
        Cartridges { numbers: magazine::Numbers::NEW, size: 0, left: 0, tracer: false, one_tracer_in_five: false };

    /// `CWeaponAmmo::Load`, after that of every thing
    pub fn read(&mut self, from: &Section) {
        self.numbers.read(from);
        self.tracer = needed(from, c"tracer");
        self.one_tracer_in_five = if_there(from, c"4to1_tracer").unwrap_or(self.one_tracer_in_five);
        self.size = needed::<i32>(from, c"box_size") as u16;
        self.left = self.size;
    }

    /// `net_Spawn`: as many as the server says, but no more than there is room for
    pub fn fill(&mut self, count: u16) -> u16 {
        self.left = count.min(self.size);
        self.left
    }

    /// `Get`: false if it is empty
    pub fn take(&mut self) -> bool {
        let any = self.left > 0;
        self.left -= u16::from(any);
        any
    }
}

// ---- what is worn --------------------------------------------------------------------------

/// `ALife::EHitType`
pub const HITS: usize = 11;

/// `ALife::g_tfString2HitType`
pub fn hit_kind(name: &CStr) -> i32 {
    let is_it = |hit: &&CStr| hit.to_bytes().eq_ignore_ascii_case(name.to_bytes());
    crate::player_voice::HITS.iter().position(|hit| is_it(hit)).unwrap_or_else(|| panic!("there is no kind of hit {name:?}")) as i32
}

/// The kinds of hits that an outfit protects from, in the order of [`HITS`], but for the last three
const PROTECTIONS: [&CStr; 9] = [
    c"burn_protection",
    c"shock_protection",
    c"chemical_burn_protection",
    c"radiation_protection",
    c"telepatic_protection",
    c"wound_protection",
    c"fire_wound_protection",
    c"strike_protection",
    c"explosion_protection",
];
const BURN: usize = 0;
const FIRE_WOUND: usize = 6;
const LIGHT_BURN: usize = 10;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Outfit,
    Helmet,
    Backpack,
}

/// How a bullet goes through: only if the section says so
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    pub value: f32,
    pub there: bool,
}

/// `XrRsWornItem`: what `CCustomOutfit`, `CHelmet` and `CBackpack` have as a base
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Worn {
    pub protection: [f32; HITS],
    pub ways: [Way; 2],
    pub power_loss: f32,
    pub more_weight: [f32; 2],
    /// What it gives back in a second
    pub health: f32,
    pub radiation: f32,
    pub satiety: f32,
    pub power: f32,
    pub bleeding: f32,
    /// How far a helmet shows enemies
    pub enemies: f32,
    /// How good it is, for the evaluation functions of NPCs
    pub rank: u32,
    pub artefacts: u32,
    pub takes_helmet: bool,
    pub takes_backpack: bool,
}

/// `XrRsWornTexts`. Null for what is not there; for an upgrade, what does not change.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WornTexts {
    pub night_vision: Text,
    pub model: Text,
    pub icon: Text,
    /// Sections of what protects each bone
    pub bones: Text,
    pub more_bones: Text,
}

impl WornTexts {
    pub const NONE: WornTexts =
        WornTexts { night_vision: null(), model: null(), icon: null(), bones: null(), more_bones: null() };
}

impl Worn {
    pub const NEW: Worn = Worn {
        protection: [1.0; HITS],
        ways: [Way { value: 0.0, there: false }; 2],
        power_loss: 0.0,
        more_weight: [0.0; 2],
        health: 0.0,
        radiation: 0.0,
        satiety: 0.0,
        power: 0.0,
        bleeding: 0.0,
        enemies: 0.0,
        rank: 0,
        artefacts: 0,
        takes_helmet: false,
        takes_backpack: false,
    };

    /// The `Load` of the three, after that of every thing. `passes`: the part of a hit that goes through anyway
    pub fn read(&mut self, kind: Kind, from: &Section, thing: &mut Thing, passes: &mut f32) -> WornTexts {
        let mut texts = WornTexts::NONE;
        let part = |key| if_there(from, key).unwrap_or(0.0);
        self.power = part(c"power_restore_speed");
        self.power_loss = power_loss(if_there(from, c"power_loss").unwrap_or(1.0), false);
        if kind != Kind::Backpack {
            for (i, key) in PROTECTIONS.into_iter().enumerate() {
                self.protection[i] = if i == FIRE_WOUND { 0.0 } else { needed(from, key) };
            }
            self.protection[LIGHT_BURN] = self.protection[BURN];
            *passes = needed(from, c"hit_fraction_actor");
            for (way, key) in self.ways.iter_mut().zip([c"fire_wound_param_1", c"fire_wound_param_2"]) {
                if let Some(value) = if_there(from, key) {
                    *way = Way { value, there: true };
                }
            }
            texts.night_vision = text(from, c"nightvision_sect");
            texts.bones = text(from, c"bones_koeff_protection");
            self.health = part(c"health_restore_speed");
            self.radiation = part(c"radiation_restore_speed");
            self.satiety = part(c"satiety_restore_speed");
            self.bleeding = part(c"bleeding_restore_speed");
        }
        if kind != Kind::Helmet {
            self.more_weight = [c"additional_inventory_weight", c"additional_inventory_weight2"].map(|key| needed(from, key));
        }
        match kind {
            Kind::Outfit => {
                texts.model = text(from, c"actor_visual");
                texts.icon = needed(from, c"full_icon_name");
                self.rank = needed(from, c"ef_equipment_type");
                thing.inertia = if_there(from, c"control_inertion_factor").unwrap_or(1.0);
                self.artefacts = if_there(from, c"artefact_count").unwrap_or(0);
                self.takes_helmet = if_there(from, c"helmet_avaliable").unwrap_or(true);
                self.takes_backpack = if_there(from, c"backpack_avaliable").unwrap_or(true);
            }
            Kind::Helmet => self.enemies = part(c"nearest_enemies_show_dist"),
            Kind::Backpack => (),
        }
        thing.set(WEARS, if_there(from, c"use_condition").unwrap_or(true));
        texts
    }

    /// The `install_upgrade_impl` of the three, after that of every thing
    pub fn upgrade(&mut self, kind: Kind, by: &mut Upgrade, passes: &mut f32) -> WornTexts {
        let mut texts = WornTexts::NONE;
        by.add(c"power_restore_speed", &mut self.power);
        by.add(c"power_loss", &mut self.power_loss);
        self.power_loss = power_loss(self.power_loss, true);
        if kind != Kind::Backpack {
            for (key, to) in PROTECTIONS.into_iter().zip(&mut self.protection) {
                by.add(key, to);
            }
            by.add(c"hit_fraction_actor", passes);
            by.add(c"health_restore_speed", &mut self.health);
            by.add(c"radiation_restore_speed", &mut self.radiation);
            by.add(c"satiety_restore_speed", &mut self.satiety);
            by.add(c"bleeding_restore_speed", &mut self.bleeding);
            by.set(c"nightvision_sect", &mut texts.night_vision);
            // bones alone do not count as something for a helmet, and only more of them for an outfit
            let any = by.any;
            by.set(c"bones_koeff_protection", &mut texts.bones);
            by.any = any;
            by.set(c"bones_koeff_protection_add", &mut texts.more_bones);
            if kind == Kind::Helmet {
                by.any = any;
            }
        }
        if kind != Kind::Helmet {
            by.add(c"additional_inventory_weight", &mut self.more_weight[0]);
            by.add(c"additional_inventory_weight2", &mut self.more_weight[1]);
        }
        match kind {
            Kind::Outfit => by.add_whole(c"artefact_count", &mut self.artefacts),
            Kind::Helmet => by.add(c"nearest_enemies_show_dist", &mut self.enemies),
            Kind::Backpack => (),
        }
        texts
    }
}

// ---- artefacts -----------------------------------------------------------------------------

/// `XrRsArtefact`: what `CArtefact` has as a base
#[repr(C)]
pub struct Artefact {
    pub color: Color,
    pub range: f32,
    pub more_weight: f32,
    /// What it gives back in a second
    pub health: f32,
    pub radiation: f32,
    pub satiety: f32,
    pub power: f32,
    pub bleeding: f32,
    /// A detector for artefacts of a lower one does not find it.
    pub rank: u8,
    pub shines: bool,
    /// It can be thrown away to make an anomaly.
    pub makes_zone: bool,
    has_shadow: bool,
    /// How good its light is seen in the air, how bright it is there and how far; none if it is not
    volume: Option<Vec3>,
    light: Option<Light>,
    /// It tells that a detector has found it.
    call: Option<Sound>,
    /// For who wears it
    pub immunities: [f32; HITS],
}

impl Artefact {
    pub fn new() -> Artefact {
        Artefact {
            color: Color::default(),
            range: 0.0,
            more_weight: 0.0,
            health: 0.0,
            radiation: 0.0,
            satiety: 0.0,
            power: 0.0,
            bleeding: 0.0,
            rank: 0,
            shines: false,
            makes_zone: false,
            has_shadow: false,
            volume: None,
            light: None,
            call: None,
            immunities: [1.0; HITS],
        }
    }

    /// `StartLights`
    pub fn shine(&mut self, at: &Vec3) {
        if !self.shines {
            return;
        }
        let light = Light::new();
        light.set_shadow(self.has_shadow || self.volume.is_some());
        if let Some(volume) = &self.volume {
            light.set_volumetric(true);
            light.set_volume(volume);
        }
        light.set_color(&self.color);
        light.set_range(self.range);
        light.move_to(at);
        light.shine(true);
        self.light = Some(light);
    }

    /// `StopLights`
    pub fn go_dark(&mut self) {
        if let Some(light) = self.light.take() {
            light.shine(false);
        }
    }

    /// `UpdateLights`
    pub fn light_follows(&self, at: &Vec3) {
        if let Some(light) = &self.light {
            light.move_to(at);
        }
    }

    pub fn call(&mut self, sound: &CStr, at: &Vec3) {
        self.call.insert(Sound::new(sound)).play_at(at, ONCE);
    }

    /// `net_Destroy`
    pub fn leave(&mut self) {
        self.go_dark();
        self.call = None;
    }

    /// `CArtefact::Load`, after that of every thing. The particles, and the section of what it protects from if that is
    /// to be read
    pub fn read(&mut self, from: &Section) -> [Text; 2] {
        self.shines = needed(from, c"lights_enabled");
        if self.shines {
            let color = from.ask_text(c"trail_light_color", true).unwrap_or_default();
            let mut parts = [self.color.r, self.color.g, self.color.b];
            num::scan_floats(color.to_bytes(), &mut parts);
            [self.color.r, self.color.g, self.color.b] = parts;
            self.range = needed(from, c"trail_light_range");
            self.has_shadow = if_there(from, c"idle_light_shadow").unwrap_or(false);
            let part = |key| if_there(from, key).unwrap_or(0.5);
            self.volume = if_there(from, c"idle_light_volumetric").unwrap_or(false).then(|| {
                Vec3::new(part(c"idle_light_volumetric_quality"), part(c"idle_light_volumetric_power"), part(c"idle_light_volumetric_range"))
            });
        }
        self.health = needed(from, c"health_restore_speed");
        self.radiation = needed(from, c"radiation_restore_speed");
        self.satiety = needed(from, c"satiety_restore_speed");
        self.power = needed(from, c"power_restore_speed");
        self.bleeding = needed(from, c"bleeding_restore_speed");
        self.makes_zone = from.other(c"artefact_spawn_zones").ask_text(from.name(), false).is_some();
        self.rank = needed(from, c"af_rank");
        self.more_weight = needed(from, c"additional_inventory_weight");
        [text(from, c"particles"), needed(from, c"hit_absorbation_sect")]
    }
}
