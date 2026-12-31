//! The player's menu: the inventory, the search of bodies and boxes, trade, and repairs with upgrades. `CUIActorMenu`
//! (`src/xrGame/ui/UIActorMenu.cpp`) stays as a name for scripts and answers what is asked here; the window, what is in it
//! and what it does is here.
//!
//! A [`Menu`] has the shelves ([`super::shelf`]), the two cards about people, the page of upgrades, texts and buttons. Things,
//! people, trades and scripts are the game's. The menu asks about them, and orders what is to happen, through a [`Game`].
//! Numbers and rules without a menu are in [`super::menu`].
//!
//! Scripts take part in many of the answers, and may call the menu again. So nothing is borrowed while the game is asked.

#![allow(clippy::missing_safety_doc)]

use super::{game_windows, things};
use super::native;
use super::own::What;
use crate::handles::{Sound, TWO_D};
use super::hints::{xr_rs_hint_hide, Whose};
use super::hud::key_name;
use super::hud_page::Display;
use super::item_card::{ItemCard, UpgradeCard};
use super::list_box::{Numbers, Row};
use super::menu::{can_be_sold, condition_bar, deal, drop_rule, is_too_far, sort, times_shown, trade_tip, Deal, Offer, Room, Tip};
use super::message_box::Asking;
use super::own::{button, key, Base, Held, Own};
use super::page::{clock, cursor, joined, said, translated, Control, Kind, Layout, Owned, Settings};
use super::person_card;
use super::talk_page;
use super::player_state;
use super::pop_up::{self, PopUp};
use super::shared::{OnceCell, Rc, RefCell, Weak};
use super::shelf::{Event, Icon, Keeper, Shelf, ShelfKind, Shelves};
use super::upgrade_page;
use super::window_tree::Face;
use super::xml::Node;
use crate::items::prices::{all_there, BUYS, SELLS};
use crate::key_bindings;
use crate::math::color::rgba;
use crate::math::{Rect, Vec2};
use core::cell::Cell;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// `CUIActorMenu*`
/// `CInventoryItem*`
pub type Thing = *mut c_void;
/// `CInventoryOwner*`
pub type Person = *mut c_void;
/// `CInventoryBox*`
pub type Chest = *mut c_void;
type Name = *const c_char;

/// `EInventorySlots`
pub(super) mod slot {
    pub const NONE: u32 = 0;
    pub const KNIFE: u32 = 1;
    pub const SECOND: u32 = 2;
    pub const THIRD: u32 = 3;
    pub const GRENADE: u32 = 4;
    pub const BOLT: u32 = 6;
    pub const OUTFIT: u32 = 7;
    pub const PDA: u32 = 8;
    pub const DETECTOR: u32 = 9;
    pub const HELMET: u32 = 12;
    pub const BACKPACK: u32 = 13;
}

/// `EGameActions`, compared in `UIActorMenu.cpp`
mod action {
    pub const OBVIOUS: u32 = 7;
    pub const DROP: u32 = 39;
    pub const USE: u32 = 40;
    pub const QUIT: u32 = 45;
    pub const INVENTORY: u32 = 47;
}

/// `EMenuMode`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Closed,
    Inventory,
    Trade,
    Upgrade,
    Search,
}

/// `EDDListType`: what a shelf is for. Scripts know these numbers.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    None,
    Slot,
    Bag,
    Belt,
    /// What the player offers
    Offered,
    PartnerBag,
    /// What the player wants
    Wanted,
    Body,
    Quick,
    Trash,
}

/// `XrRsMenuKind`: what a thing is, as bits
pub(super) mod kind {
    pub const AMMO: u32 = 1;
    pub const WEAPON: u32 = 2;
    pub const SCOPE: u32 = 4;
    pub const SILENCER: u32 = 8;
    pub const LAUNCHER: u32 = 16;
    pub const MAGAZINED: u32 = 32;
    pub const OUTFIT: u32 = 64;
    pub const HELMET: u32 = 128;
    pub const BACKPACK: u32 = 256;
    /// A medkit or something against radiation
    pub const MEDICINE: u32 = 512;
    pub const BOTTLE: u32 = 1024;
    pub const EDIBLE: u32 = 2048;
    /// For the quick slots
    pub const QUICK: u32 = 4096;
    pub const ARTEFACT: u32 = 8192;
    pub const ADDONS: [u32; 3] = [SCOPE, SILENCER, LAUNCHER];
}

/// What the menu wants to know of a thing
pub struct Facts {
    /// Name of the section, and where it is kept: equal names have the same place
    pub section: Name,
    pub section_key: u64,
    /// Of the settings, for the tabs that sort the bag
    pub group: Name,
    pub name: Name,
    pub kinds: u32,
    pub width: i32,
    pub height: i32,
    pub id: u16,
    pub owner: u16,
    /// The slot that it is for, and the one where it is
    pub slot: u16,
    pub lies_in_slot: u16,
    /// `EItemPlace`
    pub lies: u32,
    pub condition: f32,
    /// How often it can be used
    pub uses: u32,
    pub is_quest: bool,
    pub is_for_belt: bool,
    pub is_for_bag: bool,
    pub is_useful: bool,
    pub can_be_sold: bool,
    /// It is in its slot, and the settings want that to be seen in the bag.
    pub is_worn: bool,
    /// Of a suit: a helmet or a backpack go with it.
    pub allows_helmet: bool,
    pub allows_backpack: bool,
}

/// The same of somebody
pub struct About {
    pub at: [f32; 3],
    pub money: u32,
    /// The frame in which their things changed last
    pub frame: u32,
    pub belt_width: u32,
    pub id: u16,
    pub has_suit: bool,
    pub allows_helmet: bool,
    pub allows_backpack: bool,
    pub is_monster: bool,
    pub is_rich: bool,
    pub is_alive: bool,
    /// Dead, others may give them things.
    pub can_be_given: bool,
    /// They keep talking from afar.
    pub does_not_mind: bool,
}

/// `XrRsMenuDeed`: what is told to the server
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Deed {
    ToSlot,
    ToBelt,
    ToBag,
    Eat,
    Throw,
    Activate,
}

/// `XrRsMenuSound`. For the first ones see [`Deed`].
#[repr(u32)]
#[derive(Clone, Copy)]
enum Noise {
    ToSlot,
    ToBelt,
    ToBag,
    Throw,
    Open,
    Close,
    Popup,
    Attach,
    Detach,
    Use,
}
const SOUNDS: [(Noise, &CStr); 10] = [
    (Noise::Open, c"snd_open"),
    (Noise::Close, c"snd_close"),
    (Noise::ToSlot, c"snd_item_to_slot"),
    (Noise::ToBelt, c"snd_item_to_belt"),
    (Noise::ToBag, c"snd_item_to_ruck"),
    (Noise::Popup, c"snd_properties"),
    (Noise::Throw, c"snd_drop_item"),
    (Noise::Attach, c"snd_attach_addon"),
    (Noise::Detach, c"snd_detach_addon"),
    (Noise::Use, c"snd_item_use"),
];

/// `XrRsMenuThings`: which things of somebody
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Which {
    Belt,
    Bag,
    /// Of somebody who trades
    ForSale,
    /// Of a body, or of somebody who is searched alive
    Found,
}

// ---- the menu of a thing ----

/// `XrRsMenuAction`: what a click on an entry does
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    ToSlot = 1,
    ToBelt,
    ToBag,
    Donate,
    Use,
    Throw,
    ThrowAll,
    Attach,
    DetachScope,
    DetachSilencer,
    DetachLauncher,
    Unload,
    Repair,
    Play,
    /// The first of ten for scripts
    Script,
}

