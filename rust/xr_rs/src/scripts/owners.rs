//! What scripts do with somebody who carries things (`game_object`, `CInventoryOwner`, `CInventoryBox`): the things and where they
//! are, their weight, money, whom somebody likes, who somebody is, and whether one can talk and trade with him.
//!
//! What moves a thing from one to another is only sent here, as an event. The server gets it, and the things move later.

use super::bind::offer::{known, offer, overload, Answer, Any, ByValue, Choice, LuaFunction, Nothing, Pointer, Text};
use super::lua::{lua, State};
use super::records::GameObject;
use super::engine::engine;
use super::errors::Kind as Error;
use super::game_class::{game_class, GameClass};
use super::{listeners, people, world};
use crate::engine_core::say::say;
use crate::game_server::events::ev;
use crate::game_settings::lua_busy_hands_debug;
use crate::items::chest::Kept;
use crate::items::small;
use crate::mutants::beast::Beast;
use crate::{the_level, whole};
use crate::items::bag::{BagKept, Carried, Chest};
use crate::items::owner::Owner;
use crate::configs::SharedStr;
use crate::entities::fields::set_text;
use crate::math::Vec3;
use crate::object::Kind;
use crate::rules::relations::{self as sides, By, Person};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;
use std::ffi::CString;

/// `CGameObject`
pub struct Object([u8; 0]);
/// `CInventoryOwner`
pub struct InventoryOwner([u8; 0]);
known!(InventoryOwner = "CInventoryOwner@");

game_class! {
    /// `CInventoryBox`
    InventoryBox = "CInventoryBox@";
}

/// Somebody who carries things
#[derive(Clone, Copy)]
pub struct Carrier {
    own: *mut Owner,
    id: u16,
}

/// A box with things
#[derive(Clone, Copy)]
pub struct ChestOf {
    it: crate::object::Object,
    chest: *mut Chest,
}

const NO_TEXT: Text = Text(core::ptr::null());
/// `CInventoryItem::FdropManual`, `FCanTrade`
const TO_DROP: u16 = 1;
const CAN_TRADE: u16 = 1 << 2;
/// Where C++ ended the game
const GONE: &str = "Accessing destroyed object";
const NO_OBJECT: &str = "a game object is missing";
const NO_ITEM: &str = "this is no thing that can be carried";
const NO_OWNER: &str = "this is nobody who can carry things";

pub(super) type G = *mut GameObject;
pub(super) type Try<T> = Result<T, &'static str>;

pub(crate) fn complain(line: String) {
    unsafe { engine().script_log(Error::Error, line.as_bytes()) }
}

pub(super) unsafe fn shown(t: Text) -> String {
    if t.0.is_null() { "(null)".into() } else { CStr::from_ptr(t.0).to_string_lossy().into_owned() }
}

unsafe fn send(event: u16, to: u16, parts: &[&[u8]]) {
    whole::send_event(event, to, |packet| parts.iter().for_each(|part| packet.w(part).expect("an event of a script is short")));
}

/// Sends the number of a thing.
unsafe fn send_thing(event: u16, to: u16, thing: u16) {
    send(event, to, &[&thing.to_le_bytes()]);
}

/// What a script means by a game object. If it is gone the script ends with an error, and the log has more about it if it is told to.
pub(super) unsafe fn object(g: G) -> Try<*mut Object> {
    match listeners::there(g) {
        Some(object) => Ok(object.address().cast()),
        None => {
            if lua_busy_hands_debug.get() != 0 {
                say(format!("! [BusyHandsDebug] Error: {GONE}"));
                engine().print_stack();
                engine().tell_busy_hands();
            }
            Err(GONE)
        }
    }
}

/// One that a script gives as an argument
pub(crate) unsafe fn given(g: Pointer<GameObject>) -> Try<*mut Object> {
    if g.0.is_null() { Err(NO_OBJECT) } else { object(g.0) }
}

/// As the rest of the game knows it
pub(super) fn seen(o: *mut Object) -> Option<crate::object::Object> {
    crate::object::Object::new(o.cast())
}

/// Its number. The object is there.
fn id(o: *mut Object) -> u16 {
    seen(o).map_or(u16::MAX, crate::object::Object::id)
}

pub(super) unsafe fn carrier(o: *mut Object) -> Option<Carrier> {
    let object = seen(o)?;
    Owner::of(object).map(|own| Carrier { own, id: object.id() })
}

pub(super) unsafe fn item(o: *mut Object) -> Option<Carried> {
    let it = Carried::of(seen(o)?);
    it.is_there().then_some(it)
}

unsafe fn chest(o: *mut Object) -> Option<ChestOf> {
    let it = seen(o)?;
    it.whole::<Kept>().map(|kept| ChestOf { it, chest: Kept::chest(kept) })
}

/// Its number, which [`Carried::id`] only knows once somebody has it
pub(super) fn id_of(thing: Carried) -> u16 {
    thing.object().id()
}

pub(super) unsafe fn face(thing: Carried) -> Pointer<GameObject> {
    Pointer(if thing.is_there() { thing.object().for_scripts().0 } else { null_mut() })
}

/// What scripts have for an object with this number, null if there is none
unsafe fn by_id(id: u16) -> G {
    whole::game().find_any(id).map_or(null_mut(), |object| object.for_scripts().0)
}

