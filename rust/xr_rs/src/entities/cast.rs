//! Who somebody is: the characters and profiles of the game, each read when it is first needed, which character fits the
//! profile that somebody was made with, and what comes with it. From `xrServer_Objects_ALife_Monsters.cpp`,
//! `specific_character.cpp` and `character_info.cpp` in `src/xrServerEntities`. How a file says it is in
//! [`super::characters`].
//!
//! Scripts may change a character while it is read, so nothing here is held on to while the game is asked.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::characters::{unknown_community, Character, Profile, NO_COMMUNITY, NO_LEVEL};
use super::fields::{set_text, ALifeCreatureAbstractFields, ALifeTraderAbstractFields, AbstractFields, Entity, MovementFields, VisualFields};
use super::kinds::Kind;
use super::terrain;
use crate::alife::game::{line_in, settings};
use crate::alife::known;
use crate::alife::simulator::xr_rs_alife;
use crate::configs::{shared, Config, SharedStr};
use crate::crash;
use crate::file_system::game::files;
use crate::ltx::{get_item, get_item_count};
use crate::math::random::Shared;
use crate::num::atoi;
use crate::rules::relations::{self, people, xr_rs_people_name, By};
use crate::scripts::ask;
use crate::scripts::bind::offer::{Answer, Argument, Here, Text, With};
use crate::scripts::lua::{lua, State, STRING, TABLE};
use crate::text_and_console::string_table::translated as translated_text;
use crate::text_and_console::xml_items::{Item, Items};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicPtr;
use core::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::ffi::CString;

/// Characters and profiles, from when the game starts until it ends
static LISTS: [AtomicPtr<Items>; 2] = [const { AtomicPtr::new(null_mut()) }; 2];

fn list(at: usize) -> &'static Items {
    // SAFETY: it stays until nobody asks any more.
    unsafe { LISTS[at].load(Acquire).as_ref() }.expect("the lists of characters and profiles are read when the game starts")
}
fn characters() -> &'static Items {
    list(0)
}
fn profiles() -> &'static Items {
    list(1)
}

fn random() -> &'static Shared {
    // SAFETY: `::Random` lives as long as the game.
    crate::engine_core::program::random()
}

/// Only in the offline world it is known and saved which characters are somebody.
fn has_alife() -> bool {
    !xr_rs_alife().is_null()
}

/// What was read from an item, or an empty one. True: it was made just now.
fn read_from<T>(item: &Item, empty: impl FnOnce() -> T) -> (*mut T, bool) {
    let is = item.shared.load(Relaxed);
    if !is.is_null() {
        return (is.cast(), false);
    }
    let made = Box::into_raw(Box::new(empty()));
    item.shared.store(made.cast(), Relaxed);
    (made, true)
}

fn stop(why: &str, with: &CStr) -> ! {
    crash::failed("", why, &[with.to_bytes()])
}

fn c_text(text: &[u8]) -> CString {
    CString::new(text).unwrap_or_default()
}

fn is_empty(text: &SharedStr) -> bool {
    text.text().is_empty()
}

/// A character with all that scripts have changed. It stays where it is until the lists go.
fn character(item: &Item) -> *mut Character {
    let (character, _) = read_from(item, Character::empty);
    // SAFETY: it was made here, and the node is in the item's file. Nothing is borrowed while scripts run.
    unsafe {
        if (*character).is_read {
            return character;
        }
        let (node, id) = (&*item.node, CStr::from_ptr(item.id.c_text()));
        (*character).read_dialogs(node, id);
        ask_dialogs(character, id);
        (*character).read(node, id, people());
        let bio = (*character).bio.c_str().unwrap_or_default();
        set_text(&mut (*character).bio, translated_text(bio).as_ptr());
        if ask_all(character, id) {
            (*character).tidy();
        }
        (*character).is_read = true;
    }
    character
}

/// What the table at the top has under this name. Leaves the stack as it was.
unsafe fn value_of<T: Argument>(l: *mut State, name: &str) -> T {
    lua().push(l, name.as_bytes());
    (lua().gettable)(l, -2);
    let value = T::get(l, -1);
    lua().pop(l, 1);
    value
}