struct Entry(&'static CStr, Action);

mod entry {
    use super::{Action, Entry};
    pub const TO_SLOT: Entry = Entry(c"st_move_to_slot", Action::ToSlot);
    pub const TO_BELT: Entry = Entry(c"st_move_on_belt", Action::ToBelt);
    pub const TO_BAG: Entry = Entry(c"st_move_to_bag", Action::ToBag);
    pub const UNEQUIP: Entry = Entry(c"st_unequip", Action::ToBag);
    pub const UNEQUIP_BACKPACK: Entry = Entry(c"st_unequip_backpack", Action::ToBag);
    pub const UNDRESS_HELMET: Entry = Entry(c"st_undress_helmet", Action::ToBag);
    pub const UNDRESS_OUTFIT: Entry = Entry(c"st_undress_outfit", Action::ToBag);
    pub const DRESS_OUTFIT: Entry = Entry(c"st_dress_outfit", Action::ToSlot);
    pub const DRESS_HELMET: Entry = Entry(c"st_dress_helmet", Action::ToSlot);
    pub const EQUIP_BACKPACK: Entry = Entry(c"st_equip_backpack", Action::ToSlot);
    pub const DETACH_LAUNCHER: Entry = Entry(c"st_detach_gl", Action::DetachLauncher);
    pub const DETACH_SCOPE: Entry = Entry(c"st_detach_scope", Action::DetachScope);
    pub const DETACH_SILENCER: Entry = Entry(c"st_detach_silencer", Action::DetachSilencer);
    pub const UNLOAD: Entry = Entry(c"st_unload_magazine", Action::Unload);
    pub const USE: Entry = Entry(c"st_use", Action::Use);
    pub const DRINK: Entry = Entry(c"st_drink", Action::Use);
    pub const EAT: Entry = Entry(c"st_eat", Action::Use);
    pub const PLAY: Entry = Entry(c"st_play", Action::Play);
    pub const THROW: Entry = Entry(c"st_drop", Action::Throw);
    pub const THROW_ALL: Entry = Entry(c"st_drop_all", Action::ThrowAll);
    pub const REPAIR: Entry = Entry(c"ui_inv_repair", Action::Repair);
    pub const DONATE: Entry = Entry(c"st_donate", Action::Donate);
}

const DRINKS: [&[u8]; 2] = [b"vodka", b"energy_drink"];
const FOOD: [&[u8]; 3] = [b"bread", b"kolbasa", b"conserva"];

// ---- the window ----

const BELT_CELLS: usize = 5;
const QUICK_SLOTS: usize = 4;
/// The keys of the quick slots: their texts, and what those say
const KEYS: [(&CStr, &CStr); QUICK_SLOTS] = [
    (c"quick_slot1_text", c"quick_use_str_1"),
    (c"quick_slot2_text", c"quick_use_str_2"),
    (c"quick_slot3_text", c"quick_use_str_3"),
    (c"quick_slot4_text", c"quick_use_str_4"),
];

/// One where something is worn. All parts can be missing.
#[derive(Default)]
struct Slot {
    shelf: Option<Rc<Shelf>>,
    light: Option<Control>,
    condition: Option<Control>,
}

struct Lists {
    belt: Rc<Shelf>,
    bag: Rc<Shelf>,
    /// The player's own bag during a trade
    trade_bag: Rc<Shelf>,
    offered: Rc<Shelf>,
    partner_bag: Rc<Shelf>,
    wanted: Rc<Shelf>,
    body: Rc<Shelf>,
    quick: Rc<Shelf>,
    trash: Rc<Shelf>,
}

struct Buttons {
    buy: Control,
    sell: Control,
    take_all: Control,
    put_all: Control,
    exit: Control,
}

/// A tab of the bag, and the groups that it shows
struct Tab {
    button: Control,
    groups: &'static CStr,
}

struct Parts {
    left_back: Control,
    upgrades: Rc<upgrade_page::Page>,
    cards: [Rc<person_card::Card>; 2],
    /// Between the bag and what is offered, with its price and weight
    offered_line: [Control; 3],
    wanted_line: [Control; 3],
    /// The word before the weight, the weight, and how much is possible
    load: [Control; 3],
    partner_load: [Control; 2],
    partner_load_end: f32,
    quick_lights: Vec<Control>,
    belt_lights: Vec<Control>,
    lists: Lists,
    /// Over the cells of the belt that a suit does not have
    belt_covers: Vec<Control>,
    helmet_cover: Control,
    backpack_cover: Control,
    money: Control,
    partner_money: Control,
    keys: [Control; QUICK_SLOTS],
    buttons: Buttons,
    /// By their numbers. The first is none.
    slots: Vec<Slot>,
    state: Rc<player_state::Page>,
    tabs: Vec<Tab>,
    /// Entries about a thing
    popup: Control,
    /// About the thing under the cursor. It lies over the menu, not in it.
    item_card: ItemCard,
    /// `None`: this game has no upgrades.
    upgrade_card: Option<Rc<UpgradeCard>>,
    question: Owned,
    note: Owned,
}

pub struct Menu {
    sounds: RefCell<[Option<Sound>; SOUNDS.len()]>,
    window: Control,
    shelves: Rc<Shelves>,
    parts: OnceCell<Parts>,
    /// The icon that was clicked last
    current: RefCell<Weak<Icon>>,
    /// The one that is shown with its upgrades
    upgraded: RefCell<Weak<Icon>>,
    mode: Cell<Mode>,
    player: Cell<Person>,
    partner: Cell<Person>,
    chest: Cell<Chest>,
    /// The player's and the partner's
    /// The frame in which the partner's things changed last, as they are shown
    partner_frame: Cell<u32>,
    /// The question that is open is about a repair, not about an upgrade.
    asks_repair: Cell<bool>,
    /// The card of a thing may appear.
    shows_card: Cell<bool>,
    /// Nothing is lit for the thing under the cursor.
    is_dark: Cell<bool>,
}

const RED: u32 = rgba(255, 100, 100, 255);
const PLAIN: u32 = rgba(255, 255, 255, 255);
/// No price
const NO_PRICE: u32 = u32::MAX;

impl Parts {
    unsafe fn build(menu: &Rc<Menu>, layout: &Layout) -> Parts {
        let (window, shelves) = (menu.window, &menu.shelves);
        let still = |path: &CStr| Control::from(layout, path, Kind::Static, window);
        let text = |path: &CStr| Control::from(layout, path, Kind::Text, window);

        let left_back = still(c"left_background");
        let me: Weak<Menu> = Rc::downgrade(menu);
        let upgrades = upgrade_page::Page::new(me.clone(), window);
        let cards = [c"actor_ch_info", c"partner_ch_info"].map(|path| person_card::Card::new(window, layout, path));
        let line = |path, price, weight| {
            let back = still(path);
            [back, Control::from(layout, price, Kind::Text, back), Control::from(layout, weight, Kind::Text, back)]
        };
        let offered_line = line(c"right_delimiter", c"right_delimiter:trade_price", c"right_delimiter:trade_weight_max");
        let wanted_line = line(c"left_delimiter", c"left_delimiter:trade_price", c"left_delimiter:trade_weight_max");
        let load = [still(c"actor_weight_caption"), text(c"actor_weight"), text(c"actor_weight_max")];
        load[0].fit_width();
        let partner_load = [still(c"partner_weight_caption"), text(c"partner_weight")];
        partner_load[0].fit_width();
        let partner_load_end = partner_load[1].pos().x;

        // several of the same in a row
        let first = |path: &CStr| {
            let c = still(path);
            c.show(false);
            c
        };
        let row = |first: Control, path: &CStr, count: usize, gap: f32, is_hidden: bool| {
            let mut at = first.pos();
            let gap = layout.element(path).float(c"dx", gap);
            let mut all = vec![first];
            for _ in 1..count {
                at.x += gap;
                let c = still(path);
                c.place(at);
                if is_hidden {
                    c.show(false);
                }
                all.push(c);
            }
            all
        };
        let lights = [first(c"quick_slot_highlight"), first(c"artefact_slot_highlight")];
        let quick_lights = row(lights[0], c"quick_slot_highlight", QUICK_SLOTS, 24.0, true);
        let belt_lights = row(lights[1], c"artefact_slot_highlight", BELT_CELLS, 24.0, true);

        let shelf = |kind, path: &CStr| shelves.shelf(kind, window, layout, path);
        let bag = shelf(ShelfKind::Plain, c"dragdrop_bag");
        let belt = shelf(ShelfKind::Plain, c"dragdrop_belt");
        let trade_bag = shelf(ShelfKind::Plain, c"dragdrop_actor_trade_bag");
        let offered = shelf(ShelfKind::Plain, c"dragdrop_actor_trade");
        let partner_bag = shelf(ShelfKind::Plain, c"dragdrop_partner_bag");
        let wanted = shelf(ShelfKind::Plain, c"dragdrop_partner_trade");
        let body = shelf(ShelfKind::Plain, c"dragdrop_deadbody_bag");
        let quick = shelf(ShelfKind::Quick, c"dragdrop_quick_slots");
        let trash = shelf(ShelfKind::Trash, c"dragdrop_trash");
        let lists = Lists { belt, bag, trade_bag, offered, partner_bag, wanted, body, quick, trash };

        let belt_covers = row(still(c"belt_list_over"), c"belt_list_over", BELT_CELLS, 10.0, false);
        let helmet_cover = first(c"helmet_over");
        let backpack_cover = first(c"backpack_over");
        let money = text(c"actor_money_static");
        let partner_money = text(c"partner_money_static");
        let keys = KEYS.map(|(path, _)| text(path));
        let button = |path| Control::from(layout, path, Kind::Button, window);
        let buttons = Buttons {
            buy: button(c"trade_buy_button"),
            sell: button(c"trade_sell_button"),
            take_all: button(c"takeall_button"),
            put_all: button(c"putall_button"),
            exit: button(c"exit_button"),
        };

        let mut slots = vec![Slot::default()];
        for element in layout.all_in(layout.element(c"inventory_slot_wnd"), c"slot") {
            slots.push(layout.within(element, || {
                if !layout.has(c"slot_dragdrop") {
                    return Slot::default();
                }
                Slot {
                    shelf: Some(shelf(ShelfKind::Plain, c"slot_dragdrop")),
                    light: Some(first(c"slot_highlight")),
                    condition: Control::if_there(layout, c"slot_progress", Kind::Bar, window),
                }
            }));
        }

        let state = player_state::Page::new(window, layout, c"actor_state_info");
        layout.within(layout.element(c"action_sounds"), || {
            for (sound, name) in SOUNDS {
                menu.sounds.borrow_mut()[sound as usize] = layout.words(name).map(|file| Sound::new(file));
            }
        });
        let has_upgrades = upgrades.has_upgrades();
        let item_card = ItemCard::new(c"actor_menu_item.xml", has_upgrades);
        let upgrade_card = has_upgrades.then(|| UpgradeCard::new(window, c"actor_menu_item.xml"));
        let answered = move |is_yes| {
            if let Some(menu) = me.upgrade() {
                // SAFETY: only the open question calls it, on this thread.
                unsafe { menu.answer(is_yes) }
            }
        };
        let question = Asking::window(c"message_box_yes_no", Some(Box::new(answered)));
        let note = Asking::window(c"message_box_ok", None);
        for asking in [&question, &note] {
            Asking::say(asking.0, c"");
        }
        let popup = Control::alone(Kind::PopUp);
        {
            let own = popup.own::<PopUp>();
            own.init(popup, Vec2::ZERO, Vec2::new(300.0, 300.0));
            own.hide(popup);
        }
        popup.set_name(c"property_box");
        window.attach(popup);
        popup.set_target(window);

        let count = Settings(c"button_sort_settings").whole(c"button_amount");
        let tabs = (1..=count)
            .map(|i| {
                let name = joined(&[b"button_sort_tab_", i.to_string().as_bytes()], 32);
                let button = Control::from(layout, &name, Kind::Button, window);
                button.set_target(window);
                let groups = said(Settings(&name).text(c"kinds").as_ptr());
                Tab { button, groups }
            })
            .collect();
        for c in [buttons.buy, buttons.sell, buttons.take_all, buttons.put_all, buttons.exit] {
            c.set_target(window);
        }
        upgrades.repair_button().set_target(window);

        Parts {
            left_back,
            upgrades,
            cards,
            offered_line,
            wanted_line,
            load,
            partner_load,
            partner_load_end,
            quick_lights,
            belt_lights,
            lists,
            belt_covers,
            helmet_cover,
            backpack_cover,
            money,
            partner_money,
            keys,
            buttons,
            slots,
            state,
            tabs,
            popup,
            item_card,
            upgrade_card,
            question,
            note,
        }
    }

    fn slot(&self, slot: u32) -> Option<&Slot> {
        self.slots.get(slot as usize)
    }
    /// The slots that the layout file lists, by their numbers
    fn all_slots(&self) -> impl Iterator<Item = (u32, &Slot)> {
        (0..).zip(&self.slots).skip(1)
    }
    /// The tab that is open is the one that cannot be pressed.
    unsafe fn tab(&self) -> usize {
        self.tabs.iter().position(|tab| !tab.button.face().is_enabled()).unwrap_or(0)
    }
    unsafe fn shows_all(&self) -> bool {
        self.tabs.get(self.tab()).is_none_or(|tab| is_all(tab))
    }
    unsafe fn open_tab(&self, tab: usize) {
        self.tabs.iter().for_each(|tab| tab.button.enable(true));
        self.tabs[tab].button.enable(false);
    }
}

fn is_all(tab: &Tab) -> bool {
    tab.groups == c"s_all"
}

/// Texts that end before others: moves the first so that it ends before the second.
unsafe fn before(c: Control, end: f32) {
    let at = c.pos();
    c.place(Vec2::new(end - c.size().x - 5.0, at.y));
}

unsafe fn rubles(money: u32) -> std::ffi::CString {
    joined(&[format!("{} RU", money as i32).as_bytes()], 64)
}

// ---- asking the game ----

impl Menu {
    fn parts(&self) -> &Parts {
        self.parts.get().expect("the menu is built before it is used")
    }
    unsafe fn about(&self, thing: Thing) -> Facts {
        things::facts(thing)
    }
    unsafe fn person(&self, person: Person) -> About {
        things::about(person)
    }
    unsafe fn me(&self) -> About {
        self.person(self.player.get())
    }
    unsafe fn things(&self, of: Person, which: Which) -> Vec<Thing> {
        things::things(of, which)
    }
    /// The largest first
    unsafe fn sorted(&self, things: Vec<Thing>) -> Vec<Thing> {
        let room = |(place, &thing): (usize, &Thing)| {
            let f = self.about(thing);
            Room { width: f.width, height: f.height, section: f.section_key, id: f.id.into(), place: place as u32 }
        };
        let mut rooms: Vec<Room> = things.iter().enumerate().map(room).collect();
        sort(&mut rooms);
        rooms.iter().map(|r| things[r.place as usize]).collect()
    }
    /// Those of the partner, or of the box
    unsafe fn found(&self) -> Vec<Thing> {
        if !self.partner.get().is_null() {
            return self.things(self.partner.get(), Which::Found);
        }
        things::chest_things(self.chest.get())
    }
    unsafe fn order(&self, deed: Deed, thing: Thing, slot: u32) {
        things::order(deed, thing, self.player.get(), slot);
        match deed {
            Deed::ToSlot => self.sound(Noise::ToSlot),
            Deed::ToBelt => self.sound(Noise::ToBelt),
            Deed::ToBag => self.sound(Noise::ToBag),
            Deed::Throw => self.sound(Noise::Throw),
            Deed::Eat | Deed::Activate => {}
        }
    }
    unsafe fn sound(&self, noise: Noise) {
        if let Some(sound) = self.sounds.borrow()[noise as usize].as_ref().filter(|sound| sound.exists()) {
            sound.play_by(null_mut(), TWO_D);
        }
    }

    fn current(&self) -> Option<Rc<Icon>> {
        self.current.borrow().upgrade()
    }
    fn thing(&self) -> Option<Thing> {
        self.current().map(|icon| icon.thing()).filter(|thing| !thing.is_null())
    }
    fn is_trading(&self) -> bool {
        self.mode.get() == Mode::Trade && !self.partner.get().is_null()
    }

    // ---- shelves ----

    /// `GetListByType`: in this mode
    fn list(&self, place: Place) -> Option<&Rc<Shelf>> {
        let l = &self.parts().lists;
        Some(match place {
            Place::Bag if self.mode.get() == Mode::Trade => &l.trade_bag,
            Place::Bag => &l.bag,
            Place::Belt => &l.belt,
            Place::Offered => &l.offered,
            Place::PartnerBag => &l.partner_bag,
            Place::Wanted => &l.wanted,
            Place::Body => &l.body,
            Place::Quick => &l.quick,
            Place::Trash => &l.trash,
            Place::None | Place::Slot => return None,
        })
    }
    fn bag(&self) -> &Rc<Shelf> {
        self.list(Place::Bag).expect("there is always a bag")
    }
    /// `GetSlotList`: a slot without a shelf of its own is seen in the bag.
    fn slot_shelf(&self, slot: u32) -> Option<&Rc<Shelf>> {
        if slot == slot::NONE {
            return None;
        }
        self.parts().slot(slot).and_then(|s| s.shelf.as_ref()).or_else(|| Some(self.bag()))
    }
    /// `GetListType`
    fn place_of(&self, shelf: &Shelf) -> Place {
        let parts = self.parts();
        let l = &parts.lists;
        let is = |other: &Rc<Shelf>| core::ptr::eq(&**other, shelf);
        if parts.slots.iter().any(|s| s.shelf.as_ref().is_some_and(is)) {
            return Place::Slot;
        }
        let places = [
            (&l.bag, Place::Bag),
            (&l.belt, Place::Belt),
            (&l.trade_bag, Place::Bag),
            (&l.offered, Place::Offered),
            (&l.partner_bag, Place::PartnerBag),
            (&l.wanted, Place::Wanted),
            (&l.body, Place::Body),
            (&l.quick, Place::Quick),
            (&l.trash, Place::Trash),
        ];
        places.into_iter().find(|(l, _)| is(l)).expect("a shelf of the menu").1
    }

    /// How often a thing is in a list that is sorted like this
    unsafe fn times(&self, thing: Thing, tab: usize) -> u32 {
        let Some(tab) = self.parts().tabs.get(tab) else { return 1 };
        let group = self.about(thing).group;
        times_shown(tab.groups.to_bytes(), (!group.is_null()).then(|| said(group).to_bytes()))
    }
    unsafe fn times_now(&self, thing: Thing) -> u32 {
        self.times(thing, self.parts().tab())
    }

    unsafe fn put_new(&self, shelf: &Shelf, thing: Thing) -> Rc<Icon> {
        let icon = self.shelves.icon(thing);
        shelf.add(&icon, false);
        icon
    }
    /// One of the player's. In a trade it is red if the partner does not want it.
    unsafe fn put_own(&self, shelf: &Shelf, thing: Thing) {
        let icon = self.put_new(shelf, thing);
        if self.is_trading() {
            icon.tint(if self.is_taken(thing) { PLAIN } else { RED });
        }
    }

    unsafe fn clear_lists(&self) {
        let parts = self.parts();
        let l = &parts.lists;
        l.bag.clear(true);
        l.belt.clear(true);
        parts.slots.iter().filter_map(|s| s.shelf.as_ref()).for_each(|s| s.clear(true));
        for shelf in [&l.quick, &l.trade_bag, &l.offered, &l.partner_bag, &l.wanted, &l.body] {
            shelf.clear(true);
        }
    }

    // ---- filling them ----

    /// `InitInventoryContents`: all that the player has
    unsafe fn fill(&self, bag: &Shelf) {
        let (parts, player) = (self.parts(), self.player.get());
        self.clear_lists();
        self.hide_popup();
        self.choose(None);
        for (slot, s) in parts.all_slots() {
            if s.shelf.is_none() && (slot == slot::BOLT || slot == slot::PDA || things::is_fixed(player, slot)) {
                continue;
            }
            let thing = things::in_slot(player, slot);
            if let (false, Some(shelf)) = (thing.is_null(), self.slot_shelf(slot)) {
                self.put_own(shelf, thing);
            }
        }
        for thing in self.things(player, Which::Belt) {
            self.put_own(&parts.lists.belt, thing);
        }
        for thing in self.sorted(self.things(player, Which::Bag)) {
            self.put_own(bag, thing);
        }
        parts.tabs.iter().for_each(|tab| tab.button.enable(!is_all(tab)));
        parts.lists.quick.reload_quick(player);
    }

    /// `FilterActorBagList` and `FilterActorTradeBagList`: what a tab shows of the player's bag, but for what is `elsewhere`
    unsafe fn fill_bag(&self, bag: &Shelf, tab: usize, elsewhere: Option<&Shelf>) {
        bag.clear(true);
        for thing in self.sorted(self.things(self.player.get(), Which::Bag)) {
            if elsewhere.is_some_and(|shelf| find(shelf, thing).is_some()) {
                continue;
            }
            for _ in 0..self.times(thing, tab) {
                self.put_own(bag, thing);
            }
        }
    }
    /// What the partner sells, of a tab or everything
    unsafe fn fill_partner(&self, tab: Option<usize>) {
        let l = &self.parts().lists;
        l.partner_bag.clear(true);
        for thing in self.sorted(self.things(self.partner.get(), Which::ForSale)) {
            if find(&l.wanted, thing).is_some() {
                continue;
            }
            for _ in 0..tab.map_or(1, |tab| self.times(thing, tab)) {
                self.put_new(&l.partner_bag, thing);
            }
        }
        self.partner_frame.set(self.person(self.partner.get()).frame);
    }
    /// What is in the body or the box
    unsafe fn fill_body(&self, tab: Option<usize>) {
        if self.partner.get().is_null() {
            things::use_chest(self.chest.get(), true);
        } else {
            self.tell_partner();
        }
        let body = &self.parts().lists.body;
        for thing in self.sorted(self.found()) {
            for _ in 0..tab.map_or(1, |tab| self.times(thing, tab)) {
                self.put_new(body, thing);
            }
        }
    }

    /// `SelectInventoryTab`
    unsafe fn open_tab(&self, tab: usize) {
        let (parts, l) = (self.parts(), &self.parts().lists);
        parts.open_tab(tab);
        match self.mode.get() {
            Mode::Inventory | Mode::Upgrade => self.fill_bag(&l.bag, tab, None),
            Mode::Trade => {
                self.fill_bag(&l.trade_bag, tab, Some(&l.offered));
                self.fill_partner(Some(tab));
            }
            Mode::Search => {
                self.fill_bag(&l.bag, tab, None);
                l.body.clear(true);
                self.fill_body(Some(tab));
                self.tell_body();
            }
            Mode::Closed => {}
        }
    }

    // ---- who takes part ----

    unsafe fn set_player(&self, player: Person) {
        self.player.set(player);
        self.fill_card(0, player);
    }
    unsafe fn set_partner(&self, partner: Person) {
        self.partner.set(partner);
        self.fill_card(1, partner);
        if !partner.is_null() {
            self.chest.set(null_mut());
        }
    }
    unsafe fn set_chest(&self, chest: Chest) {
        self.chest.set(chest);
        if !chest.is_null() {
            things::use_chest(chest, true);
            self.set_partner(null_mut());
        }
    }
    unsafe fn fill_card(&self, card: usize, person: Person) {
        let card = &*self.parts().cards[card];
        if person.is_null() {
            card.clear();
        } else {
            card.set(self.person(person).id);
        }
    }

    // ---- modes ----

    unsafe fn set_mode(&self, mode: Mode) {
        self.choose(None);
        let old = self.mode.get();
        if mode != old {
            self.leave(old);
            self.show_map(false);
            self.mode.set(mode);
            self.enter(mode);
            self.tell_conditions();
            things::mode_changed(mode);
        }
        if !self.player.get().is_null() {
            self.tell_suit();
            self.tell_player();
        }
        for (c, (_, key)) in self.parts().keys.into_iter().zip(KEYS) {
            c.named_text(&joined(&[key_name(translated(key).to_bytes())], 32));
        }
        self.tell_conditions();
    }

    unsafe fn enter(&self, mode: Mode) {
        let parts = self.parts();
        let l = &parts.lists;
        match mode {
            Mode::Closed => {
                self.clear_lists();
                self.hide_popup();
                self.choose(None);
            }
            Mode::Inventory => {
                l.bag.window().show(true);
                l.belt.window().show(true);
                parts.slots.iter().filter_map(|s| s.shelf.as_ref()).for_each(|s| s.window().show(true));
                l.quick.window().show(true);
                l.trash.window().show(true);
                parts.offered_line[0].show(false);
                self.fill(&l.bag);
                self.show_map(true);
            }
            Mode::Trade => {
                l.bag.window().show(false);
                self.show_trade(true);
                l.quick.window().show(true);
                things::trade(self.partner.get(), true);
                self.fill(&l.trade_bag);
                self.fill_partner(None);
                self.tell_prices();
            }
            Mode::Upgrade => {
                parts.cards[1].show(true);
                parts.partner_money.show(false);
                parts.upgrades.window().show(true);
                l.quick.window().show(true);
                self.fill(&l.bag);
                things::trade(self.partner.get(), true);
            }
            Mode::Search => {
                self.show_search(true);
                let partner = self.partner.get();
                parts.cards[1].show(!partner.is_null());
                self.fill(&l.bag);
                self.fill_body(None);
                if !partner.is_null() {
                    let about = self.person(partner);
                    if !about.is_monster && !about.is_alive {
                        things::learn(self.player.get(), partner);
                    }
                }
                self.tell_body();
            }
        }
    }

    unsafe fn leave(&self, mode: Mode) {
        let parts = self.parts();
        let partner = self.partner.get();
        match mode {
            Mode::Closed => {}
            Mode::Inventory => parts.lists.trash.window().show(false),
            Mode::Trade => {
                if !partner.is_null() {
                    things::trade(partner, false);
                }
                parts.lists.bag.window().show(true);
                self.show_trade(false);
                talk_page::changed();
            }
            Mode::Upgrade => {
                parts.cards[1].show(false);
                parts.upgrades.window().show(false);
                parts.upgrades.hide_card();
                parts.upgrades.repair_button().enable(false);
                self.forget_upgraded();
                if !partner.is_null() {
                    things::trade(partner, false);
                }
                talk_page::changed();
            }
            Mode::Search => {
                self.show_search(false);
                parts.cards[1].show(false);
                if !self.chest.get().is_null() {
                    things::use_chest(self.chest.get(), false);
                }
            }
        }
    }
    unsafe fn show_trade(&self, shown: bool) {
        let parts = self.parts();
        let l = &parts.lists;
        parts.cards[1].show(shown);
        parts.partner_money.show(shown);
        for shelf in [&l.trade_bag, &l.offered, &l.partner_bag, &l.wanted] {
            shelf.window().show(shown);
        }
        let [caption, weight] = parts.partner_load;
        for c in [parts.offered_line[0], parts.wanted_line[0], parts.left_back, caption, weight, parts.buttons.buy, parts.buttons.sell] {
            c.show(shown);
        }
    }
    unsafe fn show_search(&self, shown: bool) {
        let parts = self.parts();
        parts.lists.body.window().show(shown);
        let [caption, weight] = parts.partner_load;
        for c in [parts.left_back, caption, weight, parts.buttons.take_all, parts.buttons.put_all] {
            c.show(shown);
        }
    }

    unsafe fn update(&self) {
        self.show_state();
        match self.mode.get() {
            Mode::Closed | Mode::Search => {}
            Mode::Inventory => self.display().own::<Display>().map().update(),
            Mode::Trade => {
                if self.person(self.partner.get()).frame != self.partner_frame.get() {
                    self.fill_partner(None);
                }
                self.check_distance();
            }
            Mode::Upgrade => self.check_distance(),
        }
    }
    unsafe fn check_distance(&self) {
        let (at, does_not_mind) = if self.partner.get().is_null() {
            (self.chest_facts().1, false)
        } else {
            let about = self.person(self.partner.get());
            (about.at, about.does_not_mind)
        };
        if is_too_far(self.me().at, at) && !does_not_mind {
            self.close();
        }
    }
    unsafe fn chest_facts(&self) -> (u16, [f32; 3], bool) {
        things::chest(self.chest.get())
    }

    // ---- what it says ----

    /// `UpdateItemsPlace`: after something has moved
    unsafe fn tell_all(&self) {
        match self.mode.get() {
            Mode::Closed | Mode::Inventory => {}
            Mode::Trade => self.tell_prices(),
            Mode::Upgrade => self.choose_upgraded(),
            Mode::Search => self.tell_body(),
        }
        if !self.player.get().is_null() {
            self.tell_suit();
            self.tell_player();
        }
    }
    unsafe fn tell_all_and_conditions(&self) {
        self.tell_conditions();
        self.tell_all();
    }

    /// `UpdateOutfit`: the belt has as many cells as the suit allows.
    unsafe fn tell_suit(&self) {
        let parts = self.parts();
        parts.belt_covers.iter().for_each(|c| c.face().set_shown(true));
        let me = self.me();
        parts.helmet_cover.show(me.has_suit && !me.allows_helmet);
        parts.backpack_cover.show(me.has_suit && !me.allows_backpack);
        if !me.has_suit {
            self.empty_belt();
            return;
        }
        parts.lists.belt.set_size(me.belt_width as i32, 1);
        parts.belt_covers.iter().take(me.belt_width as usize).for_each(|c| c.face().set_shown(false));
    }
    unsafe fn empty_belt(&self) {
        let belt = &self.parts().lists.belt;
        while let Some(icon) = belt.first() {
            if !self.to_bag(&icon, false) {
                break;
            }
        }
        belt.clear(true);
    }

    /// `UpdateActor`: money and load
    unsafe fn tell_player(&self) {
        let parts = self.parts();
        let player = self.player.get();
        parts.money.text(&rubles(self.me().money));
        things::count_ammo(player);
        let load = things::load(player);
        let kg = translated(c"st_kg").to_bytes();
        let [caption, now, most] = parts.load;
        now.text(&joined(&[format!("{:.1} ", load[0]).as_bytes(), kg], 128));
        most.text(&joined(&[format!("(max {:.1} ", load[1]).as_bytes(), kg, b")"], 128));
        for c in [now, most, caption] {
            c.fit_width();
        }
        before(now, most.pos().x);
        caption.place(Vec2::new(now.pos().x - caption.size().x - 5.0, now.pos().y));
    }

    /// `UpdatePartnerBag`: the same of the partner
    unsafe fn tell_partner(&self) {
        let parts = self.parts();
        let about = self.person(self.partner.get());
        if about.is_monster {
            parts.partner_load[1].text(c"");
        } else if about.is_rich {
            parts.partner_money.text(c"--- RU");
        } else {
            parts.partner_money.text(&rubles(about.money));
        }
        self.tell_partner_load(self.weight(&parts.lists.partner_bag));
    }
    unsafe fn tell_partner_load(&self, sum: f32) {
        let parts = self.parts();
        let [caption, now] = parts.partner_load;
        now.text(&joined(&[format!("{sum:.1} ").as_bytes(), translated(c"st_kg").to_bytes()], 64));
        now.fit_width();
        before(now, parts.partner_load_end);
        caption.place(Vec2::new(now.pos().x - caption.size().x - 5.0, now.pos().y));
    }
    /// `UpdateDeadBodyBag`: everything there, also what the tab does not show
    unsafe fn tell_body(&self) {
        let parts = self.parts();
        self.tell_partner_load(if parts.shows_all() {
            self.weight(&parts.lists.body)
        } else {
            self.found().into_iter().fold(0.0, |sum, thing| sum + things::weight(thing))
        });
    }

    /// `UpdatePrices`
    unsafe fn tell_prices(&self) {
        let parts = self.parts();
        self.tell_player();
        self.tell_partner();
        let sides = [(parts.offered_line, &parts.lists.offered, true), (parts.wanted_line, &parts.lists.wanted, false)];
        let prices = sides.map(|(_, shelf, buys)| self.price(shelf, buys));
        for ((line, ..), price) in sides.into_iter().zip(prices) {
            line[1].text(&rubles(price));
            line[1].fit_width();
        }
        let kg = translated(c"st_kg").to_bytes();
        for (line, shelf, _) in sides {
            line[2].text(&joined(&[format!("({:.1} ", self.weight(shelf)).as_bytes(), kg, b")"], 64));
        }
        for (line, ..) in sides {
            before(line[1], line[2].pos().x);
        }
    }

    /// `UpdateConditionProgressBars`
    unsafe fn tell_conditions(&self) {
        let parts = self.parts();
        for (slot, s) in parts.all_slots() {
            let Some(bar) = s.condition else { continue };
            let thing = things::in_slot(self.player.get(), slot);
            bar.bar(if thing.is_null() { 0.0 } else { condition_bar(self.about(thing).condition) });
        }
        for icon in parts.lists.bag.icons() {
            if !icon.thing().is_null() {
                icon.mark_equipped(self.about(icon.thing()).is_worn);
            }
        }
    }

    // ---- the thing that it is about ----

    /// `SetCurrentItem`
    unsafe fn choose(&self, icon: Option<&Rc<Icon>>) {
        self.asks_repair.set(false);
        *self.current.borrow_mut() = icon.map_or_else(Weak::new, Rc::downgrade);
        if icon.is_none() {
            self.no_card();
        }
        self.close_popup();
        if self.mode.get() == Mode::Upgrade {
            self.choose_upgraded();
        }
    }

    unsafe fn no_card(&self) {
        self.parts().item_card.forget();
    }
    /// `InfoCurItem`: the card about the thing of an icon, next to what is worn instead
    unsafe fn card(&self, icon: &Icon) {
        let thing = icon.thing();
        if thing.is_null() {
            return self.no_card();
        }
        let facts = self.about(thing);
        let other = if facts.slot == 0 { null_mut() } else { things::in_slot(self.player.get(), facts.slot.into()) };
        let (mut price, mut tip) = (None, Tip::None);
        if self.mode.get() == Mode::Trade {
            let is_mine = things::owner_of(thing) == self.player.get();
            price = Some(self.price_of(thing, is_mine)).filter(|price| *price != NO_PRICE);
            tip = trade_tip(&self.offer(&facts), is_mine);
            if tip != Tip::None {
                price = None;
            }
        }
        let tip = match tip {
            Tip::None => None,
            Tip::NotWanted => Some(c"st_no_trade_tip_1"),
            Tip::TooBad => Some(c"st_no_trade_tip_2"),
        };
        let mut weight = things::weight(thing);
        if weight == 0.0 && facts.kinds & kind::AMMO != 0 {
            // A box that stands for others weighs nothing itself.
            weight = things::plain_weight(thing);
            for other in icon.stacked() {
                weight += things::plain_weight(other.thing());
            }
        }
        let (card, left) = (&self.parts().item_card, self.window.pos().x);
        card.show(thing, other, weight, price, tip);
        card.window().place_at_cursor(&Rect::new(0.0, 0.0, 1024.0 - left, 768.0), 10.0, left);
    }
    unsafe fn offer(&self, facts: &Facts) -> Offer {
        let trader = &*things::trader(self.partner.get());
        let is_wanted = trader.trades(all_there(), BUYS, CStr::from_ptr(facts.section));
        let lowest = trader.trader.least_condition;
        Offer { can_be_sold: facts.can_be_sold, is_wanted, wears_out: facts.uses == 0, condition: facts.condition, lowest }
    }

    /// `SetupUpgradeItem`: what is chosen gets upgraded. Nothing is chosen: the last one stays marked no more.
    unsafe fn choose_upgraded(&self) {
        let last = self.upgraded.borrow().upgrade();
        if let Some(last) = last {
            last.mark_upgraded(false);
        }
        let current = self.current();
        if let Some(icon) = &current {
            icon.mark_upgraded(true);
            *self.upgraded.borrow_mut() = Rc::downgrade(icon);
        }
        let thing = self.thing().unwrap_or(null_mut());
        let can_upgrade = !thing.is_null() && things::can_upgrade(self.partner.get(), thing);
        self.parts().upgrades.show_item(thing, can_upgrade);
        if let Some(card) = &self.parts().upgrade_card {
            card.hide();
        }
    }
    fn forget_upgraded(&self) {
        if let Some(last) = self.upgraded.take().upgrade() {
            last.mark_upgraded(false);
        }
    }
    fn upgraded_thing(&self) -> Option<Thing> {
        self.upgraded.borrow().upgrade().map(|icon| icon.thing()).filter(|thing| !thing.is_null())
    }
    /// `SeparateUpgradeItem`: it differs from those in its stack now, and may have another size.
    unsafe fn separate_upgraded(&self) {
        let Some(icon) = self.upgraded.borrow().upgrade() else { return };
        let (Some(shelf), false) = (icon.shelf(), icon.thing().is_null()) else { return };
        self.forget_upgraded();
        *self.current.borrow_mut() = Weak::new();
        let Some(one) = shelf.take(&icon, false) else { return };
        let thing = one.thing();
        self.shelves.discard(&one);
        let new = self.put_new(&shelf, thing);
        let holder = shelf.icons().into_iter().find(|i| Rc::ptr_eq(i, &new) || i.stacked().iter().any(|s| Rc::ptr_eq(s, &new)));
        if let Some(holder) = holder {
            self.choose(Some(&holder));
            self.card(&holder);
        }
    }

    // ---- repairs ----

    unsafe fn can_repair(&self, thing: Thing) -> bool {
        let facts = self.about(thing);
        let is_as_new = facts.condition > 0.99;
        let wears_out = facts.kinds & kind::EDIBLE == 0 || things::is_repaired_always(thing);
        !is_as_new && wears_out && things::can_repair(self.partner.get(), thing)
    }
    /// `TryRepairItem`: asks for it, or says why not.
    unsafe fn offer_repair(&self) {
        let Some(thing) = self.upgraded_thing() else { return };
        let can_repair = self.can_repair(thing);
        let can_afford = things::can_afford(thing);
        if !can_repair {
            return;
        }
        if can_afford {
            self.asks_repair.set(true);
        }
        let question = things::repair_question(self.partner.get(), thing, true);
        if can_afford {
            self.ask(&question);
        } else {
            self.say(&question);
        }
    }
    unsafe fn repair(&self) {
        let Some(thing) = self.thing() else { return };
        things::repair(thing);
        self.tell_conditions();
        self.separate_upgraded();
        if let Some(icon) = self.current() {
            icon.show_condition();
        }
    }
    /// The answer to the question that is open
    unsafe fn answer(&self, is_yes: bool) {
        if self.mode.get() == Mode::Upgrade {
            let is_repair = self.asks_repair.replace(false);
            match (is_yes, is_repair) {
                (true, true) => self.repair(),
                (true, false) => self.parts().upgrades.install(),
                _ => {}
            }
        }
        self.tell_all();
    }

    // ---- lights ----

    /// Where something is lit for the thing under the cursor
    fn lit_places(&self) -> &'static [Place] {
        match self.mode.get() {
            Mode::Trade => &[Place::Bag, Place::Offered, Place::PartnerBag, Place::Wanted],
            Mode::Search => &[Place::Bag, Place::Body],
            _ => &[Place::Bag],
        }
    }
    unsafe fn darken(&self) {
        let parts = self.parts();
        let slots = parts.slots.iter().filter_map(|s| s.light.as_ref());
        slots.chain(&parts.quick_lights).chain(&parts.belt_lights).for_each(|c| c.show(false));
        parts.lists.bag.darken();
        self.lit_places().iter().filter_map(|&place| self.list(place)).for_each(|shelf| shelf.darken());
        self.is_dark.set(true);
    }
    /// `set_highlight_item`
    unsafe fn light(&self, icon: &Icon) {
        let thing = icon.thing();
        if thing.is_null() {
            return;
        }
        let facts = self.about(thing);
        if self.shelves.dragged().is_none() {
            self.light_slots(icon, &facts);
        }
        self.is_dark.set(false);
        for shelf in self.lit_places().iter().filter_map(|&place| self.list(place)) {
            self.light_fitting(thing, &facts, shelf);
        }
    }
    /// `highlight_item_slot`: where it could go
    unsafe fn light_slots(&self, icon: &Icon, facts: &Facts) {
        let parts = self.parts();
        let light = |slot: u32| match parts.slot(slot).and_then(|s| s.light) {
            Some(light) => {
                light.show(true);
                true
            }
            None => false,
        };
        let slot = u32::from(facts.slot);
        match slot {
            slot::SECOND | slot::THIRD => {
                if slot == slot::SECOND {
                    light(slot::KNIFE);
                }
                light(slot::SECOND);
                light(slot::THIRD);
                return;
            }
            slot::HELMET if !self.me().allows_helmet => return,
            slot::BACKPACK if !self.me().allows_backpack => return,
            _ => {}
        }
        if light(slot) {
            return;
        }
        let is_in = |place| icon.shelf().is_some_and(|shelf| self.place_of(&shelf) == place);
        if facts.kinds & kind::EDIBLE != 0 {
            if !is_in(Place::Quick) {
                parts.quick_lights.iter().for_each(|c| c.show(true));
            }
        } else if facts.kinds & kind::ARTEFACT != 0 && !is_in(Place::Belt) {
            let cells = parts.lists.belt.columns().max(0) as usize;
            parts.belt_lights.iter().take(cells).for_each(|c| c.show(true));
        }
    }
    /// `highlight_armament`: what goes with it
    unsafe fn light_fitting(&self, thing: Thing, facts: &Facts, shelf: &Shelf) {
        shelf.darken();
        let is_addon = |kinds: u32| kinds & (kind::SCOPE | kind::SILENCER | kind::LAUNCHER) != 0;
        let is_armed = facts.kinds & kind::WEAPON != 0 && things::needs_ammo(thing);
        let is_ammo = facts.kinds & kind::AMMO != 0;
        if !is_armed && !is_ammo && !is_addon(facts.kinds) {
            return;
        }
        for icon in shelf.icons() {
            let other = icon.thing();
            let kinds = self.about(other).kinds;
            let goes_with_weapon = || {
                if kinds & kind::AMMO != 0 {
                    things::fits_into(other, thing)
                } else {
                    is_addon(kinds) && things::can_attach(thing, other)
                }
            };
            let fits = is_armed && goes_with_weapon()
                || kinds & kind::WEAPON != 0
                    && (is_ammo && things::fits_into(thing, other) || is_addon(facts.kinds) && things::can_attach(other, thing));
            if fits {
                icon.light();
            }
        }
    }

    // ---- moving things ----

    /// `ToSlot`
    unsafe fn to_slot(&self, icon: &Rc<Icon>, by_force: bool, slot: u32) -> bool {
        let player = self.player.get();
        let thing = icon.thing();
        let facts = self.about(thing);
        let me = self.me();
        let is_own = facts.owner == me.id;
        if slot == slot::HELMET && !me.allows_helmet || slot == slot::BACKPACK && !me.allows_backpack {
            return false;
        }
        let fits = |slot| things::fits_slot(player, slot);
        if fits(slot) {
            return self.into_free_slot(icon, &facts, is_own, slot);
        }

        // something is in the way
        if !by_force || slot == slot::NONE || things::is_fixed(player, slot) && slot != slot::DETECTOR {
            return false;
        }
        let base = u32::from(facts.slot);
        match slot {
            slot::SECOND if fits(slot::THIRD) && base != slot::KNIFE => return self.to_slot(icon, by_force, slot::THIRD),
            slot::SECOND if fits(slot::KNIFE) && base != slot::THIRD => return self.to_slot(icon, by_force, slot::KNIFE),
            slot::THIRD if fits(slot::SECOND) => return self.to_slot(icon, by_force, slot::SECOND),
            _ => {}
        }
        let Some(busy) = self.shelves.over().or_else(|| self.slot_shelf(slot).cloned()) else { return false };
        let worn = things::in_slot(player, slot);
        if Rc::ptr_eq(&busy, self.bag()) {
            // The bag stands for the slot, so what is worn has to be looked for.
            let is_gone = match busy.icons().into_iter().find(|i| i.thing() == worn) {
                Some(icon) => self.to_bag(&icon, false),
                None => true,
            };
            return is_gone && self.to_slot(icon, false, slot);
        }
        let Some(first) = busy.first().filter(|first| first.thing() == worn) else { return false };
        if !self.to_bag(&first, false) {
            return false;
        }
        let is_there = self.to_slot(icon, false, slot);
        if is_there && is_own && slot == slot::DETECTOR {
            things::toggle_device(thing);
        }
        is_there
    }

    unsafe fn into_free_slot(&self, icon: &Rc<Icon>, facts: &Facts, is_own: bool, slot: u32) -> bool {
        let thing = icon.thing();
        let Some(to) = self.slot_shelf(slot) else { return true };
        let from = icon.shelf();
        if slot == slot::OUTFIT {
            for (does_not_go, other) in [(!facts.allows_helmet, slot::HELMET), (!facts.allows_backpack, slot::BACKPACK)] {
                let is_suit = facts.kinds & kind::OUTFIT != 0;
                if let Some(shelf) = self.slot_shelf(other).filter(|s| is_suit && does_not_go && s.count() == 1) {
                    if let Some(first) = shelf.first() {
                        self.to_bag(&first, false);
                    }
                }
            }
        }
        if is_own {
            things::to_slot(self.player.get(), thing, slot);
        }
        let Some(one) = taken_for(icon, to) else { return false };
        while let Some(other) = one.take_one() {
            if let Some(from) = &from {
                from.add(&other, false);
            }
        }
        if !to.has_room_for(&one) {
            return self.to_slot(&one, true, slot);
        }
        to.add(&one, false);
        self.order(Deed::ToSlot, thing, slot);
        self.order(Deed::Activate, null_mut(), slot);
        if slot == slot::OUTFIT {
            self.empty_belt();
        }
        true
    }

    /// Where it goes: to the shelf under the cursor, or the one for this
    fn target(&self, place: Place, at_cursor: bool) -> Option<Rc<Shelf>> {
        if at_cursor {
            self.shelves.over()
        } else {
            self.list(place).cloned()
        }
    }

    /// `ToBag`
    unsafe fn to_bag(&self, icon: &Rc<Icon>, at_cursor: bool) -> bool {
        let player = self.player.get();
        let thing = icon.thing();
        let is_own = self.about(thing).owner == self.me().id;
        let is_there = things::is_in_bag(player, thing);
        let Some(to) = self.target(Place::Bag, at_cursor) else { return false };
        let from = icon.shelf();
        let is_elsewhere = from.as_ref().is_none_or(|from| !Rc::ptr_eq(from, &to));
        if !things::fits_bag(player, thing) && !(is_there && is_elsewhere) {
            return false;
        }
        if !is_there && is_own {
            things::to_bag(player, thing);
        }
        let Some(one) = taken_for(icon, &to) else { return false };
        for _ in 0..self.times_now(one.thing()) {
            to.add(&one, at_cursor);
            if self.is_trading() {
                icon.tint(if self.is_taken(thing) { PLAIN } else { RED });
            }
        }
        if !is_there || !is_own {
            self.order(Deed::ToBag, thing, 0);
        }
        true
    }

    /// `ToBelt`
    unsafe fn to_belt(&self, icon: &Rc<Icon>, at_cursor: bool) -> bool {
        let player = self.player.get();
        let thing = icon.thing();
        let facts = self.about(thing);
        if things::fits_belt(player, thing) {
            let is_own = facts.owner == self.me().id;
            let Some(to) = self.target(Place::Belt, at_cursor) else { return false };
            if is_own {
                things::to_belt(player, thing);
            }
            if let Some(one) = taken_for(icon, &to) {
                to.add(&one, at_cursor);
            }
            if !is_own {
                self.order(Deed::ToBelt, thing, 0);
            }
            return true;
        }
        // something is in the way
        if !facts.is_for_belt || self.me().belt_width == 0 || !at_cursor {
            return false;
        }
        let Some(busy) = self.shelves.over().and_then(|over| over.pointed()) else { return false };
        self.to_bag(&busy, false) && self.to_belt(icon, at_cursor)
    }

    /// `ToActorTrade`
    unsafe fn to_offered(&self, icon: &Rc<Icon>, at_cursor: bool) -> bool {
        let thing = icon.thing();
        if !self.is_taken(thing) {
            return false;
        }
        let Some(from) = icon.shelf() else { return false };
        let place = self.place_of(&from);
        if place == Place::Quick {
            return false;
        }
        let Some(to) = self.target(Place::Offered, at_cursor) else { return false };
        if place != Place::Bag {
            things::to_bag(self.player.get(), thing);
        }
        if let Some(one) = taken_for(icon, &to) {
            to.add(&one, at_cursor);
        }
        if place != Place::Bag {
            self.order(Deed::ToBag, thing, 0);
        }
        true
    }
    /// `ToPartnerTrade`
    unsafe fn to_wanted(&self, icon: &Rc<Icon>, at_cursor: bool) -> bool {
        if !things::is_for_sale(icon.thing()) {
            return false;
        }
        self.over_to(icon, Place::Wanted, at_cursor);
        self.tell_prices();
        true
    }
    /// `ToPartnerTradeBag`
    unsafe fn to_partner_bag(&self, icon: &Rc<Icon>, at_cursor: bool) {
        let Some(to) = self.target(Place::PartnerBag, at_cursor) else { return };
        let Some(one) = taken_for(icon, &to) else { return };
        for _ in 0..self.times_now(one.thing()) {
            to.add(&one, at_cursor);
        }
    }
    /// `ToDeadBodyBag`
    unsafe fn to_body(&self, icon: &Rc<Icon>, at_cursor: bool) {
        let (id, can_be_given) = if self.partner.get().is_null() {
            let (id, _, can_be_given) = self.chest_facts();
            (id, can_be_given)
        } else {
            let about = self.person(self.partner.get());
            (about.id, about.can_be_given)
        };
        if !can_be_given || self.about(icon.thing()).is_quest {
            return;
        }
        if let Some(one) = self.over_to(icon, Place::Body, at_cursor) {
            things::pass_on(self.me().id, id, self.about(one.thing()).id);
        }
        self.tell_body();
    }
    unsafe fn over_to(&self, icon: &Rc<Icon>, place: Place, at_cursor: bool) -> Option<Rc<Icon>> {
        let to = self.target(place, at_cursor)?;
        let one = taken_for(icon, &to)?;
        to.add(&one, at_cursor);
        Some(one)
    }

    /// `TryUseItem`
    unsafe fn eat(&self, icon: &Rc<Icon>) -> bool {
        let thing = icon.thing();
        let facts = self.about(thing);
        if facts.kinds & (kind::EDIBLE | kind::MEDICINE | kind::BOTTLE) == 0 || !facts.is_useful {
            return false;
        }
        icon.show_condition();
        if facts.owner != self.me().id {
            if let Some(shelf) = icon.shelf() {
                shelf.take(icon, false);
            }
        }
        self.order(Deed::Eat, thing, 0);
        self.sound(Noise::Use);
        true
    }
    /// `TryActiveSlot`: a grenade is taken in hand.
    unsafe fn take_grenade(&self, thing: Thing, facts: &Facts) -> bool {
        if u32::from(facts.slot) != slot::GRENADE {
            return false;
        }
        let old = things::in_slot(self.player.get(), slot::GRENADE);
        if !old.is_null() && self.about(old).section_key != facts.section_key {
            self.order(Deed::ToBag, old, 0);
            self.order(Deed::ToSlot, thing, slot::GRENADE);
        }
        self.order(Deed::Activate, null_mut(), slot::GRENADE);
        true
    }
    /// `ToQuickSlot`: the slot under the cursor
    unsafe fn to_quick(&self, icon: &Rc<Icon>) {
        let quick = &self.parts().lists.quick;
        let thing = icon.thing();
        if self.about(thing).kinds & kind::QUICK == 0 {
            return;
        }
        let Some(slot) = quick.pointed_column() else { return };
        if quick.has_room_for(icon) {
            quick.add(&self.shelves.icon(thing), true);
            things::set_quick(slot as u32, (*things::it(thing)).section.c_str().unwrap_or_default());
        }
    }

    // ---- throwing away ----

    unsafe fn throw(&self, thing: Thing) {
        self.order(Deed::Throw, thing, 0);
    }
    unsafe fn throw_others(&self, icon: &Icon) {
        while let Some(one) = icon.take_one() {
            self.throw(one.thing());
        }
    }
    /// `DropAllCurrentItem`
    unsafe fn throw_all_of_current(&self) {
        if let (Some(icon), Some(thing)) = (self.current(), self.thing()) {
            if !self.about(thing).is_quest {
                self.throw_others(&icon);
                self.throw(icon.thing()); // no longer the same: each of the others left with the thing of the icon
            }
        }
        self.choose(None);
    }

    // ---- clicks ----

    /// `CanSetItemToList`: the slot that it takes if it is dropped on a shelf
    fn slot_of(&self, shelf: &Rc<Shelf>, base: u32) -> Option<u32> {
        if self.slot_shelf(base).is_some_and(|s| Rc::ptr_eq(s, shelf)) {
            return Some(base);
        }
        let others: &[u32] = match base {
            slot::SECOND => &[slot::THIRD, slot::KNIFE],
            slot::THIRD => &[slot::SECOND],
            _ => &[],
        };
        let is_of = |slot: &u32| self.parts().slot(*slot).and_then(|s| s.shelf.as_ref()).is_some_and(|s| Rc::ptr_eq(s, shelf));
        others.iter().copied().find(is_of)
    }

    /// `OnItemDrop`: false lets the shelf do what it does by itself.
    unsafe fn dropped(&self, icon: &Rc<Icon>) -> bool {
        self.no_card();
        let (Some(old), Some(new)) = (icon.shelf(), self.shelves.over()) else { return false };
        let (from, to) = (self.place_of(&old), self.place_of(&new));
        if !drop_rule(from, to) {
            return true;
        }
        let tell_script = || {
            let single = if new.count() == 1 { new.first() } else { None };
            let onto = single.or_else(|| old.pointed()).map_or(null_mut(), |i| i.thing());
            things::dropped_on(self.thing().unwrap_or(null_mut()), onto, from, to)
        };
        if Rc::ptr_eq(&old, &new) {
            tell_script();
            return false;
        }
        match to {
            Place::Trash => {
                let Some(thing) = self.thing() else { return true };
                if self.about(thing).is_quest {
                    return true;
                }
                if from == Place::Quick {
                    old.take(icon, false);
                    return true;
                }
                self.throw(thing);
                self.choose(None);
            }
            Place::Slot => {
                let base = self.thing().map_or(slot::NONE, |thing| self.about(thing).slot.into());
                if let Some(slot) = self.slot_of(&new, base) {
                    self.to_slot(icon, true, slot);
                }
            }
            Place::Bag => {
                self.to_bag(icon, true);
            }
            Place::Belt => {
                self.to_belt(icon, true);
            }
            Place::Offered => {
                self.to_offered(icon, true);
            }
            Place::Wanted if from != Place::PartnerBag => return false,
            Place::Wanted => {
                self.to_wanted(icon, true);
            }
            Place::PartnerBag if from != Place::Wanted => return false,
            Place::PartnerBag => self.to_partner_bag(icon, true),
            Place::Body => self.to_body(icon, true),
            Place::Quick => self.to_quick(icon),
            Place::None => {}
        }
        // a scope is put on the weapon that it was dropped on
        let onto = if new.count() == 1 { new.first().map(|i| i.thing()).filter(|t| !t.is_null()) } else { None };
        if let (Some(onto), Some(thing)) = (onto, self.thing()) {
            if things::can_attach(onto, thing) && Rc::ptr_eq(&old, &self.parts().lists.bag) {
                self.attach_to(onto);
            }
        }
        if !tell_script() {
            return false;
        }
        self.tell_all_and_conditions();
        true
    }
    unsafe fn attach_to(&self, onto: Thing) {
        self.sound(Noise::Attach);
        things::attach(onto, self.thing().unwrap_or(null_mut()));
        self.choose(None);
    }

    /// `OnItemDbClick`
    unsafe fn double_clicked(&self, icon: &Rc<Icon>) {
        self.choose(Some(icon));
        self.no_card();
        let Some(shelf) = icon.shelf() else { return };
        let mode = self.mode.get();
        match self.place_of(&shelf) {
            Place::Slot if mode == Mode::Search => self.to_body(icon, false),
            Place::Slot | Place::Belt | Place::Offered | Place::Body => {
                self.to_bag(icon, false);
            }
            Place::Bag if mode == Mode::Trade => {
                self.to_offered(icon, false);
            }
            Place::Bag if mode == Mode::Search => self.to_body(icon, false),
            Place::Bag => {
                if mode == Mode::Upgrade || !self.eat(icon) {
                    self.equip(icon);
                }
            }
            Place::PartnerBag => {
                self.to_wanted(icon, false);
            }
            Place::Wanted => self.to_partner_bag(icon, false),
            Place::Quick => self.to_quick(icon),
            Place::Trash | Place::None => {}
        }
        self.tell_all_and_conditions();
    }
    /// Puts it where it is worn, or off if it is there.
    unsafe fn equip(&self, icon: &Rc<Icon>) {
        let thing = icon.thing();
        let facts = self.about(thing);
        if self.take_grenade(thing, &facts) {
            return;
        }
        let (slot, player) = (u32::from(facts.slot), self.player.get());
        if !things::is_fixed(player, slot) && things::in_slot(player, slot) == thing {
            self.to_bag(icon, false);
        } else if !self.to_slot(icon, false, slot) && !self.to_belt(icon, false) {
            self.to_slot(icon, true, slot);
        }
    }

    unsafe fn focus_came(&self, icon: &Rc<Icon>) {
        self.no_card();
        self.shows_card.set(true);
        icon.select(true);
        self.light(icon);
        things::under_cursor(icon.thing(), true);
    }
    unsafe fn focus_lost(&self, icon: &Rc<Icon>) {
        icon.select(false);
        self.no_card();
        self.darken();
        things::under_cursor(icon.thing(), false);
    }
    /// `OnItemFocusedUpdate`: the card about it comes after a while.
    unsafe fn focused(&self, icon: &Rc<Icon>) {
        icon.select(true);
        if self.is_dark.get() {
            self.light(icon);
        }
        let since = icon.window().face().focus_time();
        let is_due = clock().now >= since.wrapping_add(self.parts().item_card.delay());
        let is_busy = self.shelves.dragged().is_some() || self.parts().popup.is_shown();
        if is_due && !is_busy && self.shows_card.get() {
            self.card(icon);
        }
    }

    /// What a window in the menu says. Returns if that was for the menu.
    unsafe fn heard(&self, from: Face) -> bool {
        let Some(parts) = self.parts.get() else { return false };
        let b = &parts.buttons;
        if let Some(tab) = parts.tabs.iter().position(|tab| tab.button.face() == from) {
            if from.is_enabled() {
                self.open_tab(tab);
            }
        } else if from == b.buy.face() {
            self.make_deal(false);
        } else if from == b.sell.face() {
            self.make_deal(true);
        } else if from == b.take_all.face() {
            self.take_all();
        } else if from == b.put_all.face() {
            self.put_all();
        } else if from == b.exit.face() {
            self.close();
        } else if from == parts.upgrades.repair_button().face() {
            self.offer_repair();
        } else {
            return false;
        }
        true
    }

    // ---- the menu of a thing ----

    unsafe fn close_popup(&self) {
        if self.parts().popup.is_shown() {
            self.hide_popup();
        }
    }
    /// `ActivatePropertiesBox`
    unsafe fn open_popup(&self) {
        self.close_popup();
        let (Some(icon), Some(thing)) = (self.current(), self.thing()) else { return };
        if self.mode.get() == Mode::Closed {
            return;
        }
        let (popup, own) = (self.parts().popup, self.parts().popup.own::<PopUp>());
        own.clear();
        if self.fill_popup(&icon, thing) {
            let (room, at) = (self.window.face().on_screen(), cursor());
            own.fit(popup);
            own.show(popup, &room, Vec2::new(at.x - room.x1, at.y - room.y1));
            self.sound(Noise::Popup);
        }
    }
    unsafe fn entry(&self, Entry(text, action): Entry) -> bool {
        self.add_entry(text, action as u32, null_mut());
        true
    }
    unsafe fn add_entry(&self, text: &CStr, action: u32, with: Thing) {
        self.parts().popup.own::<PopUp>().add(text, Numbers { data: with, tag: action });
    }
    unsafe fn hide_popup(&self) {
        let popup = self.parts().popup;
        popup.own::<PopUp>().hide(popup);
    }
    unsafe fn fill_popup(&self, icon: &Icon, thing: Thing) -> bool {
        let facts = self.about(thing);
        match self.mode.get() {
            Mode::Inventory | Mode::Search => {
                let mut any = self.place_entries(thing, &facts);
                any |= self.weapon_entries(icon, thing, &facts);
                any |= self.addon_entries(thing, &facts);
                any |= self.use_entries(thing, &facts);
                if things::can_play(thing) {
                    any = self.entry(entry::PLAY);
                }
                if self.mode.get() == Mode::Inventory && !facts.is_quest {
                    any = self.entry(entry::THROW);
                    if icon.others() > 0 {
                        self.entry(entry::THROW_ALL);
                    }
                }
                any
            }
            Mode::Upgrade => {
                let is_worn_out = facts.kinds & (kind::OUTFIT | kind::WEAPON | kind::HELMET) != 0 && facts.condition < 0.99;
                is_worn_out && self.entry(entry::REPAIR)
            }
            Mode::Trade => self.bag().holds(icon) && !facts.is_quest && self.entry(entry::DONATE),
            Mode::Closed => false,
        }
    }
    /// `PropertiesBoxForSlots`
    unsafe fn place_entries(&self, thing: Thing, facts: &Facts) -> bool {
        let player = self.player.get();
        let is = |kinds| facts.kinds & kinds != 0;
        let slot = u32::from(facts.slot);
        let can_change = slot != slot::NONE && !things::is_fixed(player, slot);
        let mut any = false;
        if !is(kind::OUTFIT | kind::HELMET | kind::BACKPACK) && can_change && things::in_slot(player, slot) != thing {
            any = self.entry(entry::TO_SLOT);
        }
        if facts.is_for_belt && things::fits_belt(player, thing) {
            any = self.entry(entry::TO_BELT);
        }
        if facts.is_for_bag && things::fits_bag(player, thing) && (slot == slot::NONE || can_change) {
            return self.entry(match () {
                _ if is(kind::OUTFIT) => entry::UNDRESS_OUTFIT,
                _ if is(kind::HELMET) => entry::UNDRESS_HELMET,
                _ if is(kind::BACKPACK) => entry::UNEQUIP_BACKPACK,
                _ if self.mode.get() == Mode::Search => entry::TO_BAG,
                _ => entry::UNEQUIP,
            });
        }
        let me = self.me();
        if is(kind::OUTFIT) {
            any = self.entry(entry::DRESS_OUTFIT);
        }
        if is(kind::HELMET) && me.allows_helmet {
            any = self.entry(entry::DRESS_HELMET);
        }
        if is(kind::BACKPACK) && me.allows_backpack {
            any = self.entry(entry::EQUIP_BACKPACK);
        }
        any
    }
    /// `PropertiesBoxForWeapon`
    unsafe fn weapon_entries(&self, icon: &Icon, thing: Thing, facts: &Facts) -> bool {
        if facts.kinds & kind::WEAPON == 0 {
            return false;
        }
        let mut any = false;
        for (addon, entry) in [(kind::LAUNCHER, entry::DETACH_LAUNCHER), (kind::SCOPE, entry::DETACH_SCOPE), (kind::SILENCER, entry::DETACH_SILENCER)]
        {
            if things::has_addon(thing, addon) {
                any = self.entry(entry);
            }
        }
        if facts.kinds & kind::MAGAZINED != 0 {
            let is_loaded = |thing| things::has_rounds(thing);
            if is_loaded(thing) || icon.stacked().iter().any(|i| is_loaded(i.thing())) {
                any = self.entry(entry::UNLOAD);
            }
        }
        any
    }
    /// `PropertiesBoxForAddon`: the weapons that it can be put on
    unsafe fn addon_entries(&self, thing: Thing, facts: &Facts) -> bool {
        let Some(addon) = kind::ADDONS.into_iter().find(|addon| facts.kinds & addon != 0) else { return false };
        let text = match addon {
            kind::SCOPE => c"st_attach_scope_to_pistol",
            kind::SILENCER => c"st_attach_silencer_to_pistol",
            _ => c"st_attach_gl_to_rifle",
        };
        let mut any = false;
        for slot in [slot::SECOND, slot::THIRD] {
            let weapon = things::in_slot(self.player.get(), slot);
            if !weapon.is_null() && things::can_attach(weapon, thing) {
                let text = joined(&[translated(text).to_bytes(), b" ", said(self.about(weapon).name).to_bytes()], 4096);
                self.add_entry(&text, Action::Attach as u32, weapon);
                any = true;
            }
        }
        any
    }
    /// `PropertiesBoxForUsing`
    unsafe fn use_entries(&self, thing: Thing, facts: &Facts) -> bool {
        let text = things::use_text(thing);
        let mut any = text.is_some();
        if let Some(text) = text {
            self.add_entry(text, Action::Use as u32, null_mut());
        } else {
            let name = said(facts.section).to_bytes();
            let is = |kinds| facts.kinds & kinds != 0;
            let entry = match () {
                _ if is(kind::MEDICINE) => Some(entry::USE),
                _ if is(kind::BOTTLE) => Some(entry::DRINK),
                _ if !is(kind::EDIBLE) => None,
                _ if DRINKS.contains(&name) => Some(entry::DRINK),
                _ if FOOD.contains(&name) => Some(entry::EAT),
                _ => Some(entry::USE),
            };
            if let Some(entry) = entry {
                any = self.entry(entry);
            }
        }
        for script in 1..=10 {
            if let Some(text) = things::script_text(thing, script) {
                self.add_entry(&text, Action::Script as u32 + script - 1, null_mut());
                any = true;
            }
        }
        any
    }

    /// `ProcessPropertiesBoxClicked`. `script`: 1 to 10 for those of scripts, or 0
    unsafe fn popup_clicked(&self, action: u32, with: Thing) {
        let (Some(icon), Some(thing)) = (self.current(), self.thing()) else { return };
        if icon.shelf().is_none() {
            return;
        }
        let facts = self.about(thing);
        const SCRIPT: u32 = Action::Script as u32;
        let is = |a: Action| action == a as u32;
        if is(Action::ToSlot) {
            self.to_slot(&icon, true, facts.slot.into());
        } else if is(Action::ToBelt) {
            self.to_belt(&icon, false);
        } else if is(Action::ToBag) {
            self.to_bag(&icon, false);
        } else if is(Action::Donate) {
            self.donate(&icon);
        } else if is(Action::Use) || action >= SCRIPT && things::script_use(thing, action - SCRIPT + 1) {
            self.eat(&icon);
        } else if is(Action::Throw) {
            self.throw(thing);
        } else if is(Action::ThrowAll) {
            self.throw_all_of_current();
        } else if is(Action::Attach) {
            self.attach_to(with);
            if self.mode.get() == Mode::Search {
                self.remove(&self.parts().lists.body, thing);
            }
        } else if is(Action::DetachScope) {
            self.detach(&icon, &facts, kind::SCOPE);
        } else if is(Action::DetachSilencer) {
            self.detach(&icon, &facts, kind::SILENCER);
        } else if is(Action::DetachLauncher) {
            self.detach(&icon, &facts, kind::LAUNCHER);
        } else if is(Action::Unload) {
            if facts.kinds & kind::MAGAZINED != 0 {
                things::unload(thing);
                for other in icon.stacked() {
                    things::unload(other.thing());
                }
            }
        } else if is(Action::Repair) {
            self.offer_repair();
            return;
        } else if is(Action::Play) {
            things::play_it(thing);
        }
        self.tell_all();
        self.tell_conditions();
    }
    /// From all weapons of a stack
    unsafe fn detach(&self, icon: &Icon, facts: &Facts, addon: u32) {
        if facts.kinds & kind::WEAPON == 0 {
            return;
        }
        for thing in core::iter::once(icon.thing()).chain(icon.stacked().iter().map(|i| i.thing())) {
            self.sound(Noise::Detach);
            things::detach(thing, addon);
        }
    }

    // ---- things that come and go ----

    /// Deletes the icon of a thing. Returns if there was one.
    unsafe fn remove(&self, shelf: &Shelf, thing: Thing) -> bool {
        let Some(icon) = find(shelf, thing) else { return false };
        if let Some(one) = shelf.take(&icon, false) {
            self.shelves.discard(&one);
        }
        true
    }
    /// The four of the player, and those of the slots
    fn own_lists(&self) -> impl Iterator<Item = &Rc<Shelf>> {
        let parts = self.parts();
        let l = &parts.lists;
        [&l.belt, &l.bag, &l.trade_bag, &l.offered].into_iter().chain(parts.slots.iter().filter_map(|s| s.shelf.as_ref()))
    }
    /// `OnInventoryAction`: somebody got a thing.
    unsafe fn came(&self, thing: Thing) {
        const IN_SLOT: u32 = 1;
        const ON_BELT: u32 = 2;
        let l = &self.parts().lists;
        let facts = self.about(thing);
        let to = match facts.lies {
            IN_SLOT if u32::from(facts.slot) != slot::GRENADE => self.slot_shelf(facts.lies_in_slot.into()),
            ON_BELT if u32::from(facts.slot) != slot::GRENADE => Some(&l.belt),
            _ if facts.owner == self.me().id => Some(self.bag()),
            _ => Some(&l.body),
        };
        let mut is_there = false;
        for shelf in self.own_lists() {
            if find(shelf, thing).is_none() {
                continue;
            }
            if to.is_some_and(|to| Rc::ptr_eq(to, shelf)) {
                is_there = true;
            } else {
                self.remove(shelf, thing);
            }
        }
        if self.mode.get() == Mode::Search && find(&l.body, thing).is_some() {
            return;
        }
        if let (false, Some(to)) = (is_there, to) {
            for _ in 0..self.times_now(thing) {
                self.put_new(to, thing);
            }
        }
        self.reload_quick();
    }
    /// The same for a thing that somebody lost
    unsafe fn went(&self, thing: Thing) {
        if let Some(icon) = self.shelves.dragged().filter(|icon| icon.thing() == thing) {
            if let Some(shelf) = icon.shelf() {
                shelf.let_go();
            }
        }
        let l = &self.parts().lists;
        let _ = [&l.belt, &l.bag, &l.trade_bag, &l.offered].into_iter().any(|shelf| self.remove(shelf, thing));
        let _ = self.parts().slots.iter().filter_map(|s| s.shelf.as_ref()).any(|shelf| self.remove(shelf, thing));
        self.reload_quick();
    }
    unsafe fn reload_quick(&self) {
        if !self.player.get().is_null() {
            self.parts().lists.quick.reload_quick(self.player.get());
        }
    }

    // ---- bodies and boxes ----

    unsafe fn found_id(&self) -> Option<u16> {
        if !self.partner.get().is_null() {
            return Some(self.person(self.partner.get()).id);
        }
        (!self.chest.get().is_null()).then(|| self.chest_facts().0)
    }
    unsafe fn pass_all(&self, shelf: &Shelf, from: u16, to: u16, keeps_quest_things: bool) {
        for icon in shelf.icons() {
            for thing in icon.stacked().iter().map(|i| i.thing()).chain([icon.thing()]) {
                let facts = self.about(thing);
                if !keeps_quest_things || !facts.is_quest {
                    things::pass_on(from, to, facts.id);
                }
            }
        }
    }
    /// `TakeAllFromPartner`
    unsafe fn take_all(&self) {
        let Some(id) = self.found_id() else { return };
        let body = &self.parts().lists.body;
        self.pass_all(body, id, self.me().id, false);
        body.clear(true);
    }
    /// `PutAllToPartner`
    unsafe fn put_all(&self) {
        let Some(id) = self.found_id() else { return };
        let bag = &self.parts().lists.bag;
        self.pass_all(bag, self.me().id, id, true);
        self.fill_bag(bag, self.parts().tab(), None);
    }

    // ---- trade ----

    /// `CalcItemsWeight`: with those in stacks
    unsafe fn weight(&self, shelf: &Shelf) -> f32 {
        all_of(shelf).fold(0.0, |sum, thing| sum + things::weight(thing))
    }
    /// `CalcItemsPrice`
    unsafe fn price(&self, shelf: &Shelf, buys: bool) -> u32 {
        all_of(shelf).fold(0, |sum, thing| sum.wrapping_add(self.price_of(thing, buys)))
    }
    /// What the partner pays or asks for it
    unsafe fn price_of(&self, thing: Thing, buys: bool) -> u32 {
        let partner = self.partner.get();
        let goods = things::goods(thing);
        let attitude = things::attitude(partner, self.player.get());
        let name = CStr::from_ptr(self.about(thing).section);
        (*things::trader(partner)).price(all_there(), name, buys, &goods, attitude, || things::discount(partner, buys))
    }
    /// `CTrade::TransferItem`
    unsafe fn pass(&self, thing: Thing, price: u32, player_sells: bool) {
        let (player, partner) = (self.player.get(), self.partner.get());
        let (seller, buyer) = if player_sells { (player, partner) } else { (partner, player) };
        things::hand_over(seller, buyer, thing, price, player_sells);
    }
    /// `CanMoveToPartner`: the partner takes it, and can carry it with all else.
    unsafe fn is_taken(&self, thing: Thing) -> bool {
        let facts = self.about(thing);
        if !can_be_sold(&self.offer(&facts)) {
            return false;
        }
        let l = &self.parts().lists;
        let (offered, wanted) = (self.weight(&l.offered), self.weight(&l.wanted));
        let load = things::load(self.partner.get());
        let is_too_heavy = load[0] - wanted + offered + things::weight(thing) > load[1];
        !is_too_heavy
    }

    /// `OnBtnPerformTradeBuy` and `OnBtnPerformTradeSell`
    unsafe fn make_deal(&self, player_sells: bool) {
        let parts = self.parts();
        let l = &parts.lists;
        let from = if player_sells { &l.offered } else { &l.wanted };
        if from.count() == 0 {
            return;
        }
        let price = self.price(from, player_sells);
        let partner = self.partner.get();
        let money = [self.me().money, self.person(partner).money].map(|m| m as i32);
        let refusal = match deal(money[0], money[1], price as i32, player_sells) {
            Deal::Made => {
                if player_sells {
                    things::pay(partner, 0, price);
                    self.hand_over(from, &l.partner_bag, true);
                } else {
                    things::pay(partner, price, 0);
                    self.hand_over(from, &l.trade_bag, false);
                }
                None
            }
            Deal::PlayerIsPoor => Some(c"not_enough_money_actor"),
            Deal::TraderIsPoor => Some(c"not_enough_money_partner"),
            Deal::Refused => Some(c"trade_dont_make"),
        };
        if let Some(text) = refusal {
            self.say(text);
        }
        self.choose(None);
        if !parts.shows_all() {
            for (i, _) in parts.tabs.iter().enumerate().filter(|(_, tab)| is_all(tab)) {
                parts.open_tab(i);
                self.fill_bag(&l.trade_bag, i, Some(&l.offered));
            }
        }
        self.tell_all();
    }
    /// `TransferItems`
    unsafe fn hand_over(&self, from: &Shelf, to: &Shelf, player_sells: bool) {
        while let Some(icon) = from.first().and_then(|first| from.take(&first, false)) {
            let thing = icon.thing();
            self.pass(thing, self.price_of(thing, player_sells), player_sells);
            // The partner may have it in the bag.
            let is_seen = !player_sells || {
                let name = CStr::from_ptr(self.about(thing).section);
                (*things::trader(self.partner.get())).trades(all_there(), SELLS, name)
            };
            if is_seen {
                to.add(&icon, false);
            }
        }
        for person in [self.partner.get(), self.player.get()] {
            things::show_money(person);
        }
    }
    /// `DonateCurrentItem`
    unsafe fn donate(&self, icon: &Rc<Icon>) {
        let bag = self.bag();
        let thing = icon.thing();
        if self.partner.get().is_null() || !bag.holds(icon) || !things::can_be_donated(self.partner.get(), thing) {
            return;
        }
        let Some(one) = bag.take(icon, false) else { return };
        self.pass(thing, 0, true);
        self.parts().lists.wanted.add(&one, false);
        self.choose(None);
        self.tell_all();
    }
}

