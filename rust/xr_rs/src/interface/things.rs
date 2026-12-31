//! What the player's menu, the shelves in it and the cards ask things and people, and what they do with them. Of a class that is still
//! C++ there is a `CInventoryItem*` here ([`Thing`]), a `CInventoryOwner*` ([`Person`]) and a `CInventoryBox*` ([`Chest`]).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)]

use super::game_host::{tell_sale, tell_trade};
use crate::player::Player;
use super::game_windows;
use super::grid::Looks;
use super::page::{said, Control, Settings};
use super::player_menu::{kind, slot, About, Chest, Deed, Facts, Mode, Person, Place, Thing, Which};
use super::shelf::{self, Class, Wear};
use crate::alife::known;
use crate::things::viewer;
use crate::actor_condition::{zone_max_power, Actor};
use crate::condition::Condition;
use crate::configs::{self, SharedStr};
use crate::creatures;
use crate::game_server::events::ev;
use crate::game_settings::g_quick_use_slots;
use crate::input::owner::held;
use crate::items::bag::{BagKept, Carried};
use crate::items::guns::{Addon, Gun};
use crate::items::item::Item;
use crate::items::prices::TraderKept;
use crate::rules::trade::Goods;
use crate::items::carried::Worn;
use crate::items::device::{HandDevice, Wanted};
use crate::items::on_screen::Hands;
use crate::items::owner::Owner;
use crate::items::pda::{self, HeldPda, PDA_SLOT};
use crate::items::small::{self, Dressed};
use crate::math::IRect;
use crate::object::{Kind, Object};
use crate::scripts::ask::{self, ask, ask_text};
use crate::scripts::bind::offer::{Pointer, Text};
use crate::scripts::owners::Carrier;
use crate::scripts::player::trader_of;
use crate::scripts::rays::object_for_scripts;
use crate::scripts::records::GameObject;
use crate::whole;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

const NO_SLOT: u16 = 0;
/// `CInventoryItem::EIIFlags`
const BELT: u16 = 1 << 3;
const BAG: u16 = 1 << 4;
const USES_CONDITION: u16 = 1 << 6;
const QUEST: u16 = 1 << 11;
/// `DIK_LCONTROL`
const LEFT_CONTROL: i32 = 0x1D;

// ---- one thing ----

/// What Rust has of a suit
unsafe fn suit<'a>(thing: Object) -> Option<&'a Worn> {
    Dressed::of(thing).filter(|_| thing.is(Kind::Outfit)).map(|it| it.own)
}
/// What Rust has of it
pub unsafe fn it<'a>(thing: Thing) -> &'a Item {
    &*Item::of_class(thing)
}
pub unsafe fn object(thing: Thing) -> Object {
    it(thing).object
}
unsafe fn for_script(thing: Thing) -> Pointer<GameObject> {
    if thing.is_null() { Pointer(null_mut()) } else { object_for_scripts(object(thing).address().cast()) }
}
pub unsafe fn section(thing: Thing) -> SharedStr {
    object(thing).section()
}
/// Where it is on the picture with all icons: corner and size in cells
pub unsafe fn icon(thing: Thing, for_upgrades: bool) -> [i32; 4] {
    Item::icon_place(Item::of_class(thing), for_upgrades)
}
pub unsafe fn condition(thing: Thing) -> f32 {
    it(thing).thing.condition
}
pub unsafe fn gun(thing: Thing) -> Gun {
    Gun::of(object(thing)).expect("only weapons are asked this")
}
/// What its section says there
unsafe fn line(section: SharedStr, name: &CStr) -> Option<&'static CStr> {
    let from = Settings(said(section.c_text()));
    from.has(name).then(|| from.text(name))
}
unsafe fn is_said(section: SharedStr, name: &CStr) -> bool {
    let from = Settings(said(section.c_text()));
    from.has(name) && from.is_on(name)
}
/// The bag of who has it
unsafe fn its_bag<'a>(thing: Thing) -> Option<&'a BagKept> {
    let it = it(thing);
    let holder = it.object.parent().filter(|_| !it.bag.is_null())?;
    Some(Carrier::of(holder)?.bag())
}
unsafe fn is_in_its_slot(thing: Thing) -> bool {
    its_bag(thing).is_some_and(|bag| bag.in_slot(it(thing).thing.place >> 10).item() == thing)
}
fn holder(thing: Object) -> u16 {
    thing.parent().map_or(u16::MAX, Object::id)
}