/// Scripts say what the player can talk about with him alone, if they want to.
unsafe fn ask_dialogs(character: *mut Character, id: &CStr) {
    let table = With(|l| {
        (lua().createtable)(l, 0, 0);
        for (i, dialog) in (*character).dialogs.iter().enumerate() {
            Text(dialog.c_text()).give(l);
            (lua().rawseti)(l, -2, i as i32 + 1);
        }
        Here
    });
    ask::with_answer(c"_G.CSpecificCharacterDialogList", (Text(id.as_ptr()), table), |l| {
        if (lua().kind)(l, -1) != TABLE {
            return;
        }
        let mut dialogs = Vec::new();
        (lua().pushnil)(l);
        while (lua().next)(l, -2) != 0 {
            if (lua().kind)(l, -1) == STRING {
                dialogs.push(shared(lua().text(l, -1).unwrap_or_default()));
            }
            lua().pop(l, 1);
        }
        (*character).dialogs = dialogs;
    });
}

/// And all the rest. False: they leave it as it is.
unsafe fn ask_all(character: *mut Character, id: &CStr) -> bool {
    let table = With(|l| {
        (lua().createtable)(l, 0, 0);
        let c = &*character;
        let community = xr_rs_people_name(By::Community, c.community);
        for (name, text) in [
            ("name", c.name.c_text()),
            ("bio", c.bio.c_text()),
            ("community", community),
            ("icon", c.icon.c_text()),
            ("start_dialog", c.start_dialog.c_text()),
            ("critical_wound_weights", c.wound_weights.c_text()),
            ("supplies", c.supplies.c_text()),
            ("visual", c.visual.c_text()),
            ("npc_config", c.config.c_text()),
            ("snd_config", c.voice.c_text()),
            ("terrain_sect", c.terrain.c_text()),
        ] {
            put(l, name, Text(text));
        }
        for (name, number) in [
            ("panic_threshold", c.panic_threshold.into()),
            ("hit_probability_factor", c.hit_probability.into()),
            ("crouch_type", c.crouch_type.into()),
            ("rank_min", c.levels[0][0].into()),
            ("rank_max", c.levels[0][1].into()),
            ("reputation_min", c.levels[1][0].into()),
            ("reputation_max", c.levels[1][1].into()),
            ("money_min", c.money[0].into()),
            ("money_max", c.money[1].into()),
        ] {
            put::<f64>(l, name, number);
        }
        put(l, "mechanic_mode", c.is_mechanic);
        put(l, "money_infinitive", c.is_money_endless);
        Here
    });
    let mut is_changed = false;
    ask::with_answer(c"_G.CSpecificCharacterInit", (Text(id.as_ptr()), table), |l| {
        if (lua().kind)(l, -1) != TABLE {
            return;
        }
        is_changed = true;
        // A copy, since a text goes when Lua likes
        let text = |name| {
            lua().push(l, str::as_bytes(name));
            (lua().gettable)(l, -2);
            let text = lua().text(l, -1).map(c_text);
            lua().pop(l, 1);
            text
        };
        let c = &mut *character;
        let set = |to: &mut SharedStr, text: Option<CString>| set_text(to, text.as_ref().map_or(null(), |text| text.as_ptr()));
        for (to, name) in [
            (&mut c.name, "name"),
            (&mut c.icon, "icon"),
            (&mut c.wound_weights, "critical_wound_weights"),
            (&mut c.visual, "visual"),
            (&mut c.config, "npc_config"),
            (&mut c.voice, "snd_config"),
            (&mut c.terrain, "terrain_sect"),
            (&mut c.supplies, "supplies"),
        ] {
            set(to, text(name));
        }
        set_text(&mut c.bio, translated_text(&text("bio").unwrap_or_default()).as_ptr());
        let community = text("community").unwrap_or_default();
        c.community = people().find(By::Community, &community).unwrap_or_else(|| unknown_community(&community, id));
        lua().push(l, b"start_dialog");
        (lua().gettable)(l, -2);
        let is_text = (lua().kind)(l, -1) == STRING;
        lua().pop(l, 1);
        set(&mut c.start_dialog, is_text.then(|| text("start_dialog")).flatten());
        c.panic_threshold = value_of(l, "panic_threshold");
        c.hit_probability = value_of(l, "hit_probability_factor");
        c.crouch_type = value_of(l, "crouch_type");
        c.is_mechanic = value_of(l, "mechanic_mode");
        c.levels = [["rank_min", "rank_max"], ["reputation_min", "reputation_max"]].map(|both| both.map(|name| value_of(l, name)));
        c.money = ["money_min", "money_max"].map(|name| value_of::<i32>(l, name) as u32);
        c.is_money_endless = value_of(l, "money_infinitive");
    });
    is_changed
}

