//! What every thing has that somebody can carry, `CInventoryItem`: how it comes into the level and falls, its place in the hands, how it is
//! worn on a body, and its upgrades. What it is like is in [`super::carried`], and who wears it in [`crate::gear::wearer`].
//!
//! An [`Item`] is a base of the C++ class, which has the same fields in `src/xrGame/xr_rs_item.h`. Classes of weapons and the like change some
//! of what a thing does. So where this has to do what its class says, it asks the game with an [`Act`]. The game may come back
//! to the thing meanwhile, so nothing keeps a reference to one then.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::levels;
use super::carried::{Text, Thing, ThingTexts, CAN_TAKE, CAN_TRADE, HITS, IS_FOR_A_QUEST};
use super::bag::BagKept;
use super::owner::Owner;
use super::numbers::Upgrade;
use super::upgrades;
use crate::condition::read_immunities;
use crate::configs::SharedStr;
use crate::entities::for_game;
use crate::alife::game::life;
use crate::entities::fields::{set_text, NetState, ALifeInventoryItemFields, ALifeObjectFields, AbstractFields, Entity};
use crate::entities::kinds::Kind as Known;
use crate::file_system::game::files;
use crate::engine_core::streams;
use crate::game_object::body;
use crate::game_server::events::ev;
use crate::gear::attachments::hung;
use crate::gear::items::{can_trade, in_hand, Drop};
use crate::gear::wearer::Wearer;
use crate::graphics::hands as models;
use crate::math::{Matrix, Vec3};
use crate::net_packet::NetPacket;
use crate::object::{Kind, Object};
use crate::physics::hands as bodies;
use crate::rules::ffi::exports;
use super::guns::Gun;
use crate::scripts::readers::read;
use crate::solids;
use crate::text_and_console::settings::say;
use crate::text_and_console::string_table::translated;
use crate::weather_config::Section;
use crate::whole::{self, What};
use std::ffi::CString;
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::null;
use core::sync::atomic::Ordering;

/// `XrRsItem`
#[repr(C)]
pub struct Item {
    pub thing: Thing,
    pub object: Object,
    /// `CInventory`. Null if nobody has it
    pub bag: *const BagKept,
    pub section: SharedStr,
    pub name: SharedStr,
    pub short_name: SharedStr,
    pub kind: SharedStr,
    pub description: SharedStr,
    pub icon_name: SharedStr,
    /// Where it hangs on who wears it
    pub bone_name: SharedStr,
    pub offset: Matrix,
    upgrades: Box<Vec<SharedStr>>,
    pub immunities: [f32; HITS],
    pub bone: u16,
    /// `enabled`: it is worn if it can be.
    pub is_on: bool,
}

const _: () = {
    assert!(offset_of!(Item, object) == 104 && offset_of!(Item, section) == 120 && offset_of!(Item, offset) == 232);
    assert!(offset_of!(Item, upgrades) == 296 && offset_of!(Item, immunities) == 304 && offset_of!(Item, bone) == 348 && size_of::<Item>() == 352);
};

/// Where an [`Item`] is in a `CInventoryItem`: behind what tells its class
const IN_CLASS: usize = 8;

pub(super) unsafe fn with_section<R>(name: *const c_char, read: impl FnOnce(&Section) -> R) -> R {
    let config = whole::config();
    read(&Section::new(&config, if name.is_null() { c"" } else { CStr::from_ptr(name) }))
}

unsafe fn set(to: *mut SharedStr, text: Text) {
    set_text(&mut *to, text);
}

/// `flPrintLTX` of the flags of files: things that have no kind are told in the log
const TELLS_MISSING: u32 = 1 << 10;
/// For flags that only these need
pub(crate) const USEFUL_FOR_MINDS: u16 = 1 << 8;
const DROPPED_BY_HAND: u16 = 1 << 0;
/// `eItemPlaceUndefined`, and the part of a place that says what kind it is
const NOWHERE: u16 = 0;
const KIND_OF_PLACE: u16 = 0xf;
/// `eItemPlaceSlot`
const IN_SLOT: u16 = 1;
/// `eItemPlaceBelt`
const ON_BELT: u16 = 2;

/// Who has it in the hands and with which bones: the left one, the right one, and what a thing for one hand points to
pub(crate) type Holder = (Object, [i32; 3]);