unsafe fn kinds(thing: Object) -> u32 {
    let all = [
        (Kind::WeaponAmmo, kind::AMMO),
        (Kind::Weapon, kind::WEAPON),
        (Kind::Scope, kind::SCOPE),
        (Kind::Silencer, kind::SILENCER),
        (Kind::GrenadeLauncher, kind::LAUNCHER),
        (Kind::Outfit, kind::OUTFIT),
        (Kind::Helmet, kind::HELMET),
        (Kind::EatableItem, kind::EDIBLE | kind::QUICK),
        (Kind::Artefact, kind::ARTEFACT),
    ];
    let sorts = small::sorts(thing);
    let magazined = if crate::items::gun::Arm::with_magazine(thing).is_some() { kind::MAGAZINED } else { 0 };
    let more = [(small::BACKPACK, kind::BACKPACK), (small::MEDICINE, kind::MEDICINE), (small::BOTTLE, kind::BOTTLE)];
    let more = more.into_iter().filter(|&(sort, _)| sorts & sort != 0).map(|(_, bit)| bit);
    all.into_iter().filter(|&(kind, _)| thing.is(kind)).map(|(_, bit)| bit).chain(more).fold(magazined, |all, bit| all | bit)
}
pub unsafe fn facts(thing: Thing) -> Facts {
    let (it, object) = (it(thing), object(thing));
    let (place, flags) = (it.thing.place, it.thing.flags);
    let suit = suit(object);
    let icon = icon(thing, false);
    Facts {
        section: object.section().c_text(),
        section_key: object.section().value as u64,
        group: it.kind.c_text(),
        name: it.name.c_text(),
        kinds: kinds(object),
        width: icon[2],
        height: icon[3],
        id: object.id(),
        owner: holder(object),
        slot: place >> 10,
        lies_in_slot: place >> 4 & 63,
        lies: u32::from(place & 15),
        condition: it.thing.condition,
        uses: small::food(object).map_or(0, |food| food.most.into()),
        is_quest: flags & QUEST != 0,
        is_for_belt: flags & BELT != 0,
        is_for_bag: flags & BAG != 0,
        is_useful: object.is_useful(),
        can_be_sold: Item::can_trade(Item::of_class(thing)),
        is_worn: it.thing.highlighted && is_in_its_slot(thing),
        allows_helmet: suit.is_none_or(|suit| suit.takes_helmet),
        allows_backpack: suit.is_none_or(|suit| suit.takes_backpack),
    }
}
pub unsafe fn weight(thing: Thing) -> f32 {
    Item::weighs(Item::of_class(thing))
}
/// Without what its class adds, such as the rounds in a box
pub unsafe fn plain_weight(thing: Thing) -> f32 {
    it(thing).thing.weight
}

// ---- weapons ----

