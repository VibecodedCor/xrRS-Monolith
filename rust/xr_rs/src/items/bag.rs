//! What somebody carries and where: the slots, the belt and the bag, which slot is in use, and how heavy it all is. `CInventory`, from `Inventory.cpp` and `inventory_quickswitch.cpp`, and what `CInventoryOwner` does
//! with all that somebody has.
//!
//! A thing is in a slot, on the belt or in the bag. One slot is in use: its thing is in the hands. Before another slot
//! gets there, the thing in the hands has to be put away, so there is a next slot too.
//!
//! While the game is asked, scripts may move things and put others in the hands, which comes back here. So nothing in a
//! [`Bag`] is borrowed while somebody is asked, and what is read before is only used after where the C++ did the same.

use super::gun::Arm;
use super::carried::{Thing, BAG_FIRST, BELT, CAN_TRADE, WEARS};
use super::item;
use super::pda;
use super::owner::{told, Owner};
use super::small;
use crate::player::Player;
use crate::player_input::action;
use crate::math::{crt, Vec3, PI};
use crate::mutants::settings::needed;
use crate::actor_condition::Eater;
use crate::crews::is_alive;
use crate::game_object::wants_to_go;
use crate::gear::hands::state;
use crate::gear::wearer::Wearer;
use crate::interface::game_windows;
use crate::object::{Kind, Object};
use crate::rules::inventory::{max_weight, next_grenade};
use crate::scripts::calls::Function;
use crate::things::{viewer, xr_rs_thing_activate, xr_rs_thing_parent};
use crate::text_and_console::settings::say;
use crate::weather_config::Section;
use crate::whole::{config, What};
use super::missile::Missile;
use super::hand_calls::Hand;
use super::on_screen::Hands;
use core::cell::Cell;
use core::ffi::{c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;
use std::mem::ManuallyDrop;

/// `EInventorySlots`
const NO_SLOT: u16 = 0;
pub const KNIFE_SLOT: u16 = 1;
const GRENADE_SLOT: u16 = 4;
pub const OUTFIT_SLOT: u16 = 7;
const PDA_SLOT: u16 = 8;
const ARTEFACT_SLOT: u16 = 11;
pub const HELMET_SLOT: u16 = 12;
pub const BACKPACK_SLOT: u16 = 13;

/// `eItemPlace`
const NOWHERE: u16 = 0;
const IN_SLOT: u16 = 1;
const ON_BELT: u16 = 2;
const IN_BAG: u16 = 3;

/// `GE_OWNERSHIP_REJECT`
const OWNERSHIP_REJECT: u16 = 3;

/// `CInventoryItem::FdropManual`: it is to be dropped.
pub(super) const TO_DROP: u16 = 1;


/// What a thing in use does
#[derive(Clone, Copy, PartialEq)]
pub enum InTheHands {
    /// It is nothing for the hands.
    Nothing,
    Hidden,
    Idle,
    Busy,
}

/// `XrRsBagItem`: a thing, and what [`super::carried`] holds of it
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Carried {
    item: *mut c_void,
    thing: *mut Thing,
}

impl PartialEq for Carried {
    fn eq(&self, other: &Carried) -> bool {
        self.item == other.item
    }
}

impl Carried {
    pub const NONE: Carried = Carried { item: null_mut(), thing: null_mut() };

    /// What an object is as a bag has it. Nothing if nobody can carry it
    pub unsafe fn of(object: Object) -> Carried {
        match (object.part(Kind::InventoryItem), item::Item::of(object)) {
            (Some(item), Some(thing)) => Carried { item: item.as_ptr(), thing: thing.cast() },
            _ => Carried::NONE,
        }
    }

    pub fn item(self) -> *mut c_void {
        self.item
    }

    /// `Weight`, as its class says
    pub fn weight(self) -> f32 {
        // SAFETY: it is there as long as somebody has it.
        unsafe { item::Item::weighs(self.whole()) }
    }

    /// `ActivateItem`: it comes into the hands, if it is for them.
    fn comes_in_hand(self) {
        if self.object().is_for_hands() {
            // SAFETY: as above
            unsafe { self.object().does(What::Raised, 0, null_mut::<c_void>()) };
        }
    }

    /// `SendHiddenItem`
    fn is_put_away(self) {
        let hand = Hand::of(self.object()).unwrap_or_else(|| panic!("{:?} is nothing for the hands", self.section()));
        hand.ways().hides(hand);
    }

    /// `DiscardState`: a grenade forgets that it was about to fly.
    fn calms_down(self) {
        if let Some(grenade) = self.object().whole::<Missile>().filter(|_| self.object().whole_kind() == Some(crate::whole::Kind::Grenade)) {
            // SAFETY: as above
            unsafe { Missile::calms_down(grenade) };
        }
    }

    /// `Action`: whether it knows the command
    fn takes_key(self, command: u32, mut flags: u32) -> bool {
        // SAFETY: as above
        self.object().is_for_hands() && unsafe { self.object().does(What::Key, command, &raw mut flags) }
    }

    /// It has been moved, from `place`.
    fn is_in(self, what: What, place: u16) {
        // SAFETY: as above
        unsafe { self.object().does(what, (place & 15 == IN_SLOT).into(), null_mut::<c_void>()) };
    }

    fn hands(self) -> InTheHands {
        // SAFETY: see `is`
        match Hand::of(self.object()).map(|hand| hand.state()) {
            None => InTheHands::Nothing,
            Some(hand) if hand.state == state::HIDDEN => InTheHands::Hidden,
            Some(hand) if hand.state == state::IDLE && hand.next_state == state::IDLE => InTheHands::Idle,
            Some(_) => InTheHands::Busy,
        }
    }

    /// `allow_activation`: whether what the other hand holds, or a script, allows it
    fn fits_hands(self) -> bool {
        let item = Hand::of(self.object()).map_or(null_mut(), Hand::item);
        Hands::now().is_none_or(|hands| hands.may_take(item))
    }

    /// `Useful`, as its class says
    pub(crate) fn is_useful(self) -> bool {
        // SAFETY: see above
        unsafe { self.object().is_useful() }
    }

    /// `useful_for_NPC`
    pub(crate) fn is_for_npcs(self) -> bool {
        self.is(item::USEFUL_FOR_MINDS) && self.is_useful()
    }

    /// `processing_activate`, `processing_deactivate`
    fn works(self, on: bool) {
        // SAFETY: see above
        unsafe { xr_rs_thing_activate(self.object(), on) }
    }

    /// If there is something
    pub fn object(self) -> Object {
        // SAFETY: see `is`
        unsafe { (*self.whole()).object }
    }
    /// A `CInventoryItem`, or [`Carried::NONE`] for null
    pub fn of_class(item: *mut c_void) -> Carried {
        if item.is_null() { Carried::NONE } else { Carried { item, thing: item::Item::of_class(item).cast() } }
    }

    /// What Rust holds of it. Nobody else may have it meanwhile.
    pub fn thing<'a>(self) -> &'a mut Thing {
        // SAFETY: see `is`
        unsafe { &mut *self.thing }
    }

    /// See [`Self::thing`]. None if there is nothing
    pub fn what<'a>(self) -> Option<&'a Thing> {
        // SAFETY: see `is`
        self.is_there().then(|| unsafe { &*self.thing })
    }

    pub fn is_there(self) -> bool {
        !self.item.is_null()
    }

    /// All of it: C++ gives the `XrRsItem` that a [`Thing`] is the start of.
    pub(super) fn whole(self) -> *mut item::Item {
        self.thing.cast()
    }

    /// Whether its object is that, too
    pub(crate) fn is_a(self, kind: Kind) -> bool {
        // SAFETY: see `is`
        unsafe { (*self.whole()).object.is(kind) }
    }

    /// Tells everybody that it leaves the one who has it.
    fn is_let_go(self) {
        // SAFETY: see `is`
        unsafe {
            let object = (*self.whole()).object;
            let holder = object.parent().expect("what is dropped was somebody's");
            holder.send_event(OWNERSHIP_REJECT, |packet| packet.w_u16(object.id()).expect("the packet is new"));
        }
    }

    /// `CanTrade`
    fn can_trade(self) -> bool {
        // SAFETY: see `is`
        unsafe { item::Item::can_trade(self.whole()) }
    }

    /// `CanTake`: whether somebody can pick it up now
    pub(crate) unsafe fn can_be_taken(self) -> bool {
        let it = self.object();
        if it.is_for_hands() {
            it.does(crate::whole::What::CanTake, 0, null_mut::<c_void>())
        } else {
            self.is(super::carried::CAN_TAKE)
        }
    }

    /// `SetDropManual`
    pub(crate) fn mark(self, to_drop: bool) {
        self.thing().set(TO_DROP, to_drop);
    }

    pub(crate) fn is(self, flag: u16) -> bool {
        // SAFETY: C++ keeps the struct for as long as the thing lives, and takes the thing out of here before that ends.
        unsafe { (*self.thing).flags & flag != 0 }
    }

    /// Does he hold it, or could he at once?
    pub fn is_in_slot(self) -> bool {
        self.kind_of_place() == IN_SLOT
    }

    /// `SInvItemPlace`: the kind of place in 4 bits, the slot it is in and the one it is for in 6 each
    fn place(self) -> u16 {
        // SAFETY: see above
        unsafe { (*self.thing).place }
    }

    fn set_place(self, place: u16) {
        // SAFETY: see above
        unsafe { (*self.thing).place = place }
    }

    fn kind_of_place(self) -> u16 {
        self.place() & 15
    }

    fn set_kind_of_place(self, kind: u16) {
        self.set_place(self.place() & !15 | kind);
    }

    pub fn id(self) -> u16 {
        // SAFETY: see above
        unsafe { (*self.thing).id }
    }

    pub(crate) fn section<'a>(self) -> &'a CStr {
        // SAFETY: see above. `CInventory::Take` has set it, and the thing keeps the name of its section.
        unsafe { CStr::from_ptr((*self.thing).section) }
    }

    /// The slot it is in, or was the last time
    fn last_slot(self) -> u16 {
        self.place() >> 4 & 63
    }

    pub fn own_slot(self) -> u16 {
        self.place() >> 10
    }

    /// The slot it is in, 0 if it is in none
    fn slot(self) -> u16 {
        if self.kind_of_place() == IN_SLOT { self.last_slot() } else { NO_SLOT }
    }
}

/// `XrRsBagList`: things in their order. C++ walks through it.
#[repr(C)]
pub struct List {
    at: Cell<*mut Carried>,
    count: Cell<u32>,
    room: Cell<u32>,
}

impl List {
    fn new() -> List {
        let list = List { at: Cell::new(null_mut()), count: Cell::new(0), room: Cell::new(0) };
        list.keep(Vec::new());
        list
    }

    fn keep(&self, things: Vec<Carried>) {
        let mut things = ManuallyDrop::new(things);
        self.at.set(things.as_mut_ptr());
        self.count.set(things.len() as u32);
        self.room.set(things.capacity() as u32);
    }

    fn take(&self) -> Vec<Carried> {
        // SAFETY: `keep` left it so, and nobody has it until `keep` comes again: `change` and `drop` ask nobody.
        unsafe { Vec::from_raw_parts(self.at.get(), self.count.get() as usize, self.room.get() as usize) }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Vec<Carried>) -> T) -> T {
        let mut things = self.take();
        let answer = change(&mut things);
        self.keep(things);
        answer
    }

    pub fn len(&self) -> usize {
        self.count.get() as usize
    }

    pub fn get(&self, index: usize) -> Option<Carried> {
        // SAFETY: `keep` left so many there.
        (index < self.len()).then(|| unsafe { *self.at.get().add(index) })
    }

    /// What is there by the time it is its turn
    pub fn iter(&self) -> impl Iterator<Item = Carried> + '_ {
        (0..).map_while(|i| self.get(i))
    }

    fn push(&self, thing: Carried) {
        self.change(|things| things.push(thing));
    }

    fn remove(&self, thing: Carried) -> bool {
        self.change(|things| things.iter().position(|&t| t == thing).map(|at| things.remove(at)).is_some())
    }

    pub fn has(&self, thing: Carried) -> bool {
        self.iter().any(|t| t == thing)
    }

    fn find(&self, is_sought: impl Fn(Carried) -> bool) -> Carried {
        self.iter().find(|&t| is_sought(t)).unwrap_or(Carried::NONE)
    }
}

