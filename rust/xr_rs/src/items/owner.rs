//! Somebody who carries things, trades and talks, and whom the simulator knows: `CInventoryOwner`, from `InventoryOwner.cpp` and
//! `inventory_owner_info.cpp`. What they carry and where is in [`super::bag`].
//!
//! An [`Owner`] is a part of the C++ class, which has the same fields in `src/xrGame/xr_rs_bag.h`. The game may come back to it while it is asked, so
//! nothing keeps a reference to one then.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bag::{BagKept, Carried};
use super::item::{with_section, Item};
use crate::gear::wearer::Wearer;
use crate::stalkers::parts::Parts;
use super::prices::{self, TraderKept};
use super::prices_ffi::xr_rs_trader_new;
use crate::interface::game_windows;
use crate::alife::game::life;
use crate::alife::known::{self, xr_rs_infos_has};
use crate::conversations;
use crate::interface::talk_page;
use crate::player::Player;
use crate::scripts::bind::offer::Text;
use crate::scripts::listeners::Event;
use crate::configs::SharedStr;
use crate::crews::is_alive;
use crate::discord_of_player::xr_rs_player_discord_of;
use crate::engine_core::streams;
use crate::entities::for_game;
use crate::entities::cast::{translated, Person};
use crate::entities::fields::{set_text, ALifeTraderAbstractFields, AbstractFields, Entity};
use crate::entities::kinds::Kind as Known;
use crate::game_server::events::ev;
use crate::interface::map_marks::xr_rs_map_marks_remove_person;
use crate::mutants::settings::if_there;
use crate::net_packet::NetPacket;
use crate::object::{Kind, Object};
use crate::rules::ffi::exports;
use crate::rules::inventory::money;
use crate::rules::relations::{self, people, By};
use crate::weather_config::Section;
use crate::whole::{self};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `GameObject::ECallbackType`: what scripts hear of the things
pub(super) mod told {
    pub const USES: u32 = 15;
    pub const GETS: u32 = 28;
    pub const LOSES: u32 = 29;
    pub const TO_BELT: u32 = 42;
    pub const TO_SLOT: u32 = 43;
    pub const TO_BAG: u32 = 44;
}

/// `XrRsDiscordOf`
mod shown {
    pub const FACTION: u32 = 1;
    pub const RANK: u32 = 2;
    pub const REPUTATION: u32 = 3;
}

/// Where a `CInventoryOwner` has its [`Owner`]
const BEHIND: usize = 8;

/// `XrRsOwner`
#[repr(C)]
pub struct Owner {
    /// Known as soon as it comes into the level
    pub object: Option<Object>,
    bag: *mut BagKept,
    /// What it buys and sells. Null before it has come
    pub(crate) trader: *mut TraderKept,
    /// The `CInventoryOwner` that it talks to, or null
    partner: *mut c_void,
    person: *mut Person,
    /// As it is shown
    name: SharedStr,
    /// As the configs have it, before it is translated
    own_name: SharedStr,
    /// What an NPC with endless ammunition will get, which has gone to the server, and how much of it
    waits_for: SharedStr,
    pub money: u32,
    waits_for_rounds: u32,
    /// `ETraderFlags`
    flags: u32,
    /// Whose infos it knows, see [`crate::alife::known`]
    infos: u16,
    pub trades: bool,
    pub talks: bool,
    pub may_talk: bool,
    pub may_trade: bool,
    pub may_upgrade: bool,
    /// The player cannot leave a talk with this one.
    pub holds_in_talk: bool,
    /// Drawing, hiding and reloading is heard.
    pub is_heard: bool,
    /// It has to become aware of an enemy first.
    pub becomes_aware: bool,
    /// What the dead one has can be taken.
    pub can_be_searched: bool,
    pub is_closed: bool,
    pub(crate) wearer: *mut Wearer,
}

const _: () = {
    assert!(offset_of!(Owner, person) == 32 && offset_of!(Owner, waits_for) == 72 && offset_of!(Owner, money) == 88);
    assert!(offset_of!(Owner, infos) == 100 && offset_of!(Owner, is_closed) == 111 && size_of::<Owner>() == 120);
};