/// What a function does not find, and says so
#[derive(Clone, Copy)]
pub(super) enum Miss {
    Quiet,
    /// The whole line
    Line(&'static str),
    /// `CInventoryOwner [stalker]: cannot access class member money!`
    Member(&'static str, &'static str),
}

impl Miss {
    pub(super) unsafe fn tell(self, o: *mut Object) {
        match self {
            Miss::Quiet => (),
            Miss::Line(line) => complain(line.into()),
            Miss::Member(class, member) => {
                complain(format!("{class} [{}]: cannot access class member {member}!", shown(Text(seen(o).map_or(core::ptr::null(), |o| o.section().c_text())))));
            }
        }
    }
}

const fn owner_member(member: &'static str) -> Miss {
    Miss::Member("CInventoryOwner", member)
}

/// Does something with somebody who carries things, or says that it is none.
unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Carrier) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match carrier(o) {
        Some(owner) => does(owner),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

/// What Rust itself asks, not only scripts
impl Carrier {
    /// None: that one carries nothing.
    pub(crate) unsafe fn of(who: crate::object::Object) -> Option<Carrier> {
        carrier(who.address().cast())
    }
    pub(crate) unsafe fn has_info(&self, info: &CStr) -> bool {
        Owner::has_info(self.own, info.as_ptr())
    }
    /// Gets to know it, or forgets it.
    pub(crate) unsafe fn tell_info(&self, info: &CStr, is_new: bool) {
        Owner::tell_info(self.own, info.as_ptr(), is_new);
    }
    /// What the player can talk about with this one
    pub(crate) unsafe fn dialogs(&self) -> Vec<CString> {
        Owner::who(self.own).character().dialogs.iter().map(|name| name.c_str().unwrap_or_default().to_owned()).collect()
    }
    pub(crate) unsafe fn name(&self) -> CString {
        Owner::name(self.own).c_str().unwrap_or_default().to_owned()
    }
    /// It talks with nobody any more.
    pub(crate) unsafe fn stop_talk(&self) {
        Owner::stops_talking(self.own);
    }
    /// The `CInventoryOwner`
    pub(crate) fn address(&self) -> *mut c_void {
        Owner::face(self.own)
    }
    /// That of a `CInventoryOwner`
    pub(crate) unsafe fn of_class(it: *mut c_void) -> Carrier {
        carrier_of(it.cast())
    }
    pub(crate) fn number(&self) -> u16 {
        self.id
    }
    /// The profile that the character was made from
    pub(crate) unsafe fn profile(&self) -> Text {
        Text(Owner::who(self.own).profile.c_text())
    }
    pub(crate) unsafe fn has_endless_money(&self) -> bool {
        Owner::is_rich(self.own)
    }
    pub(crate) unsafe fn is_alive(&self) -> bool {
        Owner::lives(self.own)
    }
    /// `set_money`, which nobody is told
    pub(crate) unsafe fn count_money(&self, amount: u32) {
        Owner::has_money(self.own, amount, false);
    }
    /// The number of a `CInventoryBox`, and what Rust has of it
    pub(crate) unsafe fn chest<'a>(it: *mut c_void) -> (u16, &'a mut Chest) {
        let chest = chest_of(it.cast());
        (chest.it.id(), &mut *chest.chest)
    }
    /// `GetRelationType`
    pub(crate) unsafe fn relation(&self, to: &Carrier) -> u32 {
        sides::relation(&self.person(), &to.person())
    }
    pub(crate) unsafe fn community(&self) -> i32 {
        self.person().community()
    }
    /// `GetAttitude`
    pub(crate) unsafe fn attitude(&self, to: &Carrier) -> i32 {
        sides::attitude(&self.person(), &to.person())
    }
}

impl Carrier {
    pub(crate) unsafe fn own<'a>(self) -> &'a mut Owner {
        &mut *self.own
    }

    pub(crate) unsafe fn bag<'a>(self) -> &'a BagKept {
        Owner::bag(self.own)
    }

    /// `set_money`
    pub(crate) unsafe fn set_money(self, amount: u32) {
        Owner::has_money(self.own, amount, true);
    }

    unsafe fn give_money(self, more: i32) {
        if more != 0 {
            self.set_money(world::money(self.own().money, more));
        }
    }

    pub(crate) unsafe fn change_rank(self, by: i32) {
        Owner::set_rank(self.own, self.person().rank().wrapping_add(by));
    }
    pub(crate) unsafe fn change_reputation(self, by: i32) {
        Owner::set_reputation(self.own, self.person().reputation().wrapping_add(by));
    }
    /// How much it cares for its community
    pub(crate) unsafe fn sympathy(self) -> f32 {
        Owner::who(self.own).sympathy
    }
    pub(crate) unsafe fn person(self) -> Person {
        Owner::person(self.own)
    }

    /// The dead one can be searched, and he is locked. Of one who lives nothing changes.
    unsafe fn change_dead(self, change: impl FnOnce(&mut Owner)) {
        if Owner::lives(self.own) {
            return;
        }
        change(self.own());
        send(ev::INV_OWNER_STATUS, self.id, &[&[self.own().can_be_searched as u8, self.own().is_closed as u8]]);
    }
}

// ---- one thing after the other ----

/// Shows a script the things of a list, until it says that it is enough. The script may change the list meanwhile.
unsafe fn each(g: G, ask: LuaFunction, value: Any, miss: Miss, of: impl FnOnce(&BagKept) -> &crate::items::bag::List) -> Try<Nothing> {
    with(g, miss, Nothing, |owner| {
        let list = of(owner.bag());
        let top = (lua().gettop)(ask.l);
        for at in 0..list.len() {
            let Some(thing) = list.get(at) else { break };
            let enough = ask.ask::<bool>((value, face(thing)));
            (lua().settop)(ask.l, top);
            if enough {
                break;
            }
        }
        Nothing
    })
}

/// The same with what somebody would trade or leave behind
unsafe fn each_available(g: G, ask: LuaFunction) -> Try<Nothing> {
    with(g, Miss::Line("CScriptGameObject::ForEachInventoryItems non-CInventoryOwner object !!!"), Nothing, |owner| {
        let mut count = 0;
        owner.bag().each_available(|_| true, |_| count += 1);
        // In Lua's memory, as the script may end this function with an error
        let things = (lua().newuserdata)(ask.l, count * size_of::<Carried>()).cast::<Carried>();
        let mut at = 0;
        owner.bag().each_available(|_| true, |thing| {
            things.add(at).write(thing);
            at += 1;
        });
        let top = (lua().gettop)(ask.l);
        for at in 0..count {
            let enough = ask.ask::<bool>((face(*things.add(at)), Pointer(g)));
            (lua().settop)(ask.l, top);
            if enough {
                break;
            }
        }
        Nothing
    })
}

unsafe fn each_in_box(g: G, ask: LuaFunction, value: Any) -> Try<Nothing> {
    let Some(it) = chest(object(g)?) else {
        complain("CScriptGameObject::IterateInventoryBox non-CInventoryBox object !!!".into());
        return Ok(Nothing);
    };
    let top = (lua().gettop)(ask.l);
    let mut at = 0;
    while let Some(id) = (*it.chest).id(at) {
        at += 1;
        let thing = by_id(id);
        if !thing.is_null() {
            let enough = ask.ask::<bool>((value, Pointer(thing)));
            (lua().settop)(ask.l, top);
            if enough {
                break;
            }
        }
    }
    Ok(Nothing)
}