impl Drop for List {
    fn drop(&mut self) {
        drop(self.take());
    }
}

/// `XrRsBagSlot`
#[repr(C)]
pub struct Slot {
    thing: Cell<Carried>,
    /// What is in it is not offered for trade.
    persistent: bool,
    /// Its thing can be in the hands.
    for_hands: bool,
    blocked: Cell<u8>,
}

/// `XrRsBag`, the start of a [`BagKept`]
#[repr(C)]
pub struct Bag {
    pub all: List,
    pub bag: List,
    pub belt: List,
    /// Those of the config from number 1 on. Number 0 is none, and one more is behind the last.
    slots: *const Slot,
    max_weight: Cell<f32>,
    weight: Cell<f32>,
    changed_on_frame: Cell<u32>,
    last_slot: u16,
    active: Cell<u16>,
    next: Cell<u16>,
    /// The one that was in use before the slots were blocked
    previous: Cell<u16>,
    slots_useful: Cell<bool>,
    belt_useful: Cell<bool>,
    dropped: Cell<bool>,
    /// The grenade in the hands is to be changed for one of another kind once it is put away.
    changes_grenade: Cell<bool>,
    /// The slot that was in use when the game was saved, until its thing is there again
    saved_slot: Cell<u16>,
    /// The `CInventoryOwner`. Null before it has come and once it has gone
    owner: Cell<*mut c_void>,
}