/// The icon leaves its shelf, if it is on one: one of a stack, or if it goes to the same shelf again, all.
unsafe fn taken_for(icon: &Rc<Icon>, to: &Rc<Shelf>) -> Option<Rc<Icon>> {
    match icon.shelf() {
        Some(from) => from.take(icon, Rc::ptr_eq(&from, to)),
        None => Some(icon.clone()),
    }
}

/// The icon of a thing, also in stacks
fn find(shelf: &Shelf, thing: Thing) -> Option<Rc<Icon>> {
    let icons = shelf.icons();
    icons.into_iter().flat_map(|icon| icon.stacked().into_iter().chain([icon])).find(|icon| icon.thing() == thing)
}

/// Every thing of a shelf, those of a stack after the one that it shows
fn all_of(shelf: &Shelf) -> impl Iterator<Item = Thing> {
    shelf.icons().into_iter().flat_map(|icon| {
        let others: Vec<Thing> = icon.stacked().iter().map(|i| i.thing()).collect();
        core::iter::once(icon.thing()).chain(others)
    })
}

// ---- what the shelves tell ----

impl Keeper for Menu {
    unsafe fn hear(&self, what: Event, icon: &Rc<Icon>) -> bool {
        match what {
            Event::Drop => return self.dropped(icon),
            Event::Drag => self.no_card(),
            Event::DoubleClick => {
                self.double_clicked(icon);
                return true;
            }
            Event::Selected => {
                self.choose(Some(icon));
                self.no_card();
                self.shows_card.set(false);
            }
            Event::RightClick => {
                self.choose(Some(icon));
                self.no_card();
                self.open_popup();
                self.shows_card.set(false);
            }
            Event::FocusCame => {
                self.focus_came(icon);
                return true;
            }
            Event::FocusLost => {
                self.focus_lost(icon);
                return true;
            }
            Event::Focused => {
                self.focused(icon);
                return true;
            }
        }
        false
    }
    unsafe fn can_throw(&self) -> bool {
        match self.thing() {
            Some(thing) => !self.about(thing).is_quest,
            None => false,
        }
    }
}