// ---- looking for things ----

/// `CScriptGameObject [box]: cannot access class member object!`
fn no_things(member: &'static str) -> Miss {
    Miss::Member("CScriptGameObject", member)
}

unsafe fn count(g: G) -> Try<f64> {
    with(g, no_things("GetInventoryObjectCount"), 0.0, |owner| owner.bag().all.len() as f64)
}

/// Things in a box are only known by their numbers.
unsafe fn find(g: G, member: &'static str, in_bag: impl FnOnce(&BagKept) -> Carried, in_box: impl Fn(u16) -> bool) -> Try<Pointer<GameObject>> {
    let o = object(g)?;
    if let Some(owner) = carrier(o) {
        return Ok(face(in_bag(owner.bag())));
    }
    if let Some(it) = chest(o) {
        let found = (0..).map_while(|at| (*it.chest).id(at)).find(|&id| in_box(id));
        return Ok(Pointer(found.map_or(null_mut(), |id| by_id(id))));
    }
    no_things(member).tell(o);
    Ok(Pointer(null_mut()))
}

unsafe fn by_name(g: G, name: Text) -> Try<Pointer<GameObject>> {
    if name.0.is_null() {
        return Err("the name of a section is missing");
    }
    let name = CStr::from_ptr(name.0);
    find(g, "object", |bag| bag.by_name(name), |id| {
        whole::game().find_any(id).is_some_and(|thing| thing.section().c_str() == Some(name))
    })
}

unsafe fn by_index(g: G, index: i32) -> Try<Pointer<GameObject>> {
    with(g, no_things("object"), Pointer(null_mut()), |owner| {
        let thing = usize::try_from(index).ok().and_then(|index| owner.bag().all.get(index));
        if thing.is_none() {
            complain("invalid inventory index!".into());
        }
        face(thing.unwrap_or(Carried::NONE))
    })
}

unsafe fn in_slot(g: G, slot: u32) -> Try<Pointer<GameObject>> {
    with(g, owner_member("item_in_slot"), Pointer(null_mut()), |owner| {
        // One behind the last there is no slot, though there is a place for it
        let is_slot = (1..=u32::from(owner.bag().last_slot())).contains(&slot);
        face(if is_slot { owner.bag().in_slot(slot as u16) } else { Carried::NONE })
    })
}

unsafe fn on_belt(g: G, at: u32) -> Try<Pointer<GameObject>> {
    with(g, owner_member("item_on_belt"), Pointer(null_mut()), |owner| {
        let thing = owner.bag().belt.get(at as usize);
        if thing.is_none() {
            complain("item_on_belt: item id outside belt!".into());
        }
        face(thing.unwrap_or(Carried::NONE))
    })
}

unsafe fn is_on_belt(g: G, thing: Pointer<GameObject>) -> Try<bool> {
    let Some(thing) = item(given(thing)?) else {
        Miss::Member("CInventoryItem", "is_on_belt").tell(object(g)?);
        return Ok(false);
    };
    with(g, owner_member("is_on_belt"), false, |owner| owner.bag().belt.has(thing))
}

// ---- moving things ----

/// Somebody and a thing. If one of them is something else, `miss` is told.
unsafe fn both(g: G, thing: Pointer<GameObject>, miss: &'static str) -> Try<Option<(Carrier, Carried)>> {
    let both = carrier(object(g)?).zip(item(given(thing)?));
    if both.is_none() {
        complain(miss.into());
    }
    Ok(both)
}

/// The same for functions that only ask about the first
unsafe fn moved(g: G, thing: Pointer<GameObject>, miss: &'static str) -> Try<Option<(Carrier, Carried)>> {
    let (owner, thing) = (carrier(object(g)?), item(given(thing)?));
    let Some(owner) = owner else {
        complain(miss.into());
        return Ok(None);
    };
    Ok(Some((owner, thing.ok_or(NO_ITEM)?)))
}

unsafe fn drop_item(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    if let Some((owner, thing)) = both(g, thing, "CScriptGameObject::DropItem non-CInventoryOwner object !!!")? {
        send_thing(ev::REJECT, owner.id, id_of(thing));
    }
    Ok(Nothing)
}

/// The thing goes there even if nobody had it.
unsafe fn drop_at(g: G, thing: Pointer<GameObject>, at: Vec3) -> Try<Nothing> {
    drop_item(g, thing)?;
    let id = id(given(thing)?);
    send(ev::CHANGE_POS, id, &[&at.x.to_le_bytes(), &at.y.to_le_bytes(), &at.z.to_le_bytes()]);
    Ok(Nothing)
}

unsafe fn empty_slot(owner: Carrier, slot: u16) {
    let there = if slot <= owner.bag().last_slot() { owner.bag().in_slot(slot) } else { Carried::NONE };
    if there.is_there() {
        send_thing(ev::ITEM_TO_RUCK, owner.id, id_of(there));
    }
}

unsafe fn send_to_slot(owner: Carrier, thing: Carried, slot: u16, stays_away: bool) {
    empty_slot(owner, slot);
    send(ev::ITEM_TO_SLOT, owner.id, &[&id_of(thing).to_le_bytes(), &slot.to_le_bytes(), &[stays_away as u8]]);
}

unsafe fn take_in_hands(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    let owner = carrier(object(g)?);
    let thing = item(given(thing)?).ok_or(NO_ITEM)?;
    let owner = owner.ok_or(NO_OWNER)?;
    let slot = thing.own_slot();
    send_to_slot(owner, thing, slot, false);
    send_thing(ev::ACTIVATE_SLOT, owner.id, slot);
    Ok(Nothing)
}

unsafe fn to_slot(g: G, thing: Pointer<GameObject>, slot: u16, stays_away: bool) -> Try<Nothing> {
    if let Some((owner, thing)) = moved(g, thing, "CScriptGameObject::MoveItemToSlot non-CInventoryOwner object !!!")? {
        if slot == 0 || slot > owner.bag().last_slot() {
            complain(format!("CScriptGameObject::MoveItemToSlot invalid slot id {slot} !!!"));
            return Ok(Nothing);
        }
        send_to_slot(owner, thing, slot, stays_away);
    }
    Ok(Nothing)
}