/// Can the second be put on the first?
pub unsafe fn can_attach(thing: Thing, addon: Thing) -> bool {
    Gun::of_item(thing).is_some_and(|gun| gun.takes_addon(Carried::of_class(addon).object()))
}
pub unsafe fn attach(thing: Thing, addon: Thing) {
    if let Some(gun) = Gun::of_item(thing) {
        gun.put_on(Carried::of_class(addon).object());
    }
}
fn addon(which: u32) -> Addon {
    match which {
        kind::LAUNCHER => Addon::Launcher,
        kind::SCOPE => Addon::Scope,
        _ => Addon::Silencer,
    }
}
/// Of a weapon: is there one that can be taken off? One of `kind::ADDONS`
pub unsafe fn has_addon(thing: Thing, which: u32) -> bool {
    gun(thing).has(addon(which))
}
pub unsafe fn detach(thing: Thing, which: u32) {
    gun(thing).take_off(addon(which));
}
pub unsafe fn has_rounds(thing: Thing) -> bool {
    gun(thing).rounds() != 0
}
pub unsafe fn unload(thing: Thing) {
    gun(thing).unload(true);
}
pub unsafe fn needs_ammo(thing: Thing) -> bool {
    !gun(thing).ammo().is_empty() || !gun(thing).grenades().is_empty()
}
/// Ammo for a weapon
pub unsafe fn fits_into(ammo: Thing, weapon: Thing) -> bool {
    let (section, gun) = (section(ammo).value, gun(weapon));
    gun.ammo().iter().chain(gun.grenades()).any(|kind| kind.value == section)
}

// ---- using it ----

pub unsafe fn toggle_device(thing: Thing) {
    if let Some(device) = HandDevice::of(object(thing)) {
        device.toggle(Hands::now().is_some_and(|hands| hands.in_right().is_some()), Wanted::Other);
    }
}
pub unsafe fn can_play(thing: Thing) -> bool {
    pda::of_thing(object(thing)).is_some_and(|pda| pda.play_script(false))
}
pub unsafe fn play_it(thing: Thing) {
    if let Some(pda) = pda::of_thing(object(thing)) {
        pda.play_script(true);
    }
}
/// The entry to use it that its section names
pub unsafe fn use_text(thing: Thing) -> Option<&'static CStr> {
    line(section(thing), c"default_use_text")
}
unsafe fn use_script(thing: Thing, index: u32, ending: &str) -> Option<&'static CStr> {
    line(section(thing), &CString::new(format!("use{index}{ending}")).unwrap_or_default())
}
/// An entry of its scripts, from 1 to 10
pub unsafe fn script_text(thing: Thing, index: u32) -> Option<CString> {
    ask_text(use_script(thing, index, "_functor")?, (for_script(thing),))
}
/// The script has done something, and it is used up.
pub unsafe fn script_use(thing: Thing, index: u32) -> bool {
    use_script(thing, index, "_action_functor").is_some_and(|name| ask::<bool>(name, (for_script(thing),)) == Some(true))
}

// ---- quick slots ----

fn quick_slot(index: u32) -> *mut [u8; 32] {
    unsafe { g_quick_use_slots.as_ptr() }.cast::<[u8; 32]>().wrapping_add(index as usize)
}
/// The name of the thing in a quick slot
pub unsafe fn quick(index: u32) -> CString {
    CStr::from_ptr(quick_slot(index).cast::<c_char>()).to_owned()
}
pub unsafe fn set_quick(index: u32, name: &CStr) {
    let name = name.to_bytes();
    let mut slot = [0; 32];
    let length = name.len().min(slot.len() - 1);
    slot[..length].copy_from_slice(&name[..length]);
    *quick_slot(index) = slot;
}
pub fn is_control_held() -> bool {
    held(LEFT_CONTROL)
}

// ---- people and boxes ----