// ---- its windows ----

impl Menu {
    unsafe fn display(&self) -> Control {
        Control::of(Kind::Window, game_windows::now().expect("the menu is one of the windows over the game").display())
    }
    unsafe fn show_state(&self) {
        if let Some(state) = player_state::now(self.player.get()) {
            self.parts().state.tell(&state);
            self.display().own::<Display>().feel_zones();
        }
    }
    unsafe fn show_map(&self, shown: bool) {
        self.display().own::<Display>().show_map(shown);
    }
    unsafe fn close(&self) {
        xr_rs_hint_hide(Whose::Button);
        self.window.close_dialog();
    }
    /// `text`: or the name of one
    unsafe fn ask(&self, text: &CStr) {
        let question = self.parts().question.0;
        Asking::say(question, text);
        question.open_dialog(false);
    }
    unsafe fn say(&self, text: &CStr) {
        let note = self.parts().note.0;
        Asking::say(note, text);
        note.open_dialog(false);
    }
    /// After the window has appeared or gone
    unsafe fn shown(&self, shown: bool) {
        if shown {
            self.set_mode(self.mode.get());
            self.sound(Noise::Open);
            self.show_state();
        } else {
            self.sound(Noise::Close);
            self.set_mode(Mode::Closed);
        }
        self.parts().state.show(shown);
    }