unsafe fn to_bag(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    if let Some((owner, thing)) = moved(g, thing, "CScriptGameObject::MoveItemToRuck non-CInventoryOwner object !!!")? {
        if owner.bag().fits_bag(thing) {
            send_thing(ev::ITEM_TO_RUCK, owner.id, id_of(thing));
        }
    }
    Ok(Nothing)
}

unsafe fn to_belt(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    if let Some((owner, thing)) = moved(g, thing, "CScriptGameObject::MoveItemToBelt non-CInventoryOwner object !!!")? {
        if owner.bag().fits_belt(thing) {
            send_thing(ev::ITEM_TO_BELT, owner.id, id_of(thing));
        }
    }
    Ok(Nothing)
}

unsafe fn hand_over(from: u16, to: u16, thing: u16) {
    send_thing(ev::TRADE_SELL, from, thing);
    send_thing(ev::TRADE_BUY, to, thing);
}

unsafe fn transfer(g: G, thing: Pointer<GameObject>, to: Pointer<GameObject>) -> Try<Nothing> {
    if thing.0.is_null() || to.0.is_null() {
        complain("TransferItem: cannot transfer NULL item".into());
    } else if let Some(thing) = item(given(thing)?) {
        hand_over(id(object(g)?), id(given(to)?), id_of(thing));
    } else {
        complain("TransferItem: Cannot transfer not CInventoryItem item".into());
    }
    Ok(Nothing)
}

unsafe fn take(g: G, thing: Pointer<GameObject>) -> Try<Nothing> {
    if thing.0.is_null() {
        complain("!CScriptGameObject::TakeItem | cannot take NULL item".into());
        return Ok(Nothing);
    }
    let Some(thing) = item(given(thing)?) else {
        complain("!CScriptGameObject::TakeItem | Cannot take not CInventoryItem item".into());
        return Ok(Nothing);
    };
    let who = id(object(g)?);
    match thing.object().parent() {
        None => {
            the_level::xr_rs_level_deny(thing.object().address(), 1000); // nobody feels it for a while
            send_thing(ev::TAKE, who, id_of(thing));
        }
        Some(from) if from.is(Kind::InventoryOwner) || from.is(Kind::InventoryBox) => hand_over(from.id(), who, id_of(thing)),
        _ => complain("!CScriptGameObject::TakeItem | Unknown parent type found?".into()),
    }
    Ok(Nothing)
}

unsafe fn flag(g: G, thing: Pointer<GameObject>, miss: &'static str, change: impl FnOnce(&mut crate::items::carried::Thing)) -> Try<Nothing> {
    if let Some((_, thing)) = both(g, thing, miss)? {
        change(thing.thing());
    }
    Ok(Nothing)
}

fn set_flag(flags: &mut u16, flag: u16, on: bool) {
    *flags = if on { *flags | flag } else { *flags & !flag };
}

/// Somebody and a thing that he may drop
unsafe fn to_drop(g: G, thing: Pointer<GameObject>, misses: [&'static str; 2]) -> Try<Option<Carried>> {
    if carrier(object(g)?).is_none() {
        complain(misses[0].into());
        return Ok(None);
    }
    let thing = item(given(thing)?);
    if thing.is_none() {
        complain(misses[1].into());
    }
    Ok(thing)
}

unsafe fn mark_dropped(g: G, thing: Pointer<GameObject>, on: bool) -> Try<Nothing> {
    let misses = ["CScriptGameObject::MarkItemDropped non-CInventoryOwner object !!!", "CScriptGameObject::MarkItemDropped non-CInventoryItem object !!!"];
    if let Some(thing) = to_drop(g, thing, misses)? {
        set_flag(&mut thing.thing().flags, TO_DROP, on);
    }
    Ok(Nothing)
}

unsafe fn is_marked_dropped(g: G, thing: Pointer<GameObject>) -> Try<bool> {
    let misses = ["CScriptGameObject::MarkedDropped non-CInventoryOwner object !!!", "CScriptGameObject::MarkedDropped non-CInventoryItem object !!!"];
    Ok(to_drop(g, thing, misses)?.is_some_and(|thing| thing.thing().flags & TO_DROP != 0))
}

// ---- weights ----

unsafe fn total_weight(g: G, member: &'static str, weighs: bool) -> Try<f32> {
    with(g, owner_member(member), 0.0, |owner| {
        if weighs {
            owner.bag().weigh();
        }
        owner.bag().weight()
    })
}

/// The player's own function of this name
unsafe fn of_player<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(*mut Object) -> T) -> Try<T> {
    let o = object(g)?;
    if !seen(o).is_some_and(|object| object.is(Kind::Actor)) {
        Miss::Member("CActor", member).tell(o);
        return Ok(otherwise);
    }
    Ok(does(o))
}

/// How much the player can carry and still walk
unsafe fn walk_weight<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(&mut f32) -> T) -> Try<T> {
    of_player(g, member, otherwise, |o| {
        let body = seen(o).and_then(|o| o.living()).expect("the player is somebody");
        does(&mut (*body.condition).player.as_mut().expect("it is the player's").actor.max_walk_weight)
    })
}

/// How much more somebody can carry who wears it: 0 and still walk, 1 at all
unsafe fn more_weight<T>(g: G, member: &'static str, which: usize, otherwise: T, does: impl FnOnce(&mut f32) -> T) -> Try<T> {
    let o = object(g)?;
    // Not a helmet
    let worn = seen(o).filter(|o| !o.is(Kind::Helmet)).and_then(|o| small::worn(o));
    Ok(match worn {
        Some(worn) => does(&mut worn.more_weight[which]),
        None => {
            Miss::Member("CCustomOutfit", member).tell(o);
            otherwise
        }
    })
}

pub(super) unsafe fn of_item<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(Carried) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match item(o) {
        Some(thing) => does(thing),
        None => {
            Miss::Member("CSciptEntity", member).tell(o);
            otherwise
        }
    })
}

// ---- boxes ----

impl ChestOf {
    unsafe fn tell(self) {
        let tip = self.it.tip();
        let tip = if tip.0.is_null() { c"" } else { CStr::from_ptr(tip.0) }.to_owned();
        let chest = &*self.chest;
        send(ev::INV_BOX_STATUS, self.it.id(), &[&[chest.can_take as u8, chest.closed as u8], tip.to_bytes_with_nul()]);
    }