pub unsafe fn carrier(person: Person) -> Carrier {
    Carrier::of_class(person)
}
pub unsafe fn body(person: Person) -> Object {
    whole::game().find_any(carrier(person).number()).expect("who trades or is searched is there")
}
/// Whom the game is seen as, if that is the player
pub unsafe fn player() -> Option<Object> {
    viewer().filter(|who| who.is(Kind::Actor))
}
pub unsafe fn player_class() -> Person {
    player().and_then(|who| Carrier::of(who)).map_or(null_mut(), |who| who.address())
}
/// `GetPDA`: the one that is in its slot
pub unsafe fn pda_of(player: Object) -> Option<HeldPda> {
    let thing = Owner::bag(Owner::of(player)?).in_slot(PDA_SLOT);
    if thing.is_there() { pda::of_thing(thing.object()) } else { None }
}
/// How the player is
pub unsafe fn condition_of(player: Object) -> *mut Condition {
    core::ptr::from_mut(Player::of(player).expect("the player").condition())
}
pub unsafe fn owner_of(thing: Thing) -> Person {
    let holder = object(thing).parent().and_then(|who| Carrier::of(who));
    holder.map_or(null_mut(), |who| who.address())
}
pub unsafe fn about(person: Person) -> About {
    let (who, body) = (carrier(person), body(person));
    let suit = suit_of(who.bag()).and_then(|it| suit(it));
    let is_monster = body.is(Kind::BaseMonster);
    let at = body.position();
    About {
        at: [at.x, at.y, at.z],
        money: who.own().money,
        frame: who.bag().changed_on_frame(),
        belt_width: who.bag().belt_width(),
        id: who.number(),
        has_suit: suit.is_some(),
        allows_helmet: suit.is_none_or(|suit| suit.takes_helmet),
        allows_backpack: suit.is_none_or(|suit| suit.takes_backpack),
        is_monster,
        is_rich: !is_monster && who.has_endless_money(),
        is_alive: who.is_alive(),
        can_be_given: who.own().can_be_searched,
        does_not_mind: who.own().becomes_aware,
    }
}
/// The suit that somebody wears
unsafe fn suit_of(bag: &BagKept) -> Option<Object> {
    worn_in(bag, slot::OUTFIT, Kind::Outfit)
}
pub unsafe fn worn_in(bag: &BagKept, slot: u32, kind: Kind) -> Option<Object> {
    let thing = bag.in_slot(slot as u16);
    thing.is_there().then(|| object(thing.item())).filter(|thing| thing.is(kind))
}
/// What they carry and could carry
pub unsafe fn load(person: Person) -> [f32; 2] {
    let bag = carrier(person).bag();
    bag.weigh();
    [bag.weight(), bag.most_carried()]
}
pub unsafe fn things(person: Person, which: Which) -> Vec<Thing> {
    let who = carrier(person);
    let bag = who.bag();
    let mut all = Vec::new();
    let mut add = |thing: Carried| all.push(thing.item());
    match which {
        Which::Belt => bag.belt.iter().for_each(add),
        Which::Bag => bag.bag.iter().for_each(add),
        Which::ForSale => bag.each_wanted(true, false, &mut add),
        Which::Found => bag.each_wanted(false, who.is_alive(), &mut add),
    }
    all
}
pub unsafe fn in_slot(person: Person, slot: u32) -> Thing {
    carrier(person).bag().in_slot(slot as u16).item()
}
/// The player always keeps what is in it.
pub unsafe fn is_fixed(person: Person, slot: u32) -> bool {
    carrier(person).bag().is_persistent(slot as u16)
}
pub unsafe fn fits_slot(person: Person, slot: u32) -> bool {
    carrier(person).bag().fits_slot(slot as u16)
}
pub unsafe fn to_slot(person: Person, thing: Thing, slot: u32) -> bool {
    carrier(person).bag().to_slot(slot as u16, Carried::of_class(thing), true, false)
}
pub unsafe fn is_in_bag(person: Person, thing: Thing) -> bool {
    carrier(person).bag().bag.has(Carried::of_class(thing))
}
pub unsafe fn fits_bag(person: Person, thing: Thing) -> bool {
    carrier(person).bag().fits_bag(Carried::of_class(thing))
}
pub unsafe fn to_bag(person: Person, thing: Thing) -> bool {
    carrier(person).bag().to_bag(Carried::of_class(thing), false)
}
pub unsafe fn fits_belt(person: Person, thing: Thing) -> bool {
    carrier(person).bag().fits_belt(Carried::of_class(thing))
}
pub unsafe fn to_belt(person: Person, thing: Thing) -> bool {
    carrier(person).bag().to_belt(Carried::of_class(thing), false)
}
/// One with this name that they have, or null
pub unsafe fn owned(person: Person, name: &CStr) -> Thing {
    carrier(person).bag().useful(name).item()
}
/// The weapon in the player's hands counts its rounds again.
pub unsafe fn count_ammo(person: Person) {
    if !body(person).is(Kind::Actor) {
        return;
    }
    let thing = carrier(person).bag().in_hands();
    if let Some(gun) = thing.is_there().then(|| object(thing.item())).and_then(Gun::of) {
        gun.count_again();
    }
}