impl Bag {
    /// What is in the hands
    pub fn in_use(&self) -> Carried {
        self.thing_in(self.active.get())
    }

    /// `SetSlotsUseful`
    pub(crate) fn use_slots(&self, on: bool) {
        self.slots_useful.set(on);
    }

    /// `TotalWeight`
    pub fn weight(&self) -> f32 {
        self.weight.get()
    }

    /// `CInventory::GetMaxWeight`
    pub(super) fn max_weight(&self) -> f32 {
        self.max_weight.get()
    }

    pub fn thing_in(&self, slot: u16) -> Carried {
        if slot == NO_SLOT || slot > self.last_slot {
            return Carried::NONE;
        }
        // SAFETY: there are so many
        unsafe { (*self.slots.add(slot as usize)).thing.get() }
    }
}

/// Numbers of objects, for C++ to go through
#[repr(C)]
struct Ids {
    at: *const u16,
    count: u32,
}

/// `XrRsBox`: what `CInventoryBox` has names for, and the numbers of the things in it
#[repr(C)]
pub struct Chest {
    ids: Ids,
    /// The player looks into it.
    in_use: bool,
    pub can_take: bool,
    pub closed: bool,
    kept: Vec<u16>,
}

impl Chest {
    pub fn new() -> Chest {
        Chest { ids: Ids { at: core::ptr::null(), count: 0 }, in_use: false, can_take: true, closed: false, kept: Vec::new() }
    }

    pub fn is_in_use(&self) -> bool {
        self.in_use
    }
    pub fn use_it(&mut self, on: bool) {
        self.in_use = on;
    }

    fn change(&mut self, change: impl FnOnce(&mut Vec<u16>)) {
        change(&mut self.kept);
        self.ids = Ids { at: self.kept.as_ptr(), count: self.kept.len() as u32 };
    }

    /// The number of a thing by its place
    pub fn id(&self, at: usize) -> Option<u16> {
        self.kept.get(at).copied()
    }

    pub fn put(&mut self, id: u16) {
        self.change(|ids| ids.push(id));
    }

    pub fn take(&mut self, id: u16) {
        self.change(|ids| {
            if let Some(at) = ids.iter().position(|&i| i == id) {
                ids.remove(at);
            }
        });
    }
}

/// How fast a weapon flies that the player throws away while looking there: always half down
fn throw_speed(look: Vec3) -> Vec3 {
    let flat = Vec3::new(look.x, 0.0, look.z);
    let speed = 7.0 * flat.magnitude();
    let mut way = flat.normalize_safe();
    way.y = crt::sinf(-45.0 * PI / 180.0);
    way.normalize().mul(speed)
}

/// What Rust holds of `CInventory`
#[repr(C)]
pub struct BagKept {
    bag: Bag,
    slots: Box<[Slot]>,
}

impl core::ops::Deref for BagKept {
    type Target = Bag;
    fn deref(&self) -> &Bag {
        &self.bag
    }
}

/// `CCustomOutfit::get_artefact_count`: for how many artefacts an outfit has room
pub(crate) unsafe fn artefacts_held(worn: &super::carried::Worn) -> u32 {
    let asked = Function::find_for::<i32>(b"_G.CCustomOutfit_get_artefact_count");
    asked.map_or(worn.artefacts, |count| count.ask::<i32>((f64::from(worn.artefacts),)) as u32)
}

impl BagKept {
    /// Only the player has one.
    pub(crate) fn uses_belt(&self) {
        self.belt_useful.set(true);
    }

    /// As the config says
    pub fn empty() -> Box<BagKept> {
        // SAFETY: nobody has things before the config is there.
        let config = unsafe { crate::whole::config() };
        Box::new(BagKept::new(&Section::new(&config, c"inventory")))
    }

    /// The bag of a thing: nothing is in use there.
    pub fn without_slots() -> Box<BagKept> {
        let bag = BagKept::empty();
        bag.slots_useful.set(false);
        bag
    }

    /// `from`: the section `inventory`
    pub fn new(from: &Section) -> BagKept {
        let slot = |persistent, for_hands| Slot { thing: Cell::new(Carried::NONE), persistent, for_hands, blocked: Cell::new(0) };
        let max_weight = needed(from, c"max_weight");
        let mut slots = vec![slot(false, true)];
        loop {
            let key = |name: &str| CString::new(format!("{name}{}", slots.len())).unwrap_or_default();
            let keys = [key("slot_persistent_"), key("slot_active_")];
            if keys.iter().any(|key| from.ask_text(key, false).is_none()) {
                break;
            }
            slots.push(slot(needed(from, &keys[0]), needed(from, &keys[1])));
        }
        let last_slot = slots.len() as u16 - 1;
        let slots = slots.into_boxed_slice();
        BagKept {
            bag: Bag {
                all: List::new(),
                bag: List::new(),
                belt: List::new(),
                slots: slots.as_ptr(),
                max_weight: Cell::new(max_weight),
                weight: Cell::new(-1.0),
                changed_on_frame: Cell::new(0),
                last_slot,
                active: Cell::new(NO_SLOT),
                next: Cell::new(NO_SLOT),
                previous: Cell::new(NO_SLOT),
                slots_useful: Cell::new(true),
                belt_useful: Cell::new(false),
                dropped: Cell::new(false),
                changes_grenade: Cell::new(false),
                saved_slot: Cell::new(NO_SLOT),
                owner: Cell::new(null_mut()),
            },
            slots,
        }
    }