/// What the packets are too small for
const FULL: &str = "the packet of somebody with things is full";

unsafe fn as_text<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { CStr::from_ptr(text) }
}

impl Owner {
    /// Nobody for null
    pub(crate) fn of_face(face: *mut c_void) -> *mut Owner {
        face.cast()
    }

    pub(crate) fn face(it: *mut Owner) -> *mut c_void {
        it.cast()
    }

    /// Of an object that is a [`Kind::InventoryOwner`]
    pub unsafe fn of(object: Object) -> Option<*mut Owner> {
        object.part(Kind::InventoryOwner).map(|face| Owner::of_face(face.as_ptr()))
    }

    /// `GetTalkPartner`: a `CInventoryOwner`, or null
    pub(crate) unsafe fn face_of_partner(it: *mut Owner) -> *mut c_void {
        (*it).partner
    }
    /// What they buy and sell, or null
    pub(crate) fn trader(&self) -> *mut TraderKept {
        self.trader
    }
    /// `GetTalkPartner`
    pub(crate) unsafe fn partner(it: *mut Owner) -> Option<Object> {
        Owner::of_face((*it).partner).as_ref()?.object
    }

    /// How many cartridges are on their way to him, of each kind that waits
    pub unsafe fn rounds_to_come(who: Object) -> u32 {
        Owner::of(who).filter(|it| !(**it).waits_for.text().is_empty()).map_or(0, |it| (*it).waits_for_rounds)
    }

    pub unsafe fn bag<'a>(it: *mut Owner) -> &'a BagKept {
        &*(*it).bag
    }

    /// The section of the ammo that is on its way to him
    pub(crate) fn awaited(&self) -> SharedStr {
        self.waits_for
    }

    /// `section`: [`SharedStr::NULL`] if nothing is on its way any more
    pub(crate) unsafe fn awaits(it: *mut Owner, section: SharedStr, rounds: u32) {
        crate::entities::fields::set_text(&mut (*it).waits_for, section.c_text());
        (*it).waits_for_rounds = rounds;
    }

    unsafe fn me(it: *mut Owner) -> Object {
        (*it).object.expect("somebody who has come")
    }

    pub(super) unsafe fn player(it: *mut Owner) -> Option<Player> {
        Player::of(Owner::me(it))
    }

    unsafe fn is_a(it: *mut Owner, kind: Kind) -> bool {
        Owner::me(it).is(kind)
    }

    /// Who it is, once it has come
    pub(crate) unsafe fn who<'a>(it: *mut Owner) -> &'a mut Person {
        &mut *(*it).person
    }

    /// `GetOutfit`: what it wears
    pub(crate) unsafe fn outfit(it: *mut Owner) -> Option<Object> {
        let worn = Owner::bag(it).in_slot(crate::items::bag::OUTFIT_SLOT);
        (worn.is_there() && worn.is_a(Kind::Outfit)).then(|| worn.object())
    }

    /// `Name`: as it is shown
    pub(crate) unsafe fn name(it: *mut Owner) -> SharedStr {
        (*it).name
    }

    /// The number of the object, as long as there is one
    pub(crate) unsafe fn number(it: *mut Owner) -> u16 {
        (*it).object.map_or(u16::MAX, Object::id)
    }

    pub(crate) unsafe fn lives(it: *mut Owner) -> bool {
        is_alive(Owner::me(it))
    }

    pub(crate) unsafe fn rank(&self) -> i32 {
        (*self.person).rank
    }

    /// What decides whom it likes
    pub(crate) unsafe fn person(it: *mut Owner) -> relations::Person {
        let who = Owner::who(it);
        relations::Person::new(who.community, who.rank, who.reputation, Owner::number(it))
    }

    /// Whether it sells things of this kind: `AllowItemToTrade`
    pub(crate) unsafe fn sells(it: *mut Owner, thing: Object) -> bool {
        const SELLS: usize = 1;
        (*(*it).trader).trades(prices::all_there(), SELLS, CStr::from_ptr(thing.section().c_text()))
    }