/// Its number, where it is, and whether something can be put into it
pub unsafe fn chest(chest: Chest) -> (u16, [f32; 3], bool) {
    let (id, kept) = Carrier::chest(chest);
    let at = whole::game().find_any(id).expect("the box is there").position();
    (id, [at.x, at.y, at.z], (*kept).can_take)
}
pub unsafe fn chest_things(chest: Chest) -> Vec<Thing> {
    let (_, kept) = Carrier::chest(chest);
    let all = (0..).map_while(|at| (*kept).id(at));
    all.filter_map(|id| Item::of(whole::game().find_any(id)?)).map(Item::class).collect()
}
pub unsafe fn use_chest(chest: Chest, on: bool) {
    (*Carrier::chest(chest).1).use_it(on);
}

/// A body tells what it knew.
pub unsafe fn learn(player: Person, body: Person) {
    const GE_INFO_TRANSFER: u16 = 15;
    let to = carrier(player).number();
    for info in known::take_infos(carrier(body).number()) {
        let mut packet = creatures::event(GE_INFO_TRANSFER, to);
        creatures::put(packet.w_u16(0).and_then(|()| packet.w_string_z(info.to_bytes())).and_then(|()| packet.w_u8(1)));
        creatures::send(packet);
    }
}

/// What the player took that does this, `EBoostParams`, and that still works
pub unsafe fn boosted(condition: *mut Condition, what: u32) -> f32 {
    (*condition).player.as_ref().and_then(|player| player.boosters().iter().find(|booster| booster.kind == what)).map_or(0.0, |booster| booster.value)
}

// ---- events ----

fn tell(event: u16, to: u16, number: u16) {
    // SAFETY: a level runs
    unsafe {
        let mut packet = creatures::event(event, to);
        creatures::put(packet.w_u16(number));
        creatures::send(packet);
    }
}
/// From one to another, by their numbers
pub fn pass_on(from: u16, to: u16, thing: u16) {
    tell(ev::TRADE_SELL, from, thing);
    tell(ev::TRADE_BUY, to, thing);
}
/// What the player wants to do with a thing, which may be somebody else's still
unsafe fn wish(event: u16, thing: Object, player: u16, to_its_owner: bool, slot: u16) {
    if holder(thing) != player {
        pass_on(holder(thing), player, thing.id());
    }
    let to = if to_its_owner { holder(thing) } else { player };
    let mut packet = creatures::event(event, to);
    creatures::put(packet.w_u16(thing.id()));
    if slot != NO_SLOT {
        creatures::put(packet.w_u16(slot).and_then(|()| packet.w_u8(0))); // it comes into the hands, too
    }
    creatures::send(packet);
}
pub unsafe fn order(deed: Deed, thing: Thing, player: Person, slot: u32) {
    let me = carrier(player).number();
    match deed {
        Deed::ToSlot => wish(ev::ITEM_TO_SLOT, object(thing), me, true, slot as u16),
        Deed::ToBelt => wish(ev::ITEM_TO_BELT, object(thing), me, true, NO_SLOT),
        Deed::ToBag => wish(ev::ITEM_TO_RUCK, object(thing), me, true, NO_SLOT),
        Deed::Eat => wish(ev::ITEM_EAT, object(thing), me, false, NO_SLOT),
        Deed::Throw => {
            assert!(holder(object(thing)) == me, "only what the player has can be thrown away");
            tell(ev::REJECT, me, object(thing).id());
        }
        Deed::Activate => tell(ev::ACTIVATE_SLOT, me, slot as u16),
    }
}

// ---- trade ----