    /// Throws away what it is about.
    unsafe fn throw_away(&self) {
        let Some(thing) = self.thing() else { return };
        let facts = self.about(thing);
        if !facts.is_quest && facts.owner == self.me().id {
            self.throw(thing);
            self.choose(None);
        }
    }
    /// Installs an upgrade, or takes everything.
    unsafe fn do_what_is_obvious(&self) {
        let parts = self.parts();
        match self.mode.get() {
            Mode::Upgrade => {
                if let Some(upgrade) = parts.upgrade_card.as_ref().and_then(|card| card.upgrade()) {
                    parts.upgrades.press(upgrade);
                }
            }
            Mode::Search => self.take_all(),
            _ => {}
        }
    }
}

impl upgrade_page::Menu for Menu {
    unsafe fn can_repair(&self, item: Thing) -> bool {
        self.can_repair(item)
    }
    unsafe fn tell_repair(&self, item: Thing) {
        self.say(&things::repair_question(self.partner.get(), item, false));
    }
    unsafe fn show_upgrade(&self, upgrade: Option<&CStr>, item: Thing) -> bool {
        let card = self.parts.get().and_then(|parts| parts.upgrade_card.as_ref());
        card.is_some_and(|card| card.show(upgrade, item, self.window.pos().x))
    }
    unsafe fn ask(&self, question: &CStr) {
        self.ask(question);
    }
    unsafe fn installed(&self) {
        self.tell_player();
        self.separate_upgraded();
    }
}