unsafe fn put<T: Answer>(l: *mut State, name: &str, value: T) {
    lua().push(l, name.as_bytes());
    value.give(l);
    (lua().rawset)(l, -3);
}

/// A rank between two limits is by chance, the same one for everybody with this profile.
fn profile(id: &SharedStr) -> *const Profile {
    let item = profiles().find(id);
    let (profile, is_new) = read_from(item, Profile::empty);
    if is_new {
        // SAFETY: as above
        unsafe { (*profile).read(&*item.node, random()) };
    }
    profile
}

/// How far from a rank or a reputation is near enough: `RANK_DELTA` and `REPUTATION_DELTA`
const NEAR: i32 = 10;

impl Profile {
    fn fits(&self, character: &Character) -> bool {
        is_empty(&self.class) || character.classes.iter().any(|class| class.c_text() == self.class.c_text())
    }

    /// The files do not say which rank and reputation a character has himself, so he is as far away as numbers go.
    fn is_near(&self) -> bool {
        self.levels.iter().all(|&level| level == NO_LEVEL || NO_LEVEL.wrapping_sub(level).wrapping_abs() < NEAR)
    }
}

/// One by chance of those who fit and are nobody else yet, or else of those for everybody
fn choose(entity: Entity) {
    let profile = profile(&entity.of::<ALifeTraderAbstractFields>().character_profile);
    // SAFETY: a profile that is read does not change. A character can, but not while it is looked at.
    unsafe {
        if !is_empty(&(*profile).character) {
            return turn_into(entity, &(*profile).character);
        }
        let is_near = (*profile).is_near();
        let [mut fitting, mut by_default] = [Vec::new(), Vec::new()];
        for item in characters().all() {
            let character = character(item);
            if (*character).is_not_by_chance || !(*profile).fits(&*character) {
                continue;
            }
            if (*character).is_by_default {
                by_default.push(item);
            }
            if is_near && !(has_alife() && known::is_somebody(CStr::from_ptr(item.id.c_text()))) {
                fitting.push(item);
            }
        }
        let from = if fitting.is_empty() { by_default } else { fitting };
        if !from.is_empty() {
            turn_into(entity, &from[random().rand_i_range(0, from.len() as i32) as usize].id);
        }
    }
}

/// Anything between the limits of his character, but not the highest, if he has none of his own
fn settle(own: [&mut i32; 2], character: &Character, random: &Shared) {
    for (own, [lowest, highest]) in own.into_iter().zip(character.levels) {
        if *own == NO_LEVEL {
            *own = if lowest == highest { highest } else { random.rand_i_range(lowest, highest) };
        }
    }
}

const MADE_NAME: &[u8] = b"GENERATE_NAME_";

/// `GENERATE_NAME_stalker`: one of the first and one of the last names of stalkers
fn made_name(name: &[u8]) -> Option<Vec<u8>> {
    name.windows(MADE_NAME.len()).any(|part| part == MADE_NAME).then_some(())?;
    let kind = &name[MADE_NAME.len()..];
    let section = [b"stalker_names_", kind].concat();
    let names = settings().section_any_case(&section);
    let count = |key: &str| {
        let line = names.and_then(|names| names.line(key.as_bytes()));
        atoi(line.unwrap_or_else(|| stop(key, &c_text(&section))).second.text())
    };
    let counts = [count("name_cnt"), count("last_name_cnt")];
    let [first, last] = counts.map(|count| random().rand_i_range(0, count).to_string());
    Some([b"name_", kind, b"_", first.as_bytes(), b":lname_", kind, b"_", last.as_bytes()].concat())
}

/// `TranslateName`: first and last name on their own, if there are both. Old saved games have others.
pub fn translated(name: &CStr) -> CString {
    let translate = |text: &CStr| translated_text(text).to_bytes().to_vec();
    let bytes = name.to_bytes();
    if !bytes.windows(7).any(|part| part == b":lname_") {
        return c_text(&translate(name));
    }
    if get_item_count(bytes, b':') != 2 {
        stop("a name is not of two parts", name);
    }
    let [first, last] = [0, 1].map(|at| translate(&c_text(get_item(bytes, at, b':', usize::MAX).unwrap_or_default())));
    c_text(&[&first[..], b" ", &last].concat())
}