pub unsafe fn trade(person: Person, on: bool) {
    carrier(person).own().trades = on;
    if !on {
        if let Some(windows) = game_windows::now() {
            windows.hide_menu();
        }
    }
}
/// What somebody buys and sells
pub unsafe fn trader(person: Person) -> *const TraderKept {
    trader_of(body(person))
}
pub unsafe fn goods(thing: Thing) -> Goods {
    let food = small::food(object(thing));
    let cost = Item::costs(Item::of_class(thing));
    let (most, left) = food.map_or((0, 0), |food| (food.most.into(), food.left.into()));
    Goods { cost, condition: condition(thing), most_uses: most, uses: left }
}
/// Of the partner to the player
pub unsafe fn attitude(partner: Person, player: Person) -> i32 {
    carrier(partner).attitude(&carrier(player))
}
/// The answer of a function that the scripts must have
unsafe fn needed<R>(name: &CStr, answer: Option<R>) -> R {
    answer.unwrap_or_else(|| {
        configs::stop(&[b"There is no script function ", name.to_bytes()].concat());
        std::process::abort()
    })
}
/// A script says it.
pub unsafe fn discount(partner: Person, buys: bool) -> f32 {
    let name = if buys { c"trade_manager.get_buy_discount" } else { c"trade_manager.get_sell_discount" };
    needed(name, ask(name, (f64::from(carrier(partner).number()),)))
}
pub unsafe fn pay(partner: Person, takes: u32, gives: u32) {
    let partner = body(partner);
    if partner.is(Kind::Trader) {
        tell_trade(partner, takes, gives);
    }
}
pub unsafe fn hand_over(seller: Person, buyer: Person, thing: Thing, price: u32, player_sells: bool) {
    let [seller, buyer] = [seller, buyer].map(|who| carrier(who));
    let id = object(thing).id();
    tell(ev::TRADE_SELL, seller.number(), id);
    seller.count_money(seller.own().money.wrapping_add(price));
    tell(ev::TRADE_BUY, buyer.number(), id);
    buyer.count_money(buyer.own().money.wrapping_sub(price));
    tell_sale(creatures::actor(), object(thing), player_sells, price);
}
pub unsafe fn show_money(person: Person) {
    carrier(person).set_money(carrier(person).own().money);
}
/// Who has it gives it away.
pub unsafe fn is_for_sale(thing: Thing) -> bool {
    let is = Item::is_offered(Item::of_class(thing));
    if !is {
        crate::text_and_console::settings::say(format!("! Partner can`t cell item ({})", it(thing).name.c_str().unwrap_or_default().to_string_lossy()));
    }
    is
}

// ---- scripts ----