/// `CUIActorMenu`
#[derive(Default)]
pub struct Whole(OnceCell<Rc<Menu>>);

impl Whole {
    fn menu(&self) -> &Rc<Menu> {
        self.0.get().expect("made with the window")
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        if let Some(menu) = self.0.get().filter(|menu| menu.parts.get().is_some()) {
            // SAFETY: the windows in it are still there.
            unsafe { menu.clear_lists() }
        }
    }
}

unsafe fn whole(menu: Face) -> Rc<Whole> {
    Control::of(Kind::Dialog, menu).own()
}

impl Own for Whole {
    fn what(&self) -> What {
        What::Menu
    }
    /// Not with the inventory open
    fn stops_player(&self) -> Option<bool> {
        Some(self.menu().mode() != Mode::Inventory)
    }
    unsafe fn show(&self, base: Base, shown: bool) {
        base.show(shown);
        self.menu().shown(shown);
    }
    unsafe fn draw(&self, base: Base) {
        let menu = self.menu();
        Display::draw_in_menu(menu.display());
        base.draw();
        menu.parts().item_card.draw();
    }
    unsafe fn update(&self, base: Base) {
        let menu = self.menu();
        menu.update();
        base.update();
        menu.parts().item_card.update();
    }
    unsafe fn mouse(&self, base: Base, at: Vec2, action: i32) -> bool {
        base.mouse(at, action);
        true // nothing goes on to the game
    }
    unsafe fn key(&self, base: Base, key: i32, action: i32) -> bool {
        let menu = self.menu();
        let is_pressed = action == key::PRESSED;
        let is = |action| key_bindings::has(action, key);
        menu.no_card();
        if is(action::DROP) {
            if is_pressed {
                menu.throw_away();
            }
        } else if is(action::OBVIOUS) {
            if is_pressed {
                menu.do_what_is_obvious();
            }
        } else if is(action::USE) || is(action::INVENTORY) || is(action::QUIT) {
            if is_pressed {
                menu.close();
            }
        } else {
            return base.key(key, action);
        }
        true
    }
    unsafe fn hear(&self, _: Base, from: Face, what: i32, _: *mut c_void) {
        let Some(menu) = self.0.get() else { return };
        if what == button::CLICKED {
            menu.heard(from);
        } else if what == pop_up::CLICKED && menu.parts.get().is_some_and(|parts| parts.popup.face() == from) {
            if let Some(line) = menu.parts().popup.own::<PopUp>().clicked() {
                let numbers = Control::of(Kind::Row, line).own::<Row>().numbers();
                menu.popup_clicked(numbers.tag, numbers.data);
            }
        }
    }
}