impl Item {
    /// That of a `CInventoryItem`
    pub fn of_class(class: *mut c_void) -> *mut Item {
        class.cast()
    }

    /// The `CInventoryItem` that it is a part of
    pub fn class(it: *mut Item) -> *mut c_void {
        it.cast()
    }

    /// The thing that an object is
    pub unsafe fn of(object: Object) -> Option<*mut Item> {
        object.part(Kind::InventoryItem).map(|item| Item::of_class(item.as_ptr()))
    }

    /// `enabled`
    pub unsafe fn is_on(it: *const Item) -> bool {
        (*it).is_on
    }

    /// Where it is on the picture with all icons, or on that of the page of upgrades: corner and size
    pub unsafe fn icon_place(it: *mut Item, for_upgrades: bool) -> [i32; 4] {
        with_section((*it).object.section().c_text(), |own| if for_upgrades { (*it).thing.upgrade_icon(own) } else { (*it).thing.icon(own) })
    }

    /// They have the same upgrades, in whatever order.
    pub unsafe fn is_upgraded_as(a: *mut Item, b: *mut Item) -> bool {
        let names = |it| {
            let mut names: Vec<&[u8]> = Item::upgrades(it).iter().map(SharedStr::text).collect();
            names.sort_unstable();
            names
        };
        names(a) == names(b)
    }

    /// The sections of its upgrades, as scripts take them
    pub unsafe fn upgrades_text(it: *mut Item) -> CString {
        let sections = Item::upgrades(it).iter().filter_map(|name| upgrades::section(name.c_str().unwrap_or_default()));
        let all: Vec<&[u8]> = sections.map(|section| section.to_bytes()).collect();
        CString::new(all.join(&b", "[..])).unwrap_or_default()
    }

    /// `Weight`, as its class says
    pub unsafe fn weighs(it: *mut Item) -> f32 {
        let mut weight = (*it).thing.weight;
        (*it).object.does(What::Weighs, 0, &raw mut weight);
        weight
    }
    /// `Cost`, as its class says
    pub unsafe fn costs(it: *mut Item) -> u32 {
        let mut cost = (*it).thing.cost;
        (*it).object.does(What::Costs, 0, &raw mut cost);
        cost
    }
    /// Whether who has it lets others buy it
    pub unsafe fn is_offered(it: *mut Item) -> bool {
        let owner = (*(*it).bag).whose().and_then(|who| Owner::of(who)).expect("somebody has it");
        Owner::offers(owner, (*it).object)
    }

    /// `CanTrade`
    pub unsafe fn can_trade(it: *mut Item) -> bool {
        // what nobody has may be sold
        let owner_allows = (*it).bag.is_null() || Item::is_offered(it);
        can_trade(owner_allows, (*it).thing.is(CAN_TRADE), (*it).thing.is(IS_FOR_A_QUEST))
    }

    // ---- what the configs say ----

    unsafe fn read(it: *mut Item, name: *const c_char) {
        let texts = with_section(name, |from| (*it).thing.read(from));
        assert!((*it).thing.weight >= 0.0, "a thing weighs less than nothing");
        (*it).object.show_to_ai(true);
        set(&raw mut (*it).section, name);
        Item::take(it, &texts);
        set(&raw mut (*it).kind, texts.kind);
        if !texts.has_kind && (*files().flags()).load(Ordering::Relaxed) & TELLS_MISSING != 0 {
            say(format!("'kind' for section {} doesn't exist!", CStr::from_ptr(name).to_string_lossy()));
        }
        set(&raw mut (*it).icon_name, texts.icon);
    }

    /// What is there and what the names of an upgrade change
    unsafe fn take(it: *mut Item, texts: &ThingTexts) {
        let shown = [
            (texts.name, &raw mut (*it).name),
            (texts.short_name, &raw mut (*it).short_name),
            (texts.description, &raw mut (*it).description),
        ];
        for (text, to) in shown {
            if !text.is_null() {
                set(to, translated(CStr::from_ptr(text)).as_ptr());
            }
        }
        for (text, add) in [(texts.immunities, false), (texts.more_immunities, true)] {
            if !text.is_null() {
                with_section(text, |from| read_immunities(from, add, &mut (*it).immunities));
            }
        }
    }

    unsafe fn read_again(it: *mut Item, name: *const c_char) {
        if Item::hang(it, name) {
            Item::is_turned(it, false);
        }
        with_section(name, |from| (*it).thing.read_sight(from));
    }