pub unsafe fn mode_changed(mode: Mode) {
    if !ask::tell(c"actor_menu.actor_menu_mode", (f64::from(mode as u32),)) {
        configs::stop(b"There is no script function actor_menu.actor_menu_mode");
    }
}
/// `false`: the script does not want the menu to do more.
pub unsafe fn dropped_on(thing: Thing, onto: Thing, from: Place, to: Place) -> bool {
    let values = (for_script(thing), for_script(onto), f64::from(from as u32), f64::from(to as u32));
    ask(c"actor_menu_inventory.CUIActorMenu_OnItemDropped", values).unwrap_or(true)
}
pub unsafe fn under_cursor(thing: Thing, is_there: bool) {
    let object = for_script(thing);
    if !object.0.is_null() {
        let name = if is_there { c"actor_menu_inventory.CUIActorMenu_OnItemFocusReceive" } else { c"actor_menu_inventory.CUIActorMenu_OnItemFocusLost" };
        ask::tell(name, (object,));
    }
}
pub unsafe fn can_be_donated(partner: Person, thing: Thing) -> bool {
    let partner = object_for_scripts(body(partner).address().cast());
    ask(c"actor_menu_inventory.CUIActorMenu_DonateCurrentItem", (partner, for_script(thing))).unwrap_or(true)
}
pub unsafe fn is_repaired_always(thing: Thing) -> bool {
    is_said(it(thing).section, c"allow_repair")
}
/// What scripts want to know for a repair
unsafe fn worn_out(thing: Thing) -> (Text, f64) {
    (Text(it(thing).section.c_text()), condition(thing).into())
}
pub unsafe fn can_repair(partner: Person, thing: Thing) -> bool {
    let (name, (section, condition)) = (c"inventory_upgrades.can_repair_item", worn_out(thing));
    needed(name, ask(name, (section, condition, carrier(partner).profile())))
}
pub unsafe fn can_afford(thing: Thing) -> bool {
    let name = c"inventory_upgrades.can_afford_repair_item";
    needed(name, ask(name, worn_out(thing)))
}
/// Or why it cannot be repaired
pub unsafe fn repair_question(partner: Person, thing: Thing, can_repair: bool) -> CString {
    let (name, (section, condition)) = (c"inventory_upgrades.question_repair_item", worn_out(thing));
    if !ask::exists(name) {
        needed::<()>(name, None);
    }
    ask_text(name, (section, condition, can_repair, carrier(partner).profile())).unwrap_or_default()
}
/// The script takes the money, and it is as new.
pub unsafe fn repair(thing: Thing) {
    let name = c"inventory_upgrades.effect_repair_item";
    if !ask::tell(name, worn_out(thing)) {
        needed::<()>(name, None);
    }
    (*Item::of_class(thing)).thing.condition = 1.0;
}
pub unsafe fn can_upgrade(partner: Person, thing: Thing) -> bool {
    let name = c"inventory_upgrades.can_upgrade_item";
    needed(name, ask(name, (Text(it(thing).section.c_text()), carrier(partner).profile())))
}

// ---- icons ----

/// The page of upgrades shows it large. False: there is no picture of it.
pub unsafe fn picture(thing: Thing, on: Control) -> Option<[i32; 4]> {
    let object = object(thing);
    let gun = Gun::of(object);
    if gun.is_none() && !object.is(Kind::Outfit) && !object.is(Kind::Helmet) && small::sorts(object) & small::BACKPACK == 0 {
        return None;
    }
    let is_gun = gun.is_some_and(|gun| !gun.looks().is_rpg7);
    on.picture_from(Some(if is_gun { c"ui\\ui_actor_weapons" } else { c"ui\\ui_actor_armor" }));
    Some(icon(thing, true))
}
/// It has got an upgrade, which scripts hear.
pub unsafe fn told(thing: Thing, upgrade: &CStr) {
    ask::tell(c"inventory_upgrades.effect_upgrade_item", (for_script(thing), Text(upgrade.as_ptr())));
}
pub unsafe fn upgrades<'a>(thing: Thing) -> &'a [SharedStr] {
    Item::upgrades(Item::of_class(thing))
}
pub unsafe fn has_upgrades(thing: Thing) -> bool {
    !upgrades(thing).is_empty()
}
pub unsafe fn has_same_upgrades(a: Thing, b: Thing) -> bool {
    Item::is_upgraded_as(Item::of_class(a), Item::of_class(b))
}
pub unsafe fn icon_facts(thing: Thing) -> shelf::Facts {
    let object = object(thing);
    let class = if object.is(Kind::WeaponAmmo) {
        Class::Ammo
    } else if object.is(Kind::Weapon) {
        Class::Weapon
    } else {
        Class::Plain
    };
    shelf::Facts { section: it(thing).section.c_text(), class, icon: icon(thing, false) }
}
unsafe fn rect(thing: Thing, for_upgrades: bool) -> IRect {
    let [x1, y1, x2, y2] = icon(thing, for_upgrades);
    IRect { x1, y1, x2, y2 }
}
pub unsafe fn looks(thing: Thing) -> Looks {
    let (it, food) = (it(thing), small::food(object(thing)));
    Looks {
        texts: [section(thing), it.name, it.short_name, it.description].map(|text| text.value as usize),
        // The same upgrades can look different in another order.
        icon: rect(thing, false),
        upgrade_icon: rect(thing, true),
        condition: it.thing.condition,
        can_be_eaten: food.is_some().into(),
        started: food.is_some_and(|food| food.left != food.most).into(),
    }
}
/// It is in its slot, or the settings forbid stacks of it.
pub unsafe fn lies_alone(thing: Thing) -> bool {
    !it(thing).bag.is_null() && (is_in_its_slot(thing) || is_said(it(thing).section, c"dont_stack"))
}
/// None: it does not wear out.
pub unsafe fn wear(thing: Thing) -> Option<Wear> {
    let it = it(thing);
    let food = small::food(it.object);
    let (most, left) = food.map_or((0, 0), |food| (food.most, food.left));
    (it.thing.flags & USES_CONDITION != 0).then_some(Wear { condition: it.thing.condition, most, left })
}
pub unsafe fn rounds(thing: Thing) -> u32 {
    small::cartridges(object(thing)).map_or(0, |all| all.left.into())
}