    unsafe fn set_can_take(self, on: bool) {
        (*self.chest).can_take = on;
        self.tell();
    }

    unsafe fn close(self, on: bool, why: Text) {
        (*self.chest).closed = on;
        let has_reason = !why.0.is_null() && *why.0 != 0;
        self.it.set_tip(if has_reason { why.0 } else { c"inventory_box_use".as_ptr() });
        self.tell();
    }
}

unsafe fn of_box(g: G, does: impl FnOnce(ChestOf) -> bool) -> Try<bool> {
    Ok(chest(object(g)?).is_some_and(does))
}

unsafe fn chest_of(it: *mut InventoryBox) -> ChestOf {
    let it = InventoryBox::object(it).expect("a script gives a box");
    ChestOf { it, chest: Kept::chest(it.whole().expect("a box is Rust as a whole")) }
}

// ---- money ----

unsafe fn money(g: G) -> Try<f64> {
    Ok(carrier(object(g)?).ok_or(NO_OWNER)?.own().money.into())
}

unsafe fn give_money(g: G, more: i32) -> Try<Nothing> {
    carrier(object(g)?).ok_or(NO_OWNER)?.give_money(more);
    Ok(Nothing)
}

/// The other one gets what this one really lost: nothing from somebody whose money has no end. In C++ he paid the same instead.
unsafe fn transfer_money(g: G, money: i32, to: Pointer<GameObject>) -> Try<Nothing> {
    if to.0.is_null() {
        complain("TransferMoney: cannot transfer money for NULL object".into());
        return Ok(Nothing);
    }
    let from = carrier(object(g)?).ok_or(NO_OWNER)?;
    let to = carrier(given(to)?).ok_or(NO_OWNER)?;
    let has = from.own().money;
    // Less than nothing is a lot here
    if has < money as u32 {
        complain("TransferMoney: Character does not have enought money".into());
        return Ok(Nothing);
    }
    from.give_money(money.wrapping_neg());
    to.give_money(has.wrapping_sub(from.own().money) as i32);
    Ok(Nothing)
}

// ---- whom somebody likes ----

/// `goodwill` and the like, about this one and another
unsafe fn towards<T>(g: G, other: Pointer<GameObject>, miss: &'static str, otherwise: T, does: impl FnOnce(u16, u16) -> T) -> Try<T> {
    match carrier(object(g)?) {
        Some(owner) => Ok(does(owner.id, id(given(other)?))),
        None => {
            complain(miss.into());
            Ok(otherwise)
        }
    }
}

unsafe fn goodwill(g: G, to: Pointer<GameObject>) -> Try<f64> {
    towards(g, to, "GetGoodwill available only for InventoryOwner", 0.0, |of, to| sides::goodwill(of, to).into())
}

unsafe fn set_goodwill(g: G, goodwill: i32, to: Pointer<GameObject>) -> Try<Nothing> {
    towards(g, to, "SetGoodwill available only for InventoryOwner", Nothing, |of, to| {
        sides::set_goodwill(of, to, goodwill);
        Nothing
    })
}

unsafe fn change_goodwill(g: G, more: i32, to: Pointer<GameObject>) -> Try<Nothing> {
    towards(g, to, "ChangeGoodwill available only for InventoryOwner", Nothing, |of, to| {
        sides::change_goodwill(of, to, more);
        Nothing
    })
}

unsafe fn force_goodwill(g: G, goodwill: i32, to: Pointer<GameObject>) -> Try<Nothing> {
    towards(g, to, "ForceSetGoodwill available only for InventoryOwner", Nothing, |of, to| {
        sides::force(of, to, goodwill);
        Nothing
    })
}

unsafe fn attitude(g: G, to: Pointer<GameObject>) -> Try<f64> {
    let of = carrier(object(g)?).ok_or(NO_OWNER)?;
    let to = carrier(given(to)?).ok_or(NO_OWNER)?;
    Ok(sides::attitude(&of.person(), &to.person()).into())
}

unsafe fn set_relation(g: G, relation: Choice, to: Pointer<GameObject>) -> Try<Nothing> {
    let miss = "SetRelation available only for InventoryOwner";
    if let Some(of) = carrier(object(g)?) {
        if let Some(to) = carrier(given(to)?) {
            sides::stand(of.id, to.id, relation.0 as u32);
            return Ok(Nothing);
        }
    }
    complain(miss.into());
    Ok(Nothing)
}

unsafe fn community(name: Text) -> i32 {
    sides::xr_rs_people_find(By::Community, name.0)
}

unsafe fn community_goodwill(g: G, name: Text) -> Try<f64> {
    with(g, Miss::Line("GetCommunityGoodwill_obj: GetCommunityGoodwill available only for InventoryOwner"), 0.0, |owner| {
        sides::community_goodwill(community(name), owner.id).into()
    })
}

unsafe fn set_community_goodwill(g: G, name: Text, goodwill: i32) -> Try<Nothing> {
    with(g, Miss::Line("SetCommunityGoodwill_obj: SetCommunityGoodwill available only for InventoryOwner"), Nothing, |owner| {
        let community = community(name);
        sides::set_community_goodwill(community, owner.id, goodwill);
        Nothing
    })
}

// ---- who somebody is ----

/// `CharacterName available only for InventoryOwner`
macro_rules! only {
    ($name:literal) => {
        Miss::Line(concat!($name, " available only for InventoryOwner"))
    };
}

unsafe fn about(g: G, miss: Miss, what: impl FnOnce(*mut Owner) -> SharedStr) -> Try<Text> {
    with(g, miss, NO_TEXT, |owner| Text(what(owner.own).c_text()))
}

unsafe fn profile(g: G) -> Try<Text> {
    about(g, only!("ProfileName"), |own| Owner::who(own).profile).map(|name| if name.0.is_null() || *name.0 == 0 { NO_TEXT } else { name })
}

unsafe fn rank(g: G) -> Try<f64> {
    if let Some(beast) = seen(object(g)?).and_then(|o| o.whole::<Beast>()) {
        return Ok((*beast).rank().into());
    }
    with(g, Miss::Line("CharacterRank available only for InventoryOwner and BaseMonster"), 0.0, |owner| owner.person().rank().into())
}