    /// `load_attach_position`: where it hangs on who wears it. False if nobody can
    unsafe fn hang(it: *mut Item, name: *const c_char) -> bool {
        let found = with_section(name, |from| {
            from.ask_text(c"attach_angle_offset", false)?;
            let offset = hung(from.vec3(c"attach_angle_offset"), from.vec3(c"attach_position_offset"));
            Some((offset, from.ask_text(c"attach_bone_name", true).map_or(null(), CStr::as_ptr)))
        });
        if let Some((offset, bone)) = found {
            (*it).offset = offset;
            set(&raw mut (*it).bone_name, bone);
        }
        found.is_some()
    }

    // ---- coming, going and staying ----

    unsafe fn comes(it: *mut Item, record: *mut c_void) {
        const USEFUL: u32 = 1 << 5; // `flUsefulForAI`
        let record = Entity::new(record.cast());
        let is_useful = !record.is(Known::ALifeObject) || record.of::<ALifeObjectFields>().flags & USEFUL != 0;
        (*it).thing.set(USEFUL_FOR_MINDS, is_useful);
        if record.is(Known::ALifeInventoryItem) {
            let known = record.of::<ALifeInventoryItemFields>();
            (*it).thing.condition = known.condition;
            // One with a launcher asks for them earlier.
            if !super::gun::Arm::is_one_of((*it).object, super::states::kind::LAUNCHER) {
                Item::take_upgrades(it, known.upgrades.all());
            }
            (*it).thing.just_spawned = true;
        }
    }

    unsafe fn is_nowhere(it: *mut Item) {
        (*it).thing.place = (*it).thing.place & !KIND_OF_PLACE | NOWHERE;
    }

    unsafe fn save(it: *mut Item, to: *mut NetPacket) {
        const FULL: &str = "the packet of a thing is full";
        let packet = &mut *to;
        packet.w_u16((*it).thing.place).expect(FULL);
        packet.w_float((*it).thing.condition).expect(FULL);
        if (*it).object.parent().is_some() {
            return packet.w_u8(0).expect(FULL);
        }
        packet.w_u8(solids::count_places((*it).object) as u8).expect(FULL);
        solids::save_body((*it).object, packet);
    }

    unsafe fn load(it: *mut Item, from: *mut c_void) {
        (*it).thing.place = u16::from_le_bytes(read(from.cast()));
        (*it).thing.condition = f32::from_le_bytes(read(from.cast()));
        let [bodies] = read(from.cast());
        if bodies == 0 {
            return;
        }
        let freeze = || {
            if let Some(body) = (*it).object.body() {
                bodies::wake(body, false);
            }
        };
        if (*it).object.body().is_none() {
            levels::lies_down((*it).object, (*it).object.whole_kind().expect("a thing is of some kind"));
            freeze();
        }
        solids::load_body((*it).object, from.cast());
        freeze();
    }

    pub(crate) unsafe fn event(it: *mut Item, packet: *mut NetPacket, what: u16) {
        const SHORT: &str = "an event of a thing is too short";
        match what {
            ev::ADDON_ATTACH => {
                let id = (*packet).r_u16().expect(SHORT);
                if let (Some(gun), Some(addon)) = (Gun::of((*it).object), whole::game().find_any(id)) {
                    gun.put_on(addon);
                }
            }
            ev::ADDON_DETACH => {
                let mut name = (*packet).r_string_z().expect(SHORT);
                name.push(0);
                let name = CStr::from_bytes_until_nul(&name).unwrap_or_default();
                match Gun::of((*it).object) {
                    Some(gun) => gun.takes_off(name, true),
                    None => Item::give(it, name),
                }
            }
            ev::CHANGE_POS => {
                let to = (*packet).r_vec3().expect(SHORT);
                solids::move_body((*it).object, to.into());
            }
            _ => {}
        }
    }

    /// `Detach`: who has it gets a new one of what comes off.
    pub(super) unsafe fn give(it: *mut Item, name: &CStr) {
        let object = (*it).object;
        let record = object.make_supply(name).expect("what comes off is a thing");
        let all = record.of::<AbstractFields>();
        all.id_parent = object.parent().expect("somebody takes it off").id();
        *all.name_replace = 0; // the server names it
        for_game::send(record.address());
    }

    // ---- hands and falling ----