/// He becomes this character: `set_specific_character`
fn turn_into(entity: Entity, id: &SharedStr) {
    if is_empty(id) {
        stop("nobody can have a character without a name", c"");
    }
    let trader = entity.of::<ALifeTraderAbstractFields>();
    // SAFETY: as for `choose`
    unsafe {
        set_text(&mut trader.specific_character, id.c_text());
        if has_alife() {
            known::becomes_somebody(trader.specific_character.c_str().unwrap_or_default());
        }
        let character = &*character(characters().find(&trader.specific_character));
        if !is_empty(&character.visual) {
            entity.of::<VisualFields>().set(CStr::from_ptr(character.visual.c_text()));
        }
        if trader.community_index == NO_COMMUNITY {
            trader.community_index = character.community;
            if entity.is(Kind::ALifeCreatureAbstract) {
                entity.of::<ALifeCreatureAbstractFields>().team = people().team(By::Community, character.community);
            }
        }
        if entity.is(Kind::ALifeMonsterAbstract) && !is_empty(&character.terrain) {
            match settings().section_any_case(character.terrain.text()) {
                Some(section) => terrain::add_section(&mut entity.of::<MovementFields>().terrains, section),
                None => stop("a kind of terrain is not in the settings", CStr::from_ptr(character.terrain.c_text())),
            }
        }
        settle([&mut trader.rank, &mut trader.reputation], character, random());

        set_text(&mut trader.icon_name, character.icon.c_text());
        let name = made_name(character.name.text()).unwrap_or_else(|| character.name.text().to_vec());
        let name = c_text(&name);
        trader.set_name(name.as_ptr());
        trader.translate_name();

        // With a limit of 0 he keeps what he has.
        let [lowest, highest] = character.money;
        if lowest != 0 && highest != 0 {
            let more = if lowest == highest { 0 } else { random().rand_i_range(0, highest.wrapping_sub(lowest) as i32) as u32 };
            trader.money = lowest.wrapping_add(more);
        }
    }
}

/// `CCharacterInfo`: who somebody on the level is
#[repr(C)]
pub struct Person {
    pub(crate) profile: SharedStr,
    character_id: SharedStr,
    pub(crate) start_dialog: SharedStr,
    character: *mut Character,
    pub(crate) rank: i32,
    pub(crate) reputation: i32,
    pub(crate) community: i32,
    /// How much his community cares for its people
    pub(crate) sympathy: f32,
}

const _: () = assert!(size_of::<Person>() == 72);

impl Drop for Person {
    fn drop(&mut self) {
        for text in [&mut self.profile, &mut self.character_id, &mut self.start_dialog] {
            set_text(text, core::ptr::null());
        }
    }
}

impl Person {
    /// Until he comes
    pub(crate) const NOBODY: Person = Person {
        profile: SharedStr::NULL,
        character_id: SharedStr::NULL,
        start_dialog: SharedStr::NULL,
        character: core::ptr::null_mut(),
        rank: -i32::MAX,
        reputation: -i32::MAX,
        community: -1,
        sympathy: 0.0,
    };

    /// Who he is. One that has come
    pub fn character(&self) -> &Character {
        // SAFETY: it stays until the lists go.
        unsafe { self.character.as_ref() }.expect("somebody without a character")
    }

    /// The same for all who have it
    pub(crate) fn character_mut(&mut self) -> &mut Character {
        // SAFETY: as above
        unsafe { self.character.as_mut() }.expect("somebody without a character")
    }

    /// Who a server object is: a trader, a human or the player
    pub fn of(entity: Entity) -> Person {
        let mut person = Person { rank: 0, reputation: 0, community: 0, ..Person::nobody() };
        person.is(entity);
        person
    }

    /// Before it is known who
    pub(crate) fn nobody() -> Person {
        Person {
            profile: SharedStr::NULL,
            character_id: SharedStr::NULL,
            start_dialog: SharedStr::NULL,
            character: null_mut(),
            rank: NO_LEVEL,
            reputation: NO_LEVEL,
            community: NO_COMMUNITY,
            sympathy: 0.0,
        }
    }

    pub fn rank(&self) -> i32 {
        self.rank
    }
    pub fn reputation(&self) -> i32 {
        self.reputation
    }
    pub fn community(&self) -> i32 {
        self.community
    }

    pub(crate) fn set_community(&mut self, community: i32) {
        self.community = community;
        self.sympathy = people().sympathy(community);
    }