unsafe fn set_rank(g: G, miss: Miss, rank: i32, is_change: bool) -> Try<Nothing> {
    with(g, miss, Nothing, |owner| {
        Owner::set_rank(owner.own, if is_change { owner.person().rank().wrapping_add(rank) } else { rank });
        Nothing
    })
}

unsafe fn set_reputation(g: G, miss: Miss, reputation: i32, is_change: bool) -> Try<Nothing> {
    with(g, miss, Nothing, |owner| {
        Owner::set_reputation(owner.own, if is_change { owner.person().reputation().wrapping_add(reputation) } else { reputation });
        Nothing
    })
}

unsafe fn community_name(g: G) -> Try<Text> {
    let index = with(g, only!("CharacterCommunity"), None, |owner| Some(owner.person().community()))?;
    let Some(index) = index else { return Ok(NO_TEXT) };
    let name = sides::xr_rs_people_name(By::Community, index);
    if name.is_null() { Err("this one has no community") } else { Ok(Text(name)) }
}

unsafe fn join(g: G, name: Text, squad: i32, group: i32) -> Try<Nothing> {
    let o = object(g)?;
    let Some(owner) = carrier(o).filter(|_| seen(o).is_some_and(|o| o.is(Kind::Entity))) else {
        complain("SetCharacterCommunity available only for InventoryOwner".into());
        return Ok(Nothing);
    };
    let index = community(name);
    if index < 0 {
        complain(format!("SetCharacterCommunity failed for '{}'", shown(name)));
        return Ok(Nothing);
    }
    Owner::joins(owner.own, index);
    if let Some(o) = seen(o) {
        people::change_team(o, [sides::xr_rs_people_team(By::Community, index).into(), squad, group]);
    }
    Ok(Nothing)
}

/// The names of the dialogs that somebody can begin, counted from 1
struct Dialogs(*mut Owner);

impl Answer for Dialogs {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        if !self.0.is_null() {
            for (at, name) in Owner::who(self.0).character().dialogs.iter().enumerate() {
                (lua().pushnumber)(l, at as f64 + 1.0);
                (lua().pushstring)(l, name.c_text());
                (lua().rawset)(l, -3);
            }
        }
        1
    }
}

// ---- talking and trading ----

unsafe fn set(g: G, change: impl FnOnce(&mut Owner)) -> Try<Nothing> {
    with(g, Miss::Quiet, Nothing, |owner| {
        change(owner.own());
        Nothing
    })
}

unsafe fn is(g: G, asks: impl FnOnce(&Owner) -> bool) -> Try<bool> {
    with(g, Miss::Quiet, false, |owner| asks(owner.own()))
}

unsafe fn of_dead(g: G, member: &'static str, change: impl FnOnce(&mut Owner)) -> Try<Nothing> {
    with(g, owner_member(member), Nothing, |owner| {
        owner.change_dead(change);
        Nothing
    })
}