    /// `ActiveItem`: what somebody with a bag has in the hands
    pub(crate) unsafe fn in_hands(who: Object) -> Option<*mut Item> {
        let held = Owner::bag(Owner::of(who)?).in_hands();
        held.is_there().then(|| held.whole())
    }

    /// `InHandsOf`: only if one can see it there
    pub(crate) unsafe fn holder(it: *mut Item) -> Option<Holder> {
        let object = (*it).object;
        let holder = object.parent().filter(|holder| holder.is(Kind::EntityAlive))?;
        if holder.is(Kind::InventoryOwner) && Wearer::has(holder, object.id()) {
            return None;
        }
        let bones = Item::hands_of(holder);
        (bones[1] != -1).then_some((holder, bones))
    }

    /// `UpdateXForm`. Only the place matters, not how it is turned.
    pub(super) unsafe fn follow_hands(it: *mut Item) {
        let Some((holder, bones)) = Item::holder(it).filter(|(holder, _)| !holder.is(Kind::BaseMonster)) else { return };
        let body = models::bones(holder.visual().cast());
        models::calculate(body, false);
        let hand = |bone: i32| (*models::bone(body, bone as u16)).c;
        (*it).object.set_position(in_hand(hand(bones[0]), hand(bones[1]), &holder.place()));
    }

    /// `activate_physic_shell`: it falls from who has it, or lies where it is.
    unsafe fn gets_body(it: *mut Item) {
        let object = (*it).object;
        let Some(holder) = object.parent().filter(|holder| holder.is(Kind::EntityAlive)) else {
            levels::is_let_fall(object, object.whole_kind().expect("a thing is of some kind"));
            return;
        };
        Item::goes_to_hands(it);
        let is_player = holder.is(Kind::Actor);
        let mut dir = holder.direction();
        if is_player {
            dir = Item::look_of(holder);
        }
        let mut drop = Drop {
            dir,
            is_player: is_player.into(),
            player: holder.position(),
            from: object.position(),
            place: Matrix::IDENTITY,
            speed: Vec3::ZERO,
        };
        drop.decide();
        object.set_place(drop.place);
        solids::xr_rs_solid_throw(object.solid());
        if let Some(body) = object.body().filter(|_| is_player) {
            bodies::set_speed(body, &drop.speed);
        }
    }

    // ---- being worn ----

    /// `CanTake`, as every thing has it
    pub(crate) fn may_be_taken(&self) -> bool {
        self.thing.is(CAN_TAKE)
    }

    /// `enable`: it goes on or off who has it.
    pub unsafe fn turn(it: *mut Item, on: bool) {
        let object = (*it).object;
        let Some(holder) = object.parent() else {
            (*it).is_on = on;
            return;
        };
        if on == (*it).is_on || !holder.is(Kind::InventoryOwner) {
            return;
        }
        (*it).is_on = on;
        Owner::wears(Owner::of(holder).expect("somebody who has things"), it, on);
        object.show(on);
    }

    /// `can_be_attached`
    pub(super) unsafe fn can_be_on(it: *mut Item) -> bool {
        !(*it).bag.is_null() && (!(*(*it).bag).needs_belt() || (*it).thing.place & KIND_OF_PLACE == ON_BELT)
    }

    pub unsafe fn is_in_slot(it: *const Item) -> bool {
        (*it).thing.place & KIND_OF_PLACE == IN_SLOT
    }

    /// `IsInvalid`: it is on its way out.
    pub unsafe fn goes(it: *mut Item) -> bool {
        (*it).object.goes() || (*it).thing.is(DROPPED_BY_HAND)
    }

    // ---- upgrades ----

    pub unsafe fn upgrades<'a>(it: *mut Item) -> &'a [SharedStr] {
        let all: *const Vec<SharedStr> = &raw const **(&raw const (*it).upgrades);
        &*all
    }

    pub unsafe fn has_upgrade(it: *mut Item, name: &CStr) -> bool {
        let is = |text: &SharedStr| text.text() == name.to_bytes();
        is(&(*it).section) || (*it).upgrades.iter().any(is)
    }

    /// `loading`: the server knows it already.
    pub unsafe fn add_upgrade(it: *mut Item, name: &CStr, loading: bool) {
        if Item::has_upgrade(it, name) {
            return;
        }
        let mut kept = SharedStr::NULL;
        set(&mut kept, name.as_ptr());
        (*it).upgrades.push(kept);
        if !loading {
            (*it).object.send_event(ev::INSTALL_UPGRADE, |packet| packet.w_string_z(name.to_bytes()).expect("a name is short"));
        }
    }