// ---- cards ----

/// What a script makes of a text
unsafe fn told_by_script(function: &CStr, thing: Thing, text: SharedStr) -> CString {
    let own = || text.c_str().unwrap_or_default().to_owned();
    if ask::exists(function) { ask_text(function, (for_script(thing), Text(text.c_text()))).unwrap_or_default() } else { own() }
}
pub unsafe fn name(thing: Thing) -> CString {
    told_by_script(c"ui_item.item_name", thing, it(thing).name)
}
pub unsafe fn description(thing: Thing) -> CString {
    told_by_script(c"ui_item.item_description", thing, it(thing).description)
}
pub unsafe fn is_food(thing: Thing) -> bool {
    object(thing).is(Kind::EatableItem)
}

/// A suit or a helmet
pub struct Armor {
    dressed: Dressed<'static>,
    pub is_suit: bool,
    pub condition: f32,
}
impl Armor {
    /// None: it is neither.
    pub unsafe fn of(thing: Thing) -> Option<Armor> {
        let object = object(thing);
        Some(Armor { dressed: Dressed::of(object)?, is_suit: object.is(Kind::Outfit), condition: condition(thing) })
    }
    pub fn holds_off(&self, hit: usize) -> f32 {
        self.dressed.holds_off(hit)
    }
    /// Of a suit at the chest, of a helmet at the head
    pub unsafe fn against_bullets(&self) -> f32 {
        let bone = if self.is_suit { c"bip01_spine" } else { c"bip01_head" };
        player().map_or(0.0, |player| self.dressed.at(bone, player))
    }
}

/// Fire rate, accuracy, handling and damage, from scripts
pub unsafe fn weapon(thing: Thing) -> [f32; 4] {
    let upgrades = Item::upgrades_text(Item::of_class(thing));
    [c"ui_wpn_params.GetRPM", c"ui_wpn_params.GetAccuracy", c"ui_wpn_params.GetHandling", c"ui_wpn_params.GetDamage"]
        .map(|name| needed(name, ask(name, (Text(section(thing).c_text()), Text(upgrades.as_ptr())))))
}
/// How much fits into its magazine. -1: it is no weapon.
pub unsafe fn magazine(thing: Thing) -> i32 {
    Gun::of(object(thing)).map_or(-1, |gun| gun.room())
}

/// The most there can be of an influence, of protection against a hit, and against bullets
unsafe fn most(of: impl FnOnce(&Actor) -> f32) -> f32 {
    let condition = player().and_then(|player| condition_of(player).as_ref()?.player.as_ref());
    condition.map_or(1.0, |player| of(&player.actor))
}
pub unsafe fn most_influence(influence: u32) -> f32 {
    most(|player| player.zone_max_power.get(influence as usize).copied().unwrap_or(1.0))
}
pub unsafe fn most_hit(hit: u32) -> f32 {
    most(|player| zone_max_power(player, hit))
}
pub unsafe fn most_bullet() -> f32 {
    most(|player| player.max_fire_wound_protection)
}