unsafe fn carrier_of(it: *mut InventoryOwner) -> Carrier {
    let own = Owner::of_face(it.cast());
    Carrier { own, id: Owner::number(own) }
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`, and `with` what the engine has.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_owners(l: *mut State) {
    type One = Pointer<GameObject>;

    macro_rules! one {
        ($($name:literal => |$g:ident $(, $a:ident: $t:ty)*| $does:expr;)*) => {
            vec![$(($name, vec![overload(|$g: G $(, $a: $t)*| unsafe { $does })])),*]
        };
    }
    let mut functions = one! {
        c"inventory_for_each" => |g, ask: LuaFunction| each_available(g, ask);
        c"iterate_inventory" => |g, ask: LuaFunction, value: Any| each(g, ask, value, Miss::Line("CScriptGameObject::IterateInventory non-CInventoryOwner object !!!"), |bag| &bag.all);
        c"iterate_ruck" => |g, ask: LuaFunction, value: Any| each(g, ask, value, Miss::Line("CScriptGameObject::IterateRuck non-CInventoryOwner object !!!"), |bag| &bag.bag);
        c"iterate_belt" => |g, ask: LuaFunction, value: Any| each(g, ask, value, Miss::Line("CScriptGameObject::IterateBelt non-CInventoryOwner object !!!"), |bag| &bag.belt);
        c"iterate_inventory_box" => |g, ask: LuaFunction, value: Any| each_in_box(g, ask, value);

        c"object_count" => |g| count(g);
        c"object_id" => |g, id: u16| find(g, "object_id", |bag| bag.by_id(id), |there| there == id);
        c"active_item" => |g| with(g, no_things("GetActiveItem"), Pointer(null_mut()), |owner| face(owner.bag().in_hands()));
        c"item_in_slot" => |g, slot: u32| in_slot(g, slot);
        c"active_slot" => |g| with(g, owner_member("active_slot"), 0.0, |owner| f64::from(owner.bag().active()));
        c"activate_slot" => |g, slot: u32| with(g, owner_member("activate_slot"), Nothing, |owner| {
            owner.bag().activate(slot as u16, false);
            Nothing
        });
        c"item_on_belt" => |g, at: u32| on_belt(g, at);
        c"is_on_belt" => |g, thing: One| is_on_belt(g, thing);
        c"belt_count" => |g| with(g, owner_member("BeltSize"), 0.0, |owner| owner.bag().belt.len() as f64);

        c"drop_item" => |g, thing: One| drop_item(g, thing);
        c"drop_item_and_teleport" => |g, thing: One, at: ByValue<Vec3>| drop_at(g, thing, at.0);
        c"transfer_item" => |g, thing: One, to: One| transfer(g, thing, to);
        c"take_item" => |g, thing: One| take(g, thing);
        c"make_item_active" => |g, thing: One| take_in_hands(g, thing);
        c"move_to_ruck" => |g, thing: One| to_bag(g, thing);
        c"move_to_slot" => |g, thing: One, slot: u16, stays_away: bool| to_slot(g, thing, slot, stays_away);
        c"move_to_belt" => |g, thing: One| to_belt(g, thing);
        c"item_allow_trade" => |g, thing: One| flag(g, thing, "CScriptGameObject::ItemAllowTrade non-CInventoryOwner object !!!", |thing| set_flag(&mut thing.flags, CAN_TRADE, thing.can_trade != 0));
        c"item_deny_trade" => |g, thing: One| flag(g, thing, "CScriptGameObject::ItemDenyTrade non-CInventoryOwner object !!!", |thing| set_flag(&mut thing.flags, CAN_TRADE, false));
        c"mark_item_dropped" => |g, thing: One, on: bool| mark_dropped(g, thing, on);
        c"marked_dropped" => |g, thing: One| is_marked_dropped(g, thing);

        c"get_total_weight" => |g| total_weight(g, "GetTotalWeight", false);
        c"get_total_weight_force_update" => |g| total_weight(g, "GetTotalWeightForceUpdate", true);
        c"update_weight" => |g| total_weight(g, "UpdateWeight", true).map(|_| Nothing);
        c"get_inv_weight" => |g| with(g, Miss::Quiet, 0.0, |owner| owner.bag().weight());
        c"get_inv_max_weight" => |g| with(g, Miss::Quiet, 0.0, |owner| owner.bag().max_weight().get());
        c"get_actor_max_weight" => |g| of_player(g, "GetActorMaxWeight", 0.0, |o| carrier(o).map_or(0.0, |owner| owner.bag().max_weight().get()));
        c"set_actor_max_weight" => |g, weight: f32| of_player(g, "SetActorMaxWeight", Nothing, |o| {
            if let Some(owner) = carrier(o) {
                owner.bag().max_weight().set(weight);
            }
            Nothing
        });
        c"get_actor_max_walk_weight" => |g| walk_weight(g, "GetActorMaxWalkWeight", 0.0, |weight| *weight);
        c"set_actor_max_walk_weight" => |g, weight: f32| walk_weight(g, "SetActorMaxWalkWeight", Nothing, |most| {
            *most = weight;
            Nothing
        });
        c"get_additional_max_weight" => |g| more_weight(g, "GetAdditionalMaxWeight", 1, 0.0, |weight| *weight);
        c"set_additional_max_weight" => |g, more: f32| more_weight(g, "SetAdditionalMaxWeight", 1, Nothing, |weight| {
            *weight = more;
            Nothing
        });
        c"get_additional_max_walk_weight" => |g| more_weight(g, "GetAdditionalMaxWalkWeight", 0, 0.0, |weight| *weight);
        c"set_additional_max_walk_weight" => |g, more: f32| more_weight(g, "SetAdditionalMaxWalkWeight", 0, Nothing, |weight| {
            *weight = more;
            Nothing
        });
        c"weight" => |g| of_item(g, "Weight", 0.0, |thing| thing.weight());
        c"set_weight" => |g, weight: f32| of_item(g, "SetWeight", Nothing, |thing| {
            thing.thing().weight = weight;
            Nothing
        });

        c"is_inv_box_empty" => |g| of_box(g, |it| (*it.chest).id(0).is_none());
        c"inv_box_closed" => |g, on: bool, why: Text| of_box(g, |it| {
            it.close(on, why);
            true
        });
        c"inv_box_closed_status" => |g| of_box(g, |it| (*it.chest).closed);
        c"inv_box_can_take" => |g, on: bool| of_box(g, |it| {
            it.set_can_take(on);
            true
        });
        c"inv_box_can_take_status" => |g| of_box(g, |it| (*it.chest).can_take);

        c"money" => |g| money(g);
        c"give_money" => |g, more: i32| give_money(g, more);
        c"transfer_money" => |g, money: i32, to: One| transfer_money(g, money, to);

        c"goodwill" => |g, to: One| goodwill(g, to);
        c"set_goodwill" => |g, goodwill: i32, to: One| set_goodwill(g, goodwill, to);
        c"force_set_goodwill" => |g, goodwill: i32, to: One| force_goodwill(g, goodwill, to);
        c"change_goodwill" => |g, more: i32, to: One| change_goodwill(g, more, to);
        c"general_goodwill" => |g, to: One| attitude(g, to);
        c"set_relation" => |g, relation: Choice, to: One| set_relation(g, relation, to);
        c"community_goodwill" => |g, name: Text| community_goodwill(g, name);
        c"set_community_goodwill" => |g, name: Text, goodwill: i32| set_community_goodwill(g, name, goodwill);
        c"sympathy" => |g| with(g, only!("GetSympathy"), 0.0, |owner| Owner::who(owner.own).sympathy);
        c"set_sympathy" => |g, sympathy: f32| with(g, only!("SetSympathy"), Nothing, |owner| {
            Owner::who(owner.own).sympathy = sympathy;
            Nothing
        });

        c"profile_name" => |g| profile(g);
        c"character_name" => |g| with(g, only!("CharacterName"), NO_TEXT, |owner| {
            let name = Owner::name(owner.own).c_text();
            Text(if name.is_null() { c"".as_ptr() } else { name })
        });
        c"character_icon" => |g| about(g, only!("CharacterIcon"), |own| Owner::who(own).character().icon);
        c"set_character_icon" => |g, name: Text| with(g, only!("SetCharacterIcon"), Nothing, |owner| {
            set_text(&mut Owner::who(owner.own).character_mut().icon, name.0);
            Nothing
        });
        c"sound_voice_prefix" => |g| about(g, only!("sound_voice_prefix"), |own| Owner::who(own).character().voice);
        c"character_rank" => |g| rank(g);
        c"set_character_rank" => |g, to: i32| set_rank(g, only!("SetCharacterRank"), to, false);
        c"change_character_rank" => |g, by: i32| set_rank(g, only!("ChangeCharacterRank"), by, true);
        c"character_reputation" => |g| with(g, only!("CharacterReputation"), 0.0, |owner| f64::from(owner.person().reputation()));
        c"set_character_reputation" => |g, to: i32| set_reputation(g, only!("SetCharacterReputation"), to, false);
        c"change_character_reputation" => |g, by: i32| set_reputation(g, only!("ChangeCharacterReputation"), by, true);
        c"character_community" => |g| community_name(g);
        c"set_character_community" => |g, name: Text, squad: i32, group: i32| join(g, name, squad, group);
        c"character_dialogs" => |g| with(g, only!("CharacterDialogs"), Dialogs(null_mut()), |owner| Dialogs(owner.own));

        c"give_info_portion" => |g, info: Text| with(g, Miss::Quiet, false, |owner| {
            Owner::tell_info(owner.own, info.0, true);
            true
        });
        c"disable_info_portion" => |g, info: Text| with(g, Miss::Quiet, false, |owner| {
            Owner::tell_info(owner.own, info.0, false);
            true
        });
        c"has_info" => |g, info: Text| with(g, Miss::Quiet, false, |owner| Owner::has_info(owner.own, info.0));
        c"dont_has_info" => |g, info: Text| with(g, Miss::Quiet, true, |owner| !Owner::has_info(owner.own, info.0));

        c"is_talking" => |g| is(g, |own| own.talks);
        c"stop_talk" => |g| with(g, Miss::Quiet, Nothing, |owner| {
            Owner::stops_talking(owner.own);
            Nothing
        });
        c"enable_talk" => |g| set(g, |own| own.may_talk = true);
        c"disable_talk" => |g| set(g, |own| own.may_talk = false);
        c"is_talk_enabled" => |g| is(g, |own| own.may_talk);
        c"enable_trade" => |g| set(g, |own| own.may_trade = true);
        c"disable_trade" => |g| set(g, |own| own.may_trade = false);
        c"is_trade_enabled" => |g| is(g, |own| own.may_trade);
        c"enable_inv_upgrade" => |g| set(g, |own| own.may_upgrade = true);
        c"disable_inv_upgrade" => |g| set(g, |own| own.may_upgrade = false);
        c"is_inv_upgrade_enabled" => |g| is(g, |own| own.may_upgrade);
        c"allow_break_talk_dialog" => |g, on: bool| carrier(object(g)?).ok_or(NO_OWNER).map(|owner| {
            owner.own().holds_in_talk = !on;
            Nothing
        });
        c"disable_show_hide_sounds" => |g, on: bool| with(g, owner_member("SetPlayShHdRldSounds"), Nothing, |owner| {
            owner.own().is_heard = on;
            Nothing
        });
        c"deadbody_closed" => |g, on: bool| of_dead(g, "deadbody_closed", |own| own.is_closed = on);
        c"deadbody_closed_status" => |g| with(g, owner_member("deadbody_closed_status"), false, |owner| owner.own().is_closed);
        c"deadbody_can_take" => |g, on: bool| of_dead(g, "deadbody_can_take", |own| own.can_be_searched = on);
        c"deadbody_can_take_status" => |g| with(g, owner_member("deadbody_can_take_status"), false, |owner| owner.own().can_be_searched);
    };
    functions.push((c"object", vec![overload(|g: G, name: Text| unsafe { by_name(g, name) }), overload(|g: G, index: i32| unsafe { by_index(g, index) })]));
    offer::<GameObject>(l, functions);
}

/// The same for `CInventoryOwner`, before other classes are derived from it
///
/// # Safety
/// See above.
pub unsafe fn offer_inventory_owner(l: *mut State) {
    type O = *mut InventoryOwner;
    macro_rules! owners {
        ($($name:literal => |$owner:ident $(, $on:ident)?| $does:expr;)*) => {
            vec![$(($name, vec![overload(|it: O $(, $on: bool)?| unsafe {
                let $owner = carrier_of(it);
                $does
            })])),*]
        };
    }
    let functions = owners! {
        c"get_money" => |owner| f64::from(owner.own().money);
        c"EnableTalk" => |owner| { owner.own().may_talk = true; Nothing };
        c"DisableTalk" => |owner| { owner.own().may_talk = false; Nothing };
        c"IsTalkEnabled" => |owner| owner.own().may_talk;
        c"EnableTrade" => |owner| { owner.own().may_trade = true; Nothing };
        c"DisableTrade" => |owner| { owner.own().may_trade = false; Nothing };
        c"IsTradeEnabled" => |owner| owner.own().may_trade;
        c"EnableInvUpgrade" => |owner| { owner.own().may_upgrade = true; Nothing };
        c"DisableInvUpgrade" => |owner| { owner.own().may_upgrade = false; Nothing };
        c"IsInvUpgradeEnabled" => |owner| owner.own().may_upgrade;
        c"IsTalking" => |owner| owner.own().talks;
        c"deadbody_can_take" => |owner, on| { owner.change_dead(|own| own.can_be_searched = on); Nothing };
        c"deadbody_can_take_status" => |owner| owner.own().can_be_searched;
        c"deadbody_closed" => |owner, on| { owner.change_dead(|own| own.is_closed = on); Nothing };
        c"deadbody_closed_status" => |owner| owner.own().is_closed;
    };
    offer::<InventoryOwner>(l, functions);
    offer::<InventoryOwner>(l, vec![
        (c"IconName", vec![overload(|it: O| unsafe { Text(Owner::who(Owner::of_face(it.cast())).character().icon.c_text()) })]),
        (c"GetTalkPartner", vec![overload(|it: O| unsafe { Pointer(Owner::face_of_partner(Owner::of_face(it.cast())).cast::<InventoryOwner>()) })]),
        (c"OfferTalk", vec![overload(|it: O, with: Pointer<InventoryOwner>| unsafe { Owner::is_talked_to(Owner::of_face(it.cast()), with.0.cast()) })]),
        (c"StartTalk", vec![overload(|it: O, with: Pointer<InventoryOwner>, _: bool| unsafe {
            Owner::talks_with(Owner::of_face(it.cast()), with.0.cast());
            Nothing
        })]),
        (c"StopTalk", vec![overload(|it: O| unsafe {
            Owner::stops_talking(Owner::of_face(it.cast()));
            Nothing
        })]),
    ]);
}

/// The same for `CInventoryBox`
///
/// # Safety
/// See above.
pub unsafe fn offer_inventory_box(l: *mut State) {
    InventoryBox::begin(l);
    type C = *mut InventoryBox;
    let functions = vec![
        (c"can_take", vec![overload(|it: C| unsafe { (*chest_of(it).chest).can_take })]),
        (
            c"set_can_take",
            vec![overload(|it: C, on: bool| unsafe {
                chest_of(it).set_can_take(on);
                Nothing
            })],
        ),
        (
            c"set_closed",
            vec![overload(|it: C, on: bool, why: Text| unsafe {
                chest_of(it).close(on, why);
                Nothing
            })],
        ),
    ];
    offer::<InventoryBox>(l, functions);
}