    /// `net_Spawn_install_upgrades`: what it has from the start, and what a saved game has for it
    pub(super) unsafe fn take_upgrades(it: *mut Item, saved: &[SharedStr]) {
        (*it).upgrades.clear();
        if !life().is_null() {
            upgrades::begin(it);
            for name in saved {
                upgrades::install(it, name.c_str().unwrap_or_default(), true);
            }
        }
    }

    /// `install_upgrade_impl`: what a section of an upgrade changes about it. `test`: only whether it would
    pub(crate) unsafe fn upgrade(it: *mut Item, name: *const c_char, test: bool) -> bool {
        let mut texts = ThingTexts::NONE;
        let any = with_section(name, |from| {
            let mut by = Upgrade { from: *from, name: from.name(), test, any: false, addons: false };
            if let Err(line) = (*it).thing.upgrade(&mut by, &mut texts) {
                panic!("upgrade {}: {}", from.name().to_string_lossy(), line.to_string_lossy());
            }
            by.any
        });
        Item::take(it, &texts);
        any
    }
}

/// `XrRsItemEvent`: what the game tells a thing. What goes with it is behind it.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// `Load`: the name of its section
    Read,
    /// `reload`: the same
    ReadAgain,
    /// `reinit`
    BeginAgain,
    /// `net_Spawn`: a `CSE_Abstract`
    Come,
    /// `save`: a packet
    Save,
    /// `load`: an `IReader`
    Load,
    /// `activate_physic_shell`
    GetBody,
    /// `OnH_A_Chield`: somebody has it now.
    IsTaken,
    /// `OnH_B_Independent`, `OnH_A_Independent`
    BeforeFree,
    IsFree,
}

exports! {
    /// Before anything else is asked of it
    fn xr_rs_thing_start(it: *mut Item) {
        (&raw mut (*it).thing).write(Thing::NEW);
        (*it).bag = null();
        for text in [&raw mut (*it).section, &raw mut (*it).name, &raw mut (*it).short_name, &raw mut (*it).kind, &raw mut (*it).icon_name] {
            text.write(SharedStr::NULL);
        }
        for text in [&raw mut (*it).description, &raw mut (*it).bone_name] {
            text.write(SharedStr::NULL);
            set(text, c"".as_ptr());
        }
        (*it).offset = Matrix::IDENTITY;
        (&raw mut (*it).upgrades).write(Box::default());
        (*it).immunities = [1.0; HITS];
        (*it).bone = 0;
        (*it).is_on = true;
    }

    fn xr_rs_thing_end(it: *mut Item) {
        (&raw mut (*it).upgrades).drop_in_place();
    }
}

impl Item {
    pub(crate) unsafe fn does(it: *mut Item, what: Deed, with: *mut c_void) {
        match what {
            Deed::Read => Item::read(it, with.cast()),
            Deed::ReadAgain => Item::read_again(it, with.cast()),
            Deed::BeginAgain => {
                (*it).bag = null();
                Item::is_nowhere(it);
            }
            Deed::Come => Item::comes(it, with),
            Deed::Save => Item::save(it, with.cast()),
            Deed::Load => Item::load(it, with),
            Deed::GetBody => Item::gets_body(it),
            Deed::IsTaken => {
                let object = (*it).object;
                if object.parent().is_some_and(|holder| holder.is(Kind::InventoryOwner) && Wearer::has(holder, object.id())) {
                    object.show(true);
                }
            }
            Deed::BeforeFree => {
                Item::goes_to_hands(it);
                Item::is_nowhere(it);
            }
            Deed::IsFree => {
                Item::is_nowhere(it);
                Item::is_turned(it, false);
            }
        }
    }

    /// `Hit`
    pub(crate) unsafe fn is_hit(it: *mut Item, power: f32, kind: u32) {
        (*it).thing.hit(power, (*it).immunities[kind as usize]);
    }

    /// A script says where it hangs.
    pub(crate) unsafe fn hangs_as(it: *mut Item, section: *const c_char) {
        Item::hang(it, section);
        if let Some(holder) = (*it).object.parent().filter(|holder| holder.is(Kind::InventoryOwner)) {
            Wearer::hang_again(holder);
        }
    }
}