    // ---- who has it ----

    /// `reload` of who has it
    pub(super) fn is_of(&self, owner: *mut Owner) {
        self.owner.set(Owner::face(owner));
        self.slots_useful.set(true);
    }

    /// Null if there is nobody
    fn owner(&self) -> *mut Owner {
        Owner::of_face(self.bag.owner.get())
    }

    pub(super) fn whose(&self) -> Option<Object> {
        // SAFETY: who has it takes it along when they go.
        unsafe { self.owner().as_ref() }.and_then(|owner| owner.object)
    }

    fn is_of_a(&self, kind: Kind) -> bool {
        self.whose().is_some_and(|who| who.is(kind))
    }

    /// Is it that of the one through whose eyes we look?
    fn is_viewed(&self) -> bool {
        self.whose().is_some_and(|who| viewer() == Some(who))
    }

    /// That of a car is nobody's.
    fn whose_things(&self) -> Option<*mut Owner> {
        Some(self.owner()).filter(|owner| !owner.is_null())
    }

    /// `attach`, `detach` of who has it: it is worn if it can be.
    fn wears(&self, thing: Carried, on: bool) {
        if let Some(owner) = self.whose_things() {
            // SAFETY: both are there.
            unsafe { Owner::wears(owner, thing.whole(), on) };
        }
    }

    /// The menu shows that the player has it or that somebody who is searched has it, or not any more.
    fn shows(&self, thing: Carried, came: bool) {
        // That of a car is nobody's.
        if self.owner().is_null() {
            return;
        }
        if let Some(windows) = game_windows::now() {
            // SAFETY: as above
            unsafe { windows.person_has(Owner::face(self.owner()), self.is_viewed(), thing.item, came) }
        }
    }

    /// `callback` of who has it
    fn tells(&self, event: u32, thing: Carried) {
        if let Some(who) = self.whose() {
            // SAFETY: both are there.
            unsafe { who.call_back(event, Some(thing.object())) }
        }
    }

    /// `CActor_OnChangedSlot`: something else is in use by the player.
    fn tell_in_use(&self, thing: Carried, slot: u16, before: u16) {
        if !self.is_of_a(Kind::Actor) {
            return;
        }
        // SAFETY: scripts are open while there is a player.
        unsafe {
            let Some(told) = Function::find(b"_G.CActor_OnChangedSlot") else { return };
            let face = |thing: Carried| thing.is_there().then(|| thing.object().for_scripts());
            told.call((f64::from(slot), face(self.in_hands()), f64::from(before), face(thing)));
        }
    }

    /// `OnItemSlot`, `OnItemBelt`, `OnItemRuck`: before it is there
    fn tell_place(&self, thing: Carried, to: u16) {
        match to {
            IN_SLOT => {
                self.tells(told::TO_SLOT, thing);
                self.wears(thing, true);
            }
            ON_BELT => self.tells(told::TO_BELT, thing),
            _ => {
                self.tells(told::TO_BAG, thing);
                self.wears(thing, false);
            }
        }
    }

    /// `BeltWidth`: how many things the belt takes. Scripts decide.
    pub fn belt_width(&self) -> u32 {
        // SAFETY: scripts are open while somebody carries things.
        unsafe {
            let width = self.outfit().filter(|_| self.is_of_a(Kind::Actor)).map_or(0, |worn| {
                artefacts_held(worn)
            });
            let asked = Function::find_for::<i32>(b"actor_menu_inventory.CInventory_BeltWidth");
            asked.map_or(width, |count| count.ask::<i32>((f64::from(width),)) as u32)
        }
    }

    /// `MaxCarryWeight` of all but the player
    pub fn takes_weight(&self) -> f32 {
        max_weight(self.bag.max_weight(), self.outfit().map(|worn| worn.more_weight[1]))
    }

    fn slot(&self, slot: u16) -> Option<&Slot> {
        self.slots.get(slot as usize).filter(|_| slot != NO_SLOT)
    }

    /// The thing in a slot
    pub fn in_slot(&self, slot: u16) -> Carried {
        self.slot(slot).map_or(Carried::NONE, |s| s.thing.get())
    }

    fn put(&self, slot: u16, thing: Carried) {
        if let Some(s) = self.slot(slot) {
            s.thing.set(thing);
        }
    }

    pub(crate) fn slot_numbers(&self) -> core::ops::RangeInclusive<u16> {
        1..=self.last_slot
    }

    pub(crate) fn makes_belt_useful(&self) {
        self.belt_useful.set(true);
    }

    pub fn in_hands(&self) -> Carried {
        self.in_slot(self.active.get())
    }

    /// `IsSlotBlocked`: the slot that a thing is for
    pub fn is_blocked(&self, slot: u16) -> bool {
        self.slot(slot).is_some_and(|s| s.blocked.get() > 0)
    }

    fn can_be_used(&self, slot: u16) -> bool {
        self.slot(slot).is_some_and(|s| s.for_hands)
    }

    /// `BlockSlot`, `UnblockSlot`
    pub fn block(&self, slot: u16, blocked: bool) {
        if let Some(s) = self.slot(slot) {
            s.blocked.set(if blocked { s.blocked.get().wrapping_add(1) } else { s.blocked.get().wrapping_sub(1) });
        }
    }

    /// `Clear`
    pub fn clear(&self) {
        for list in [&self.all, &self.bag.bag, &self.belt] {
            list.change(Vec::clear);
        }
        self.bag.owner.set(null_mut());
        self.slot_numbers().for_each(|slot| self.put(slot, Carried::NONE));
        self.weigh_after_change();
    }