    pub(crate) unsafe fn has_info(it: *mut Owner, info: *const c_char) -> bool {
        xr_rs_infos_has((*it).infos, info)
    }

    // ---- coming, going and staying ----

    pub(crate) unsafe fn read(it: *mut Owner, section: *const c_char) {
        let config = whole::config();
        let from = Section::new(&config, as_text(section));
        (*it).becomes_aware = if_there(&from, c"need_osoznanie_mode").unwrap_or(false);
        if let Some(weight) = if_there(&from, c"inv_max_weight") {
            Owner::bag(it).max_weight().set(weight);
        }
    }

    /// `reload`: it has nothing yet.
    pub(crate) unsafe fn begins(it: *mut Owner, object: Object) {
        (*it).object = Some(object);
        Owner::bag(it).clear();
        Owner::bag(it).is_of(it);
        (*it).money = 0;
        ((*it).trades, (*it).talks) = (false, false);
        (*it).partner = null_mut();
    }

    /// `reinit`: no thing is on its way to him.
    pub(crate) unsafe fn waits_for_nothing(it: *mut Owner) {
        crate::entities::fields::set_text(&mut (*it).waits_for, core::ptr::null());
        (*it).waits_for_rounds = 0;
    }

    /// `net_Spawn`. False if the server does not know it as somebody who trades
    pub(crate) unsafe fn comes(it: *mut Owner, object: Object, record: *mut c_void) -> bool {
        (*it).object = Some(object);
        let config = whole::config();
        let name = object.section();
        let own = Section::new(&config, name.c_str().unwrap_or_default());
        drop_trader(it);
        let goods = own.ask_text(c"trade_section", false).unwrap_or(c"trade");
        (*it).trader = xr_rs_trader_new(&config, goods.as_ptr()).map_or(null_mut(), Box::into_raw);

        let record = Entity::new(record.cast());
        if !record.is(Known::ALifeTraderAbstract) {
            return false;
        }
        let known = record.of::<ALifeTraderAbstractFields>();
        assert!(!known.character_profile.text().is_empty(), "somebody comes without a character");
        (*(*it).person).is(record);
        (*it).infos = record.of::<AbstractFields>().id;
        // Its character says with what it begins to talk, unless that is known.
        if let Some(talks) = conversations::talks_of(object).filter(|talks| talks.has_no_beginning()) {
            talks.begins_as_usual_with((*(*it).person).start_dialog.c_str().unwrap_or_default());
        }
        let known = record.of::<ALifeTraderAbstractFields>();
        set_text(&mut (*it).own_name, known.own_name.c_text());
        set_text(&mut (*it).name, known.shown_name.c_text());
        ((*it).can_be_searched, (*it).is_closed) = (known.deadbody_can_take, known.deadbody_closed);
        (*it).flags = known.flags;
        true
    }

    pub(crate) unsafe fn goes(it: *mut Owner) {
        Owner::bag(it).clear();
        Owner::bag(it).use_slot(0);
        xr_rs_map_marks_remove_person(Owner::me(it).id());
    }

    pub(crate) unsafe fn save(it: *mut Owner, to: &mut NetPacket) {
        to.w_u8(Owner::bag(it).active() as u8).expect(FULL);
        to.w_string_z((*(*it).person).start_dialog.text()).expect(FULL);
        to.w_string_z((*it).own_name.text()).expect(FULL);
        to.w_u32((*it).money).expect(FULL);
    }

    pub(crate) unsafe fn load(it: *mut Owner, from: *mut c_void) {
        const SHORT: &str = "what is saved of somebody with things is too short";
        let text = |text: &[u8]| CString::new(text).unwrap_or_default();
        let (slot, dialog, name, money) = streams::read(from, |r| {
            let slot = r.r_u8().expect(SHORT);
            (slot, text(r.any_string_z()), text(r.any_string_z()), r.any_u32())
        });
        if slot == 0 {
            Owner::bag(it).use_slot(0);
        }
        Owner::bag(it).save_slot(slot.into());
        set_text(&mut (*(*it).person).start_dialog, dialog.as_ptr());
        set_text(&mut (*it).own_name, name.as_ptr());
        (*it).money = money;
        if crate::creatures::player() != (*it).object {
            Owner::is_called(it, null());
        }
    }