    /// As his server object says, which gets a character if it has none. A dialog that he has stays.
    pub(crate) fn is(&mut self, entity: Entity) {
        let trader = entity.of::<ALifeTraderAbstractFields>();
        self.set_community(trader.community_index);
        self.rank = trader.rank;
        self.reputation = trader.reputation;
        set_text(&mut self.profile, trader.character_profile.c_text());
        profile(&self.profile);
        if is_empty(&trader.specific_character) {
            choose(entity);
        }
        let trader = entity.of::<ALifeTraderAbstractFields>(); // with his character
        if is_empty(&trader.specific_character) {
            // SAFETY: a text of the game
            stop("no character fits the profile", unsafe { CStr::from_ptr(self.profile.c_text()) });
        }
        set_text(&mut self.character_id, trader.specific_character.c_text());
        self.character = character(characters().find(&self.character_id));
        // SAFETY: it stays until the lists go.
        let character = unsafe { &*self.character };
        settle([&mut self.rank, &mut self.reputation], character, random());
        if self.community == NO_COMMUNITY {
            self.set_community(character.community);
        }
        if is_empty(&self.start_dialog) {
            set_text(&mut self.start_dialog, character.start_dialog.c_text());
        }
    }
}

/// `RELATION_REGISTRY::Person` of a server object
pub fn stands(entity: Entity) -> relations::Person {
    let trader = entity.of::<ALifeTraderAbstractFields>();
    let community = trader.community_index;
    if is_empty(&trader.specific_character) {
        choose(entity);
    }
    let trader = entity.of::<ALifeTraderAbstractFields>();
    relations::Person::new(community, trader.rank, trader.reputation, entity.id())
}

// ---- C interface, declared in src/xrServerEntities/specific_character.h ----

/// Reads the lists, before anybody asks for one.
///
/// # Safety
/// The game has its files and settings. That goes for all here.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_cast_open() {
    for (list, (files, tag)) in LISTS.iter().zip([(b"specific_characters_files".as_slice(), c"specific_character"), (b"files", c"character")]) {
        let files = line_in(b"profiles", files).unwrap_or_else(|| stop("the settings do not say where they are", tag));
        list.store(Box::into_raw(Box::new(unsafe { Items::read(&c_text(files), tag) })), Release);
    }
}

/// # Safety
/// Nobody asks for them any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_rs_cast_close() {
    unsafe fn forget<T>(list: &AtomicPtr<Items>) {
        let items = list.swap(null_mut(), AcqRel);
        if !items.is_null() {
            let items = unsafe { Box::from_raw(items) };
            for item in items.all() {
                let read = item.shared.load(Relaxed).cast::<T>();
                if !read.is_null() {
                    drop(unsafe { Box::from_raw(read) });
                }
            }
        }
    }
    unsafe {
        forget::<Character>(&LISTS[0]);
        forget::<Profile>(&LISTS[1]);
    }
}

/// Old saved games have the number of a character or a profile.
pub fn old_character(number: i32) -> *const c_char {
    characters().at(number).id.c_text()
}
pub fn old_profile(number: i32) -> *const c_char {
    profiles().at(number).id.c_text()
}

/// What a character brings along, as a config. None if it is nothing
pub fn supplies(id: &SharedStr) -> Option<&'static Config> {
    let character = character(characters().find(id));
    // SAFETY: it stays until the lists go. Only the offline world asks, on one thread at a time.
    unsafe {
        if (*character).supplies.text().is_empty() {
            return None;
        }
        if (*character).supplies_read.is_none() {
            (*character).supplies_read = Some(Box::new(Config::of_text((*character).supplies.text(), &files().path_in(c"$game_config$", b""))));
        }
        (*character).supplies_read.as_deref()
    }
}

pub fn character_with(id: &SharedStr) -> *mut Character {
    character(characters().find(id))
}

/// Reads all characters, so that nobody waits for a script later.
pub fn read_all() {
    characters().all().iter().for_each(|item| _ = character(item));
}

/// Gives a server object a character by its profile, if it has none.
///
/// # Safety
/// The object of a trader, a human or the player
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_cast_choose(object: *mut AbstractFields) {
    let entity = unsafe { Entity::new(object) };
    if is_empty(&entity.of::<ALifeTraderAbstractFields>().specific_character) {
        choose(entity);
    }
}