/// Of a `CUIActorMenu`
pub unsafe fn menu_in(window: Control) -> Rc<Menu> {
    window.own::<Whole>().menu().clone()
}
unsafe fn it(menu: Face) -> Rc<Menu> {
    whole(menu).menu().clone()
}

// ---- what ui/UIActorMenu.cpp calls ----

/// `CUIActorMenu`
pub unsafe fn make() -> Face {
    let own = Rc::new(Whole::default());
    let w = native::make_with(Kind::Dialog, Held::new(Kind::Dialog, own.clone()), 0.0);
    let window = Control::of(Kind::Window, w);
    let layout = Layout::open(c"actor_menu.xml");
    window.read(&layout, c"main");
    let menu = Rc::new_cyclic(|me: &Weak<Menu>| Menu {
        sounds: RefCell::default(),
        window,
        shelves: Shelves::new(me.clone()),
        parts: OnceCell::new(),
        current: RefCell::default(),
        upgraded: RefCell::default(),
        mode: Cell::new(Mode::Closed),
        player: Cell::new(null_mut()),
        partner: Cell::new(null_mut()),
        chest: Cell::new(null_mut()),
        partner_frame: Cell::new(0),
        asks_repair: Cell::new(false),
        shows_card: Cell::new(false),
        is_dark: Cell::new(true),
    });
    _ = own.0.set(menu.clone());
    let parts = Parts::build(&menu, &layout);
    _ = menu.parts.set(parts);
    menu.choose(None);
    menu.set_player(null_mut());
    menu.set_partner(null_mut());
    for mode in [Mode::Inventory, Mode::Trade, Mode::Upgrade, Mode::Search] {
        menu.leave(mode);
    }
    w
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_player_menu_mode(menu: Face) -> Mode {
    whole(menu).0.get().map_or(Mode::Closed, |menu| menu.mode.get())
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_player_menu_partner(menu: Face) -> Person {
    it(menu).partner.get()
}
#[no_mangle]
pub unsafe extern "C" fn xr_rs_player_menu_chest(menu: Face) -> Chest {
    it(menu).chest.get()
}
/// `OnInventoryAction`: the server says that somebody got or lost a thing.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_player_menu_moved(menu: Face, thing: Thing, came: bool) {
    it(menu).moved(thing, came);
}
impl Menu {
    /// If it is there, and not open already
    pub unsafe fn open_tab_by_key(&self, tab: usize) {
        if self.parts().tabs.get(tab).is_some_and(|tab| tab.button.face().is_enabled()) {
            self.open_tab(tab);
        }
    }
}

// ---- for scripts and other windows ----

impl Menu {
    pub fn mode(&self) -> Mode {
        self.mode.get()
    }
    pub fn partner(&self) -> Person {
        self.partner.get()
    }
    pub fn chest(&self) -> Chest {
        self.chest.get()
    }
    pub unsafe fn moved(&self, thing: Thing, came: bool) {
        if came {
            self.came(thing);
        } else {
            self.went(thing);
        }
        self.tell_all();
        self.tell_conditions();
    }
    /// It is about nothing any more.
    pub unsafe fn forget(&self) {
        self.choose(None);
    }
    /// What it is about, or null
    pub fn chosen_thing(&self) -> Thing {
        self.thing().unwrap_or(null_mut())
    }
    /// Before the window opens. One of `person` and `chest` at most
    pub unsafe fn prepare(&self, mode: Mode, player: Person, person: Person, chest: Chest) {
        self.set_player(player);
        if !chest.is_null() {
            self.set_chest(chest);
        } else if !person.is_null() {
            self.set_partner(person);
        }
        self.set_mode(mode);
    }
    /// Something about the player has changed.
    pub unsafe fn refresh(&self) {
        self.tell_player();
        self.spread();
    }

    /// What was in a stack with the thing that it is about lies alone again.
    pub unsafe fn spread(&self) {
        let Some(icon) = self.current() else { return };
        let bag = self.bag();
        if icon.others() == 0 || !bag.holds(&icon) {
            return;
        }
        let Some(icon) = bag.take(&icon, true) else { return };
        while let Some(one) = icon.take_one() {
            bag.add(&one, false);
        }
        bag.add(&icon, true);
    }
    /// Moves a thing from the bag to a slot, or to the belt. Returns if it is seen in the bag.
    pub unsafe fn wear(&self, thing: Thing, on_belt: bool, by_force: bool, slot: u16) -> bool {
        if !things::is_in_bag(self.player.get(), thing) {
            return false;
        }
        let Some(icon) = self.bag().icons().into_iter().find(|icon| icon.thing() == thing) else { return false };
        if on_belt {
            self.to_belt(&icon, by_force);
        } else {
            self.to_slot(&icon, by_force, slot.into());
        }
        true
    }
    /// Lights the things of a shelf that `fits` says yes to.
    pub unsafe fn light_those(&self, place: u32, slot: u16, fits: impl Fn(Thing) -> bool) {
        let l = &self.parts().lists;
        let is = |other: Place| place == other as u32;
        let shelf = match () {
            _ if is(Place::Belt) => &l.belt,
            _ if is(Place::Slot) => match self.slot_shelf(slot.into()) {
                Some(shelf) => shelf,
                None => return,
            },
            _ if is(Place::Offered) => &l.trade_bag,
            _ if is(Place::Body) => &l.body,
            _ if is(Place::Wanted) => &l.wanted,
            _ if is(Place::PartnerBag) => &l.partner_bag,
            _ if is(Place::Quick) => &l.quick,
            _ if is(Place::Trash) => &l.trash,
            _ => &l.bag,
        };
        for icon in shelf.icons() {
            if !icon.thing().is_null() && fits(icon.thing()) {
                icon.light();
            }
        }
        self.is_dark.set(false);
    }
}