    /// `ChangeName`, and `refresh_npc_name` for null
    pub(crate) unsafe fn is_called(it: *mut Owner, name: *const c_char) {
        if !name.is_null() {
            set_text(&mut (*it).own_name, name);
        }
        let shown = translated(as_text((*it).own_name.c_text()));
        set_text(&mut (*it).name, shown.as_ptr());
    }

    /// `SetDisplayName`: under another name than he has
    pub(crate) unsafe fn is_shown_as(it: *mut Owner, name: *const c_char) {
        set_text(&mut (*it).name, name);
    }

    /// `UpdateInventoryOwner`: the dead neither trade nor talk, and nobody talks alone.
    pub(crate) unsafe fn frame(it: *mut Owner) {
        Owner::bag(it).update();
        let alive = !((*it).trades || (*it).talks) || is_alive(Owner::me(it));
        if !alive && (*it).trades {
            Owner::stops_trading(it);
        }
        if (*it).talks && !(alive && Owner::of_face((*it).partner).as_ref().is_some_and(|partner| partner.talks)) {
            Owner::stops_talking(it);
        }
    }

    /// `spawn_supplies`: people get a bolt. Mutants and traders do not throw any.
    pub(crate) unsafe fn gets_bolt(it: *mut Owner) {
        if !Owner::is_a(it, Kind::BaseMonster) && !Owner::is_a(it, Kind::Trader) {
            if let Some(record) = Owner::me(it).make_supply(c"bolt") {
                for_game::send(record.address());
            }
        }
    }

    // ---- talks and trade ----

    /// `OfferTalk`. Whether it talks to them now
    pub(crate) unsafe fn is_talked_to(it: *mut Owner, partner: *mut c_void) -> bool {
        let talks = (*it).may_talk && is_alive(Owner::me(it)) && is_alive(Owner::me(Owner::of_face(partner)));
        if talks {
            ((*it).talks, (*it).partner) = (true, partner);
        }
        talks
    }

    /// `StartTalk`
    pub(crate) unsafe fn talks_with(it: *mut Owner, partner: *mut c_void) {
        ((*it).talks, (*it).partner) = (true, partner);
    }
    /// `TraderFlags`
    pub(crate) fn flags_mut(&mut self) -> &mut u32 {
        &mut self.flags
    }

    pub(crate) unsafe fn stops_talking(it: *mut Owner) {
        ((*it).talks, (*it).partner) = (false, null_mut());
    }

    unsafe fn stops_trading(it: *mut Owner) {
        (*it).trades = false;
        if let Some(windows) = game_windows::now() {
            windows.close_menu();
        }
    }

    /// `InfinitiveMoney`
    pub(crate) unsafe fn is_rich(it: *mut Owner) -> bool {
        (*(*it).person).character().is_money_endless
    }

    /// `set_money`. `tells`: the server, too
    pub(crate) unsafe fn has_money(it: *mut Owner, amount: u32, tells: bool) {
        (*it).money = money((*it).money, amount, Owner::is_rich(it));
        if tells {
            let now = (*it).money;
            Owner::me(it).send_event(ev::MONEY, |packet| packet.w_u32(now).expect(FULL));
        }
    }

    // ---- things ----

    /// `renderable_Render`: what is in the hands and what is worn. `with`: an `IDSGraphManager`
    pub(crate) unsafe fn draws(it: *mut Owner, with: *mut c_void) {
        let active = Owner::bag(it).in_use();
        if active.is_there() {
            if let Some(thing) = Item::of(active.object()) {
                Item::is_drawn(thing, with.cast());
            }
        }
        Wearer::draw(Owner::me(it), with);
    }