    /// In grams, without what the player's things add
    pub fn carries_most(&self, grams: f32) {
        self.max_weight.set(grams);
        self.weigh();
    }

    /// `CalcTotalWeight`
    pub fn weigh(&self) {
        self.weight.set(self.all.iter().fold(0.0, |sum, thing| sum + thing.weight()));
    }

    /// The same, and `InvalidateState`
    fn weigh_after_change(&self) {
        self.weigh();
        self.has_changed();
    }

    /// `InvalidateState`
    pub fn has_changed(&self) {
        self.changed_on_frame.set(frame());
    }

    // ---- what is in the hands ----

    /// `Activate`
    pub fn activate(&self, slot: u16, by_force: bool) {
        assert!(slot <= self.last_slot, "wrong slot number");
        let thing = self.in_slot(slot);
        if thing.is_there() && !by_force && self.is_blocked(thing.own_slot()) {
            // for when it is not blocked any more
            self.previous.set(slot);
            return;
        }
        let active = self.active.get();
        if active == slot || (!by_force && self.next.get() == slot) {
            self.next.set(slot);
            return;
        }
        if slot != NO_SLOT && !self.can_be_used(slot) {
            return;
        }
        if active == NO_SLOT {
            if thing.is_there() {
                self.next.set(slot);
            } else if slot == GRENADE_SLOT {
                // another grenade from the bag
                if let Some(grenade) = self.bag.bag.iter().find(|t| t.own_slot() == GRENADE_SLOT) {
                    self.to_slot(GRENADE_SLOT, grenade, true, false);
                }
            }
        } else if slot == NO_SLOT || thing.is_there() {
            if !by_force && self.in_slot(active).is_there() {
                self.in_slot(active).is_put_away();
            } else {
                // The weapon is about to be destroyed: there is nothing to put away.
                if thing.is_there() {
                    thing.comes_in_hand();
                }
                self.active.set(slot);
            }
            self.next.set(slot);
        }
    }

    /// `ActiveWeapon`: a second press puts the weapon away.
    pub fn press(&self, slot: u16) {
        let in_hands = self.active.get() == slot && self.in_slot(slot).is_there();
        self.activate(if in_hands { NO_SLOT } else { slot }, false);
    }

    /// `Action`: what a key takes in hand or puts away, if the thing in the hands has no use for it. `has_pda`: the PDA is a thing, not only a
    /// window.
    pub fn key(&self, key: u32, has_pda: bool) {
        match key {
            action::WEAPON_1..action::ARTEFACT => self.press((key - action::WEAPON_1 + 1) as u16),
            action::ARTEFACT => self.press(ARTEFACT_SLOT),
            action::PDA if has_pda => {
                let active = self.in_slot(self.active.get());
                let is_out = active.is_there() && active.is_a(Kind::Pda);
                self.activate(if is_out { NO_SLOT } else { PDA_SLOT }, false);
            }
            _ => {}
        }
    }

    /// `Update`
    pub fn update(&self) {
        if !self.switches() {
            return;
        }
        self.drop_marked();
    }

    /// Whether what is marked is dropped in this frame
    fn switches(&self) -> bool {
        let active = self.active.get();
        let next = self.next.get();
        let thing = self.in_slot(active);
        if active == next {
            if thing.is_there() && thing.hands() == InTheHands::Hidden {
                thing.comes_in_hand();
            }
            return true;
        }
        if self.is_viewed() && self.in_slot(next).is_there() && !self.in_slot(next).fits_hands() {
            return false;
        }
        let hands = if thing.is_there() { thing.hands() } else { InTheHands::Hidden };
        if hands != InTheHands::Hidden {
            if hands == InTheHands::Idle {
                thing.is_put_away();
            }
            return true;
        }
        if self.changes_grenade.get() {
            self.take_next_grenade();
        }
        // The grenade may have changed it.
        let next = self.next.get();
        let thing = self.in_slot(next);
        if thing.is_there() {
            if self.is_blocked(thing.own_slot()) {
                self.activate(self.active.get(), false);
                return false;
            }
            thing.comes_in_hand();
        }
        let before = (self.active.get(), self.in_hands());
        self.active.set(self.next.get());
        self.tell_in_use(before.1, self.active.get(), before.0);
        true
    }

    /// `UpdateDropTasks`
    fn drop_marked(&self) {
        let drop = |thing: Carried| {
            if thing.is_there() && thing.is(TO_DROP) {
                thing.mark(false);
                thing.thing().set(CAN_TRADE, false);
                thing.is_let_go();
            }
        };
        self.slot_numbers().for_each(|slot| drop(self.in_slot(slot)));
        self.belt.iter().for_each(drop);
        self.bag.bag.iter().for_each(drop);
        if self.dropped.replace(false) {
            self.wear_what_can_be_worn();
        }
    }

    /// `SetSlotsBlocked`: `mask` has a bit for every slot.
    pub fn set_blocked(&self, mask: u16, blocked: bool) {
        for slot in self.slot_numbers() {
            if u32::from(mask) & 1u32.wrapping_shl(slot.into()) != 0 {
                self.block(slot, blocked);
            }
        }
        if blocked {
            self.put_away_blocked();
        } else {
            self.take_previous();
        }
    }

    /// `TryDeactivateActiveSlot`
    fn put_away_blocked(&self) {
        let is_blocked = |slot: u16| {
            let thing = self.in_slot(slot);
            thing.is_there() && (self.is_blocked(thing.own_slot()) || !self.can_be_used(slot))
        };
        let (active, next) = (self.active.get(), self.next.get());
        let slot = if is_blocked(active) {
            self.in_slot(active).calms_down();
            active
        } else if is_blocked(next) {
            next
        } else {
            return;
        };
        self.activate(NO_SLOT, false);
        self.previous.set(slot);
    }

    /// `TryActivatePrevSlot`
    fn take_previous(&self) {
        let previous = self.previous.get();
        let thing = self.in_slot(previous);
        if (self.active.get() == NO_SLOT || self.next.get() == NO_SLOT)
            && thing.is_there()
            && !self.is_blocked(thing.own_slot())
            && self.can_be_used(previous)
        {
            self.activate(previous, false);
            self.previous.set(NO_SLOT);
        }
    }

    // ---- what fits where ----

    /// `CanPutInSlot`
    pub fn fits_slot(&self, slot: u16) -> bool {
        self.slots_useful.get()
            && !(matches!(slot, OUTFIT_SLOT | PDA_SLOT) && self.is_of_a(Kind::Stalker))
            && (slot != HELMET_SLOT || self.outfit().is_none_or(|worn| worn.takes_helmet))
            && (slot != BACKPACK_SLOT || self.outfit().is_none_or(|worn| worn.takes_backpack))
            && slot != NO_SLOT
            && slot <= self.last_slot
            && !self.in_slot(slot).is_there()
    }

    /// `CanPutInBelt`
    pub fn fits_belt(&self, thing: Carried) -> bool {
        !self.belt.has(thing)
            && self.belt_useful.get()
            && thing.is_there()
            && thing.is(BELT)
            && (self.belt.len() as u32) < self.belt_width()
    }

    /// `CanPutInRuck`
    pub fn fits_bag(&self, thing: Carried) -> bool {
        !self.bag.bag.has(thing)
    }

    /// `CanTakeItem`: only the player can carry too much.
    pub fn can_take(&self, thing: Carried) -> bool {
        // SAFETY: see `Carried::is`
        let is_gone = unsafe { (*thing.whole()).object.goes() };
        if is_gone || !unsafe { thing.object().may_be_taken() } {
            return false;
        }
        if self.is_of_a(Kind::Actor) {
            return true;
        }
        let too_heavy = self.weight.get() + thing.weight() > self.takes_weight();
        !too_heavy
    }

    // ---- moving a thing ----

    /// Takes the thing out of its slot, and out of the hands first. Returns whether it was in one.
    fn leave_slot(&self, thing: Carried) -> bool {
        let slot = thing.slot();
        if slot == NO_SLOT {
            return false;
        }
        if self.active.get() == slot {
            self.activate(NO_SLOT, false);
        }
        self.put(slot, Carried::NONE);
        true
    }

    /// `Slot`. `strict`: put it there even if it does not fit.
    pub fn to_slot(&self, slot: u16, thing: Carried, may_activate: bool, strict: bool) -> bool {
        if slot == NO_SLOT || slot > self.last_slot || self.in_slot(slot) == thing {
            return false;
        }
        if !strict && !self.fits_slot(slot) {
            return false;
        }
        let before = self.in_slot(slot);
        self.put(slot, thing);
        self.bag.bag.remove(thing);
        self.belt.remove(thing);
        if thing.slot() != slot {
            self.leave_slot(thing);
        }
        let active = self.active.get();
        let is_free = active == slot || (active == NO_SLOT && self.next.get() == NO_SLOT);
        if is_free && may_activate && !thing.is_a(Kind::Pda) {
            self.activate(slot, false);
            if active == slot {
                self.tell_in_use(before, slot, slot);
            }
        }
        let place = thing.place();
        self.tell_place(thing, IN_SLOT);
        thing.set_place(thing.place() >> 10 << 10 | slot << 4 | IN_SLOT);
        thing.is_in(What::ToSlot, place);
        thing.works(true);
        true
    }

    /// `Belt`
    pub fn to_belt(&self, thing: Carried, strict: bool) -> bool {
        if !strict && !self.fits_belt(thing) {
            return false;
        }
        let was_in_slot = self.leave_slot(thing);
        self.belt.push(thing);
        if !was_in_slot {
            self.bag.bag.remove(thing);
        }
        self.weigh_after_change();
        thing.set_kind_of_place(ON_BELT);
        self.tell_place(thing, ON_BELT);
        if was_in_slot {
            thing.works(false);
        }
        thing.works(true);
        true
    }

    /// `Ruck`
    pub fn to_bag(&self, thing: Carried, strict: bool) -> bool {
        if !strict && !self.fits_bag(thing) {
            return false;
        }
        let was_in_slot = self.leave_slot(thing);
        if !was_in_slot {
            self.belt.remove(thing);
        }
        self.bag.bag.push(thing);
        self.weigh_after_change();
        self.tell_place(thing, IN_BAG);
        let place = thing.place(); // scripts may have moved it meanwhile
        thing.set_kind_of_place(IN_BAG);
        thing.is_in(What::ToBag, place);
        if was_in_slot {
            thing.works(false);
        }
        true
    }

    /// `Take`
    pub fn comes(&self, thing: Carried, may_activate: bool, strict: bool) {
        // SAFETY: see `Carried::is`
        unsafe {
            let it = thing.whole();
            (*it).bag = self;
            thing.mark(false);
            (*it).thing.set(CAN_TRADE, (*it).thing.can_trade != 0);
            (*it).thing.section = (*it).object.section().c_text();
            (*it).thing.id = (*it).object.id();
        }
        self.take(thing, may_activate, strict);
        if let Some(owner) = self.whose_things() {
            // SAFETY: both are there.
            unsafe { Owner::gets(owner, thing) };
        }
        self.weigh_after_change();
        thing.works(false);
        self.shows(thing, true);
    }

    /// `DropItem`
    pub fn goes(&self, thing: Carried, is_destroyed: bool, no_shell: bool) {
        thing.works(true);
        self.leave(thing, is_destroyed);
        // SAFETY: see `Carried::is`
        unsafe { (*thing.whole()).bag = null() };
        if let Some(owner) = self.whose_things() {
            // SAFETY: as above
            unsafe { Owner::loses(owner, thing, is_destroyed) };
        }
        self.weigh_after_change();
        self.dropped.set(true);
        self.shows(thing, false);
        if !no_shell && thing.is_a(Kind::Weapon) {
            if let Some(player) = self.whose().filter(|who| who.is(Kind::Actor)) {
                // SAFETY: the player is there.
                let look = unsafe { item::Item::look_of(player) };
                Arm::of(thing.object()).expect("a weapon").flies_with(throw_speed(look));
            }
        }
        // SAFETY: it is there.
        unsafe { xr_rs_thing_parent(thing.object(), None, no_shell) };
    }