    /// `OnItemTake`
    pub(super) unsafe fn gets(it: *mut Owner, thing: Carried) {
        Owner::me(it).call_back(told::GETS, Some(thing.object()));
        Owner::wears(it, thing.whole(), true);
        Owner::bag(it).taken(thing);
        if let Some(him) = Parts::of(Owner::me(it)) {
            him.gets(thing.item());
        }
    }

    /// `OnItemDrop`. `goes`: the thing is about to be destroyed.
    pub(super) unsafe fn loses(it: *mut Owner, thing: Carried, goes: bool) {
        Owner::me(it).call_back(told::LOSES, Some(thing.object()));
        Owner::wears(it, thing.whole(), false);
        if let Some(player) = Owner::player(it) {
            player.loses(thing.object(), goes);
        } else if let Some(him) = Parts::of(Owner::me(it)) {
            him.drop_item(thing.item());
        }
    }

    /// `attach`, `detach`: it is worn if it can be, or no longer.
    pub(super) unsafe fn wears(it: *mut Owner, thing: *mut Item, on: bool) {
        if on { Wearer::put_on(Owner::me(it), thing) } else { Wearer::take_off(Owner::me(it), thing) }
    }

    /// `AllowItemToTrade`: whether it would sell this
    pub(crate) unsafe fn offers(it: *mut Owner, thing: Object) -> bool {
        let me = Owner::me(it);
        if let Some(trader) = me.whole::<crate::creatures::trader::Trader>() {
            (*trader).offers(thing)
        } else if let Some(him) = Parts::of(me) {
            him.offers(Carried::of(thing).item())
        } else {
            Owner::sells(it, thing)
        }
    }

    // ---- who it is. The simulator knows it, too ----

    /// The one that the simulator knows of, if it does
    unsafe fn record<'a>(it: *mut Owner) -> Option<Entity<'a>> {
        life().as_ref()?.entity(Owner::me(it).id())
    }

    unsafe fn of_simulator<'a>(it: *mut Owner) -> Option<&'a mut ALifeTraderAbstractFields> {
        Owner::record(it).filter(|record| record.is(Known::ALifeTraderAbstract)).map(|record| record.of())
    }

    unsafe fn is_shown(it: *mut Owner, what: u32) {
        if crate::creatures::player() == (*it).object {
            xr_rs_player_discord_of(what);
        }
    }

    /// `SetCommunity`: its team is that of the community as long as it lives.
    pub(crate) unsafe fn joins(it: *mut Owner, community: i32) {
        if Owner::record(it).is_none() {
            return;
        }
        (*(*it).person).set_community(community);
        if is_alive(Owner::me(it)) {
            let me = Owner::me(it);
            let living = me.as_living();
            let (squad, group) = (living.being().squad, living.being().group);
            crate::scripts::people::change_team(me, [people().team(By::Community, community).into(), squad, group]);
        }
        if let Some(known) = Owner::of_simulator(it) {
            known.community_index = community;
            Owner::is_shown(it, shown::FACTION);
        }
    }

    pub(crate) unsafe fn set_rank(it: *mut Owner, rank: i32) {
        if let Some(known) = Owner::of_simulator(it) {
            (*(*it).person).rank = rank;
            known.rank = rank;
            Owner::is_shown(it, shown::RANK);
        }
    }

    pub(crate) unsafe fn set_reputation(it: *mut Owner, reputation: i32) {
        if let Some(known) = Owner::of_simulator(it) {
            (*(*it).person).reputation = reputation;
            known.reputation = reputation;
            Owner::is_shown(it, shown::REPUTATION);
        }
    }

    // ---- infos ----

    unsafe fn learns(it: *mut Owner, info: *const c_char, is_new: bool) {
        if is_new && !known::xr_rs_infos_add((*it).infos, info) {
            return;
        }
        if !is_new {
            known::xr_rs_infos_remove((*it).infos, info);
        }
        let Some(player) = (*it).object.filter(|who| Player::of(*who).is_some()) else { return };
        if is_new {
            player.tell(Event::Info, (player.for_scripts(), Text(info)));
        }
        talk_page::changed();
    }

    /// `TransferInfo`: it learns or forgets it, and so does its record on the server.
    pub(crate) unsafe fn tell_info(it: *mut Owner, info: *const c_char, is_new: bool) {
        let me = Owner::me(it);
        me.send_event(ev::INFO_TRANSFER, |packet| {
            packet.w_u16(me.id()).expect(FULL);
            packet.w_string_z(as_text(info).to_bytes()).expect(FULL);
            packet.w_u8(is_new.into()).expect(FULL);
        });
        Owner::learns(it, info, is_new);
    }

    pub(crate) unsafe fn event(it: *mut Owner, packet: &mut NetPacket) {
        const SHORT: &str = "an event about an info is too short";
        packet.r_u16().expect(SHORT); // who sent it
        let info = CString::new(packet.r_string_z().expect(SHORT)).unwrap_or_default();
        let is_new = packet.r_u8().expect(SHORT) != 0;
        Owner::learns(it, info.as_ptr(), is_new);
    }
}

unsafe fn drop_trader(it: *mut Owner) {
    let trader = core::mem::replace(&mut (*it).trader, null_mut());
    if !trader.is_null() {
        drop(Box::from_raw(trader));
    }
}

exports! {
    /// The bag of a new one
    fn xr_rs_owner_made(it: *mut Owner) {
        it.write(Owner {
            object: None,
            bag: Box::into_raw(BagKept::empty()),
            trader: null_mut(),
            partner: null_mut(),
            person: Box::into_raw(Box::new(Person::nobody())),
            name: SharedStr::NULL,
            own_name: SharedStr::NULL,
            waits_for: SharedStr::NULL,
            money: 0,
            waits_for_rounds: 0,
            flags: 0,
            infos: u16::MAX,
            wearer: Box::into_raw(Box::default()),
            trades: false,
            talks: false,
            may_talk: true,
            may_trade: true,
            may_upgrade: false,
            holds_in_talk: false,
            is_heard: true,
            becomes_aware: false,
            can_be_searched: true,
            is_closed: false,
        });
    }

    fn xr_rs_owner_ends(it: *mut Owner) {
        drop_trader(it);
        drop(Box::from_raw(core::mem::replace(&mut (*it).bag, null_mut())));
        let owner = &mut *it;
        for text in [&mut owner.name, &mut owner.own_name, &mut owner.waits_for] {
            set_text(text, core::ptr::null());
        }
        drop(Box::from_raw(owner.person));
        drop(Box::from_raw((*it).wearer));
    }

    fn xr_rs_owner_read(it: *mut Owner, section: *const c_char) {
        Owner::read(it, section)
    }

    fn xr_rs_owner_begins(it: *mut Owner, object: Object, section: *const c_char) {
        Owner::begins(it, object);
        with_section(section, |own| Wearer::allow(object, own.ask_text(c"attachable_items", false)));
    }

    fn xr_rs_owner_comes(it: *mut Owner, object: Object, record: *mut c_void) -> bool {
        Owner::comes(it, object, record)
    }

    fn xr_rs_owner_goes(it: *mut Owner) {
        assert!(!Wearer::wears_any(Owner::me(it)), "somebody goes who still wears something");
        Owner::goes(it)
    }

    fn xr_rs_owner_draws(it: *mut Owner, with: *mut c_void) {
        Owner::draws(it, with)
    }

    fn xr_rs_owner_save(it: *mut Owner, to: *mut NetPacket) {
        Owner::save(it, &mut *to)
    }

    fn xr_rs_owner_load(it: *mut Owner, from: *mut c_void) {
        Owner::load(it, from)
    }

    fn xr_rs_owner_event(it: *mut Owner, packet: *mut NetPacket, what: u16) {
        if what == ev::INFO_TRANSFER {
            Owner::event(it, &mut *packet);
        }
    }

    fn xr_rs_owner_frame(it: *mut Owner) {
        Owner::frame(it)
    }

    fn xr_rs_owner_gets_bolt(it: *mut Owner) {
        Owner::gets_bolt(it)
    }
}