    /// The start of `Take`. `strict`: it goes where it was before, whether it fits or not.
    fn take(&self, thing: Carried, may_activate: bool, strict: bool) {
        self.all.push(thing);
        if !strict {
            thing.set_kind_of_place(NOWHERE);
        }
        let to_slot = |slot| self.to_slot(slot, thing, may_activate, strict);
        let before = thing.kind_of_place();
        let placed = match before {
            ON_BELT => self.to_belt(thing, strict),
            IN_BAG => self.to_bag(thing, strict),
            IN_SLOT => to_slot(thing.last_slot()),
            _ => false,
        };
        if placed {
            return;
        }
        if before != NOWHERE {
            thing.set_kind_of_place(NOWHERE);
        }
        if !thing.is(BAG_FIRST) {
            let slot = thing.own_slot();
            if self.fits_slot(slot) {
                to_slot(slot);
                return;
            }
            if self.fits_belt(thing) {
                self.to_belt(thing, strict);
                return;
            }
        }
        self.to_bag(thing, strict);
    }

    /// The end of `CInventoryOwner::OnItemTake`: what was in the hands when the game was saved gets there again.
    pub fn taken(&self, thing: Carried) {
        let saved = self.saved_slot.get();
        if saved != NO_SLOT && thing.slot() == saved && self.in_slot(saved).is_there() {
            self.activate(saved, false);
            self.saved_slot.set(NO_SLOT);
        }
    }

    /// The start of `DropItem`
    fn leave(&self, thing: Carried, is_destroyed: bool) {
        match thing.kind_of_place() {
            ON_BELT => {
                if !self.belt.remove(thing) {
                    say("! ERROR: CInventory::Drop item not found in belt...");
                }
                thing.works(false);
            }
            IN_BAG => {
                if !self.bag.bag.remove(thing) {
                    say("! ERROR: CInventory::Drop item not found in ruck...");
                }
            }
            IN_SLOT => {
                let slot = thing.slot();
                // The dead player keeps the weapon in hand.
                if self.active.get() == slot && (!self.is_of_a(Kind::Actor) || self.whose().is_some_and(is_alive)) {
                    self.activate(NO_SLOT, is_destroyed);
                }
                self.put(slot, Carried::NONE);
                thing.works(false);
            }
            _ => {}
        }
        if !self.all.remove(thing) {
            say("! CInventory::Drop item not found in inventory!!!");
        }
    }

    /// `IsBeltUseful`: things have to be on the belt to be of use.
    pub(super) fn needs_belt(&self) -> bool {
        self.belt_useful.get()
    }

    /// The most that it takes, which the player can change
    pub fn max_weight(&self) -> &Cell<f32> {
        &self.max_weight
    }

    /// As it was weighed the last time
    pub fn weight(&self) -> f32 {
        self.weight.get()
    }

    pub fn last_slot(&self) -> u16 {
        self.last_slot
    }

    /// `GetPrevActiveSlot`
    pub fn before(&self) -> u16 {
        self.previous.get()
    }

    pub(crate) fn set_before(&self, slot: u16) {
        self.previous.set(slot);
    }

    pub fn first_on_belt(&self) -> Option<Carried> {
        self.belt.iter().next()
    }

    /// The slot in use
    pub fn active(&self) -> u16 {
        self.active.get()
    }

    /// What is in this one is in the hands again once it has come back.
    pub(super) fn save_slot(&self, slot: u16) {
        self.saved_slot.set(slot);
    }

    /// `SetActiveSlot`: this one is in use, without a word.
    pub fn use_slot(&self, slot: u16) {
        self.active.set(slot);
        self.next.set(slot);
    }

    // ---- all things ----

    /// `AddAvailableItems`: everything but the bolt and the PDA in their slots
    pub fn available(&self, for_trade: bool, ask_script: bool, mut add: impl FnMut(Carried)) {
        let can_trade = |thing: Carried| !for_trade || thing.can_trade();
        self.each_available(can_trade, |thing| {
            if !ask_script || self.is_allowed_by_script(thing) {
                add(thing);
            }
        });
    }

    fn is_allowed_by_script(&self, thing: Carried) -> bool {
        // SAFETY: scripts are open while somebody carries things.
        unsafe {
            let Some(may) = Function::find_for::<bool>(b"actor_menu_inventory.CInventory_ItemAvailableToTrade") else { return true };
            may.ask((self.whose().map(|who| who.for_scripts()), thing.object().for_scripts()))
        }
    }

    /// `CActor::OnItemDropUpdate`: once something is dropped, another one may be worn instead.
    fn wear_what_can_be_worn(&self) {
        let Some(who) = self.whose().filter(|who| who.is(Kind::Actor)) else { return };
        for thing in self.all.iter() {
            // SAFETY: all are there.
            if !thing.object().goes() && !thing.is(TO_DROP) && !unsafe { Wearer::has(who, thing.object().id()) } {
                self.wears(thing, true);
            }
        }
    }

    /// `Action`: the thing in the hands gets the command first.
    pub fn action(&self, command: u32, flags: u32, has_pda: bool) -> bool {
        const START: u32 = 1; // `CMD_START`
        if matches!(command, action::FIRE | action::ZOOM) && self.is_of_a(Kind::Actor) {
            if let Some(player) = self.whose().and_then(Player::of) {
                // SAFETY: the bag is theirs.
                unsafe { player.seeds(command == action::ZOOM, 0) };
            }
        }
        let active = self.in_hands();
        if active.is_there() && active.takes_key(command, flags) {
            return true;
        }
        if flags & START != 0 {
            self.key(command, has_pda);
        }
        false
    }

    /// The same for Rust
    pub fn each_wanted(&self, for_trade: bool, ask_script: bool, mut add: impl FnMut(Carried)) {
        let mut all = Vec::new();
        self.each_available(|thing| !for_trade || thing.can_trade(), |thing| all.push(thing));
        all.into_iter().filter(|thing| !ask_script || self.is_allowed_by_script(*thing)).for_each(&mut add);
    }

    /// `ModifyFrame`: when something came or went last
    pub fn changed_on_frame(&self) -> u32 {
        self.bag.changed_on_frame.get()
    }
    /// `MaxCarryWeight` of who has it
    pub fn most_carried(&self) -> f32 {
        let Some(owner) = self.whose_things() else { return 0.0 };
        // SAFETY: it is there.
        match unsafe { Owner::player(owner) } {
            Some(player) => unsafe { player.most_weight() },
            None => self.takes_weight(),
        }
    }
    /// What is in this slot is not offered for trade.
    pub fn is_persistent(&self, slot: u16) -> bool {
        self.slot(slot).is_some_and(|s| s.persistent)
    }

    /// Everything but the bolt and the PDA in their slots, if `can_trade` allows it
    pub fn each_available(&self, can_trade: impl Fn(Carried) -> bool, mut add: impl FnMut(Carried)) {
        self.bag.bag.iter().filter(|&t| can_trade(t)).for_each(&mut add);
        if self.belt_useful.get() {
            self.belt.iter().filter(|&t| can_trade(t)).for_each(&mut add);
        }
        if self.slots_useful.get() {
            for slot in self.slot_numbers() {
                let thing = self.in_slot(slot);
                let persistent = self.slot(slot).is_some_and(|s| s.persistent);
                if thing.is_there() && can_trade(thing) && (!persistent || thing.own_slot() == GRENADE_SLOT) {
                    add(thing);
                }
            }
        }
    }

    /// `CInventoryOwner::sell_useless_items`: an NPC keeps bolts, weapons that are or were in a slot, and its PDA.
    pub fn sell_useless(&self) {
        for thing in self.all.iter() {
            let is_kept = crate::items::missile::is_bolt(thing.object())
                || thing.last_slot() != NO_SLOT && thing.is_a(Kind::Weapon)
                || thing.is_a(Kind::Pda) && self.whose().is_some_and(|who| pda::of_thing(thing.object()).is_some_and(|pda| pda.first_owner() == who.id()));
            if !is_kept {
                thing.mark(false);
                // SAFETY: it is there.
                unsafe { wants_to_go(thing.object()) };
            }
        }
    }

    // ---- searches ----

    /// The thing with that number
    pub fn by_id(&self, id: u16) -> Carried {
        self.all.find(|t| t.id() == id)
    }

    /// The first one of that section
    pub fn by_name(&self, name: &CStr) -> Carried {
        self.all.find(|t| t.section() == name)
    }

    /// `GetAny`: the first one that is of use, on the belt before those in the bag
    pub fn useful(&self, name: &CStr) -> Carried {
        let is_wanted = |t: Carried| t.section() == name && t.is_useful();
        let on_belt = self.belt.find(is_wanted);
        if on_belt.is_there() { on_belt } else { self.bag.bag.find(is_wanted) }
    }

    /// `Same`: another one of the same section in the bag
    pub fn same(&self, thing: Carried) -> Carried {
        self.bag.bag.find(|t| t != thing && t.section() == thing.section())
    }

    /// `SameSlot`: another one for that slot in the bag
    pub fn for_slot(&self, slot: u16, thing: Carried) -> Carried {
        self.bag.bag.find(|t| slot != NO_SLOT && t != thing && t.own_slot() == slot)
    }

    pub fn count(&self, name: &CStr) -> u32 {
        self.all.iter().filter(|t| t.section() == name).count() as u32
    }

    // ---- grenades ----

    /// `ActivateNextGrenage`
    pub fn take_next_grenade(&self) -> bool {
        if self.active.get() == NO_SLOT || !self.is_viewed() {
            return false;
        }
        let current = self.in_hands();
        if !current.is_there() {
            // The grenade in hand is gone before it was put away: there is nothing to change any more.
            self.changes_grenade.set(false);
            return false;
        }
        // A number for the kind of grenade, 0 if it is none
        let kind = |thing: Carried| if thing == current || (thing.is_there() && crate::items::missile::grenade(thing.object()).is_some()) { thing.section().as_ptr() as u64 } else { 0 };
        let grenades: Vec<_> = self.bag.bag.iter().map(|t| (kind(t), t)).filter(|g| g.0 != 0).collect();
        let kinds: Vec<_> = grenades.iter().map(|g| g.0).collect();
        let Some(next) = next_grenade(kind(current), &kinds) else { return false };
        let next = grenades[next].1;
        self.changes_grenade.set(false);
        self.to_bag(current, false);
        self.to_slot(next.own_slot(), next, true, false);
        true
    }

    /// `ActivateDeffered`
    pub fn change_grenade(&self) {
        self.changes_grenade.set(true);
        self.activate(NO_SLOT, false);
    }

    // ---- food ----

    /// `Eat`
    pub fn eat(&self, food: Carried) -> bool {
        if !food.is_there() || !food.is_a(Kind::EatableItem) {
            return false;
        }
        // SAFETY: see `Carried::is`
        let is_here = unsafe { core::ptr::eq((*food.whole()).bag, self) };
        let eater = self.whose().filter(|who| is_here && who.is(Kind::EntityAlive) && food.object().parent().is_some_and(|by| by.id() == who.id()));
        let Some(eater) = eater else { return false };
        let eats = Eater::new(eater);
        // SAFETY: The food is still there: what is destroyed goes at the end of the frame.
        unsafe {
            eats.eats(&Section::new(&config(), food.section()));
            small::eaten(food.object());
        }
        let windows = || game_windows::now().expect("the player has windows");
        let food_now = || unsafe { *small::food(food.object()).expect("something to eat") };
        // SAFETY: the one who eats is there.
        if unsafe { crate::creatures::player() } == Some(eater) {
            self.tells(told::USES, food);
            let now = food_now();
            if food.is(WEARS) && now.left < 1 && now.goes_when_empty == 1 {
                unsafe { windows().spread_current() };
            }
            unsafe { windows().forget_current() };
        }
        let now = food_now();
        if now.left == 0 {
            if now.goes_when_empty != 1 {
                return false;
            }
            food.mark(true);
        }
        true
    }
}

fn frame() -> u32 {
    // SAFETY: the device stays.
    unsafe { (*crate::engine_device::data()).frame }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_loses_the_first_of_two() {
        let mut chest = Chest::new();
        [3, 5, 3, 7].into_iter().for_each(|id| chest.put(id));
        chest.take(3);
        chest.take(9);
        // SAFETY: that is what C++ reads.
        let seen = unsafe { core::slice::from_raw_parts(chest.ids.at, chest.ids.count as usize) };
        assert_eq!(seen, [5, 3, 7]);
    }
}
