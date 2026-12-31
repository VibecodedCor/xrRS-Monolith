//! What a server object does: `CSE_Abstract` and all that is made from it, from `xrServer_Object*.cpp`, `xr_rs_entity_script.cpp` and
//! `src/xrGame/alife_*.cpp`. An object that a script made may do some things in its own way, so that is asked first, in the order of the C++.
//! What the engine does itself is `own_...`, as the class that the object is or, for a script that calls its base, as one of its bases.
//!
//! Original code by GSC Game World (Dmitriy Iassenev), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::answers::{answer, is_active, is_outdated, lamp_fits, LampFits, Question};
use super::brain::Brain;
use super::calls::{ask, does, tell, NoArguments, Own};
use super::cast::{translated, xr_rs_cast_choose};
use super::deeds;
use super::fields::*;
use super::kinds::Kind;
use super::packets;
use super::terrain;
use crate::alife::game::{self, life, life_of};
use crate::alife::life::{Face, List as Of};
use crate::alife::{coming, group, making, squad, switching};
use crate::configs::{log, stop};
use crate::game_settings::alifeObjectHangingLampIgnoreMatchConfiguration;
use crate::interface::map_marks;
use crate::math::Vec3;
use crate::navigation::here;
use crate::net_packet::NetPacket;
use crate::rules::relations::{people, By};
use crate::scripts::bind::offer::Pointer;
use crate::scripts::journeys::Task;
use crate::scripts::server_classes::{shown, Abstract};
use crate::weather_config::{Config as Lines, Section};
use core::ffi::{c_char, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// What A-Life has an object do, by the names that scripts know. C++ has the same in `xr_rs_entity_kinds.h`.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // C++ makes them.
pub enum Deed {
    Spawn,
    BeforeRegister,
    Register,
    Unregister,
    SwitchOnline,
    SwitchOffline,
}

const NOBODY: u16 = u16::MAX;
const USED_AI_LOCATIONS: u32 = 1 << 7;
/// A line of the log or the reason of an end, with who it is about
macro_rules! line {
    ($($part:expr),*) => {
        &[$(AsRef::<[u8]>::as_ref(&$part)),*].concat()
    };
}
pub(crate) use line;

/// Of the species of a mutant, by its section
fn species_team(section: &[u8]) -> u8 {
    let species = game::line_in(section, b"species");
    let Some(species) = species.and_then(|name| CString::new(name).ok()) else {
        stop(line!(b"Can't find variable species in [", section, b"]"));
        return u8::MAX;
    };
    people().team(By::Species, people().find(By::Species, &species).unwrap_or(-1))
}

/// The functions here run scripts, which may change or remove any object. So nothing of an object's fields is held while they run.
#[allow(clippy::missing_safety_doc)]
impl Entity<'_> {
    pub fn own_script(&self) -> Own {
        self.of::<AbstractFields>().script
    }

    /// By which address the lists of A-Life know it
    pub fn face(&self) -> Face {
        self.address().cast()
    }

    pub fn id(&self) -> u16 {
        self.of::<AbstractFields>().id
    }

    /// Its own name, as the log shows it
    pub fn label(&self) -> &[u8] {
        let name = self.of::<AbstractFields>().name_replace;
        // SAFETY: a text of the object
        if name.is_null() {
            b"(null)"
        } else {
            unsafe { CStr::from_ptr(name) }.to_bytes()
        }
    }

    // ---- packets ----

    pub unsafe fn state_read(&self, p: *mut NetPacket, size: u16) {
        if !does(self.own_script(), c"STATE_Read", (Pointer(p), f64::from(size))) {
            self.own_state_read(self.kind(), p);
        }
    }

    pub unsafe fn own_state_read(&self, class: Kind, p: *mut NetPacket) {
        packets::done(packets::state_read(class, *self, &mut *p), class.name().to_bytes());
    }

    pub unsafe fn state_write(&self, p: *mut NetPacket) {
        if !does(self.own_script(), c"STATE_Write", Pointer(p)) {
            self.own_state_write(self.kind(), p);
        }
    }

    pub unsafe fn own_state_write(&self, class: Kind, p: *mut NetPacket) {
        packets::done(packets::state_write(class, *self, &mut *p), class.name().to_bytes());
    }

    pub unsafe fn update_read(&self, p: *mut NetPacket) {
        packets::done(packets::update_read(self.kind(), *self, &mut *p, game::now()), self.kind().name().to_bytes());
    }

    pub unsafe fn update_write(&self, p: *mut NetPacket) {
        packets::done(packets::update_write(self.kind(), *self, &mut *p, game::now()), self.kind().name().to_bytes());
    }

    pub unsafe fn spawn_write(&self, p: *mut NetPacket, is_local: bool) {
        let place = packets::done(self.of::<AbstractFields>().spawn_write(&mut *p, is_local, game::script_version()), self.label());
        self.state_write(p);
        packets::done(self.of::<AbstractFields>().spawn_write_end(&mut *p, place.unwrap_or(0)), self.label());
    }

    /// No: a packet of version 0, which ends in front of the state
    pub unsafe fn spawn_read(&self, p: *mut NetPacket) -> bool {
        let Some(Some(size)) = packets::done(self.of::<AbstractFields>().spawn_read(&mut *p), b"spawn packet") else { return false };
        self.state_read(p, size);
        true
    }

    // ---- when it is made ----

    /// Gives the object, or what a script gives instead.
    pub unsafe fn init(&self) -> *mut AbstractFields {
        match ask::<Pointer<Abstract>>(self.own_script(), c"init", NoArguments) {
            Some(it) => fields_of(it.0.cast()),
            None => self.own_init(self.kind()),
        }
    }

    pub unsafe fn own_init(&self, class: Kind) -> *mut AbstractFields {
        deeds::start(class, *self);
        if class.is(Kind::ALifeMonsterAbstract) {
            if let Some(line) = self.ini().section(b"alife").and_then(|alife| alife.line(b"terrain")) {
                terrain::read(&mut self.of::<MovementFields>().terrains, self.ini(), line.second.text());
            }
            Brain::give(*self);
        } else if class == Kind::ALifeOnlineOfflineGroup {
            Brain::give(*self);
        }
        self.address()
    }

    /// Before C++ frees it
    pub unsafe fn is_gone(&self) {
        let way = self.of::<MovementFields>();
        if self.is(Kind::ALifeOnlineOfflineGroup) {
            while let Some(first) = self.commander() {
                self.unregister_member(first);
            }
        }
        if !way.brain.is_null() {
            drop(Box::from_raw(core::mem::replace(&mut way.brain, null_mut())));
        }
    }

    // ---- questions ----

    /// Is it for the renderer of this game?
    pub unsafe fn fits_renderer(&self) -> bool {
        if !self.is(Kind::ALifeObjectHangingLamp) {
            return self.kind() != Kind::ALifeGraphPoint;
        }
        let is_any_fine = alifeObjectHangingLampIgnoreMatchConfiguration.get() != 0;
        let fits = lamp_fits(self.of::<ALifeObjectHangingLampFields>().flags);
        if fits != LampFits::Yes && is_any_fine {
            log(line!(
                b"![CSE_ALifeObjectHangingLamp::match_configuration] Hanging lamp '",
                self.label(),
                b"' has no valid render flag (R1/R2/TypeSpot). Allowing anyway."
            ));
        } else if fits == LampFits::NotSaid {
            stop(line!(b"no renderer type set for hanging-lamp ", self.label()));
        }
        is_any_fine || fits == LampFits::Yes
    }

    pub unsafe fn own_answer(&self, class: Kind, question: Question) -> bool {
        let switches = matches!(question, Question::CanSwitchOnline | Question::CanSwitchOffline);
        answer(class, *self, question, !switches || self.fits_renderer())
    }

    pub unsafe fn answer(&self, question: Question) -> bool {
        let name = match question {
            Question::UsedAiLocations => c"used_ai_locations",
            Question::CanSave => c"can_save",
            Question::CanSwitchOnline => c"can_switch_online",
            Question::CanSwitchOffline => c"can_switch_offline",
            Question::Interactive => c"interactive",
            Question::KeepSavedDataAnyway => c"keep_saved_data_anyway",
        };
        match ask(self.own_script(), name, NoArguments) {
            Some(answer) => answer,
            None => self.own_answer(self.kind(), question),
        }
    }

    /// Of a creature: team, squad and group by number
    pub unsafe fn side(&self, which: u32) -> u8 {
        let name = [c"g_team", c"g_squad", c"g_group"][which.min(2) as usize];
        ask(self.own_script(), name, NoArguments).unwrap_or_else(|| {
            let creature = self.of::<ALifeCreatureAbstractFields>();
            [creature.team, creature.squad, creature.group][which.min(2) as usize]
        })
    }

    // ---- what A-Life has it do ----

    pub unsafe fn does(&self, deed: Deed) {
        let name = match deed {
            Deed::Spawn => c"on_spawn",
            Deed::BeforeRegister => c"on_before_register",
            Deed::Register => c"on_register",
            Deed::Unregister => c"on_unregister",
            Deed::SwitchOnline => c"switch_online",
            Deed::SwitchOffline => c"switch_offline",
        };
        if !does(self.own_script(), name, NoArguments) {
            self.own_deed(self.kind(), deed);
        }
    }

    pub unsafe fn own_deed(&self, class: Kind, deed: Deed) {
        let is_squad = class == Kind::ALifeOnlineOfflineGroup;
        let is_group = class == Kind::ALifeGroupTemplate;
        match deed {
            Deed::Spawn => {
                if class.is(Kind::ALifeCreatureAbstract) {
                    let team = (!self.is(Kind::ALifeGroupAbstract)).then(|| species_team(self.of::<AbstractFields>().name.text()));
                    self.of::<ALifeCreatureAbstractFields>().spawned(team);
                }
                if class.is(Kind::ALifeMonsterBase) {
                    self.takes_item_from_birth();
                }
            }
            Deed::BeforeRegister => deeds::before_register(class, *self),
            Deed::Register => {
                self.is_registered();
                if class.is(Kind::ALifeHumanAbstract) {
                    self.choose_character(); // the kinds of places where he may go are in his profile
                }
            }
            Deed::Unregister => {
                let id = self.id();
                tell(b"_G.CSE_ALifeDynamicObject_on_unregister", f64::from(id));
                if map_marks::are_there() {
                    map_marks::remove_all_of(id);
                }
                if class.is(Kind::ALifeMonsterAbstract) {
                    crate::rules::relations::clear(id);
                    self.leave_squad();
                }
            }
            Deed::SwitchOnline => {
                if !is_group {
                    self.must_be(false);
                }
                match () {
                    () if is_squad => game::with(|host| squad::go_online(life(), self.face(), host)),
                    () if is_group => game::with(|host| group::go_online(life(), self.face(), host)),
                    () => {
                        self.of::<ALifeObjectFields>().online = true;
                        game::add_online(*self, true);
                    }
                }
            }
            Deed::SwitchOffline => {
                if !is_group {
                    self.must_be(true);
                }
                match () {
                    () if is_squad => game::with(|host| squad::go_offline(life(), self.face(), host)),
                    () if is_group => game::with(|host| group::go_offline(life(), self.face(), host)),
                    () => {
                        self.of::<ALifeObjectFields>().online = false;
                        game::remove_online(*self, true);
                        self.clear_client_data();
                    }
                }
            }
        }
    }

    unsafe fn must_be(&self, online: bool) {
        if self.of::<ALifeObjectFields>().online != online {
            stop(line!(b"An object is told to go where it is, online or offline: ", self.label()));
        }
    }

    /// `CSE_ALifeDynamicObject::on_register`
    unsafe fn is_registered(&self) {
        let mut carrier = self.id();
        let mut above = self.of::<AbstractFields>().id_parent;
        while above != NOBODY {
            carrier = above;
            match (*life()).entity(above) {
                Some(it) => above = it.of::<AbstractFields>().id_parent,
                None => break,
            }
        }
        if !(*life()).is_on_level(carrier) {
            self.clear_client_data();
        }
        tell(b"_G.CSE_ALifeDynamicObject_on_register", f64::from(self.id()));
    }

    unsafe fn takes_item_from_birth(&self) {
        let settings = Lines::over(game::settings());
        let section = Section::new(&settings, CStr::from_ptr(self.of::<AbstractFields>().name.c_text()));
        let Some(item) = deeds::item_from_birth(&section, self.random()) else { return };
        let (all, object) = (self.of::<AbstractFields>(), self.of::<ALifeObjectFields>());
        let (id, place) = (all.id, making::Place { position: all.position, vertex: object.node_id, graph: object.graph_id });
        let made = making::item(item.as_ptr(), place, id, true);
        made.of::<AbstractFields>().id_parent = id;
    }

    pub unsafe fn clear_client_data(&self) {
        if !self.answer(Question::KeepSavedDataAnyway) {
            self.of::<AbstractFields>().client_data.resize(0);
        }
    }

    // ---- is it its turn? ----

    pub unsafe fn update(&self) {
        if !does(self.own_script(), c"update", NoArguments) {
            self.own_update(self.kind());
        }
    }

    pub unsafe fn own_update(&self, class: Kind) {
        if class.is(Kind::ALifeMonsterAbstract) {
            // The phantom of a dog does nothing, but people never were one.
            let is_phantom = !class.is(Kind::ALifeHumanAbstract) && self.is(Kind::ALifePsyDogPhantom);
            if !is_phantom && is_active(*self, self.answer(Question::Interactive)) {
                Brain::update(*self);
            }
        } else if class == Kind::ALifeOnlineOfflineGroup {
            let movement = &raw mut Brain::of(*self).movement;
            game::with(|host| squad::update(life(), self.face(), movement, host));
        }
    }

    /// `need_update`. Only for those that have turns
    pub unsafe fn needs_update(&self) -> bool {
        if self.is(Kind::ALifeOnlineOfflineGroup) {
            return true;
        }
        if !self.of::<ALifeObjectFields>().direct_control || !self.answer(Question::UsedAiLocations) || self.of::<ALifeObjectFields>().online {
            return false;
        }
        !self.is(Kind::ALifeMonsterAbstract) || self.of::<ALifeCreatureAbstractFields>().health > crate::math::EPS_L
    }

    pub unsafe fn schedule(&self) {
        if self.is(Kind::ALifeSchedulable) && self.needs_update() {
            (*life()).schedule(self.id(), self.face(), &mut self.of::<ALifeSchedulableFields>().turn);
        }
    }

    pub unsafe fn unschedule(&self) {
        if self.is(Kind::ALifeSchedulable) {
            (*life()).remove(Of::Scheduled, self.id());
        }
    }

    // ---- online and offline ----

    fn is_squad(&self) -> bool {
        self.is(Kind::ALifeOnlineOfflineGroup)
    }

    fn is_group(&self) -> bool {
        self.is(Kind::ALifeGroupAbstract)
    }

    pub unsafe fn synchronize_location(&self) -> bool {
        let face = self.face();
        if self.is_squad() {
            game::with(|host| squad::synchronize(life(), face, host));
            true
        } else if self.is_group() {
            game::with(|host| group::synchronize(life(), face, host));
            true
        } else {
            game::with(|host| switching::synchronize(life(), face, host))
        }
    }

    pub unsafe fn try_online(&self) {
        let face = self.face();
        match () {
            () if self.is_squad() => game::with(|host| squad::try_online(life(), face, host)),
            () if self.is_group() => game::with(|host| group::try_online(life(), face, host)),
            () => game::with(|host| switching::try_online(life(), face, host)),
        }
    }

    pub unsafe fn try_offline(&self) {
        let face = self.face();
        match () {
            () if self.is_squad() => game::with(|host| squad::try_offline(life(), face, host)),
            () if self.is_group() => game::with(|host| group::try_offline(life(), face, host)),
            () => game::with(|host| switching::try_offline(life(), face, host)),
        }
    }

    pub unsafe fn is_redundant(&self) -> bool {
        if self.is_squad() {
            self.member_count() == 0
        } else if self.is_group() {
            self.of::<ALifeGroupAbstractFields>().members.all().is_empty()
        } else {
            self.is(Kind::ALifeMonsterAbstract) && !(self.of::<ALifeCreatureAbstractFields>().health > 0.0) && is_outdated(*self, game::time())
        }
    }

    pub unsafe fn failed_online(&self) {
        if self.is_squad() {
            for (_, member) in self.squad() {
                Entity::new(member).clear_client_data();
            }
        } else {
            self.clear_client_data();
        }
    }

    /// Those who carry things take them along.
    fn brings_things(&self) -> bool {
        self.is(Kind::ALifeTraderAbstract) || self.is(Kind::ALifeMonsterBase)
    }

    pub unsafe fn add_online(&self, update_registries: bool) {
        let (face, is_box) = (self.face(), self.is(Kind::ALifeInventoryBox));
        if is_box || self.brings_things() {
            game::with(|host| coming::children_online(life(), face, update_registries, is_box, host));
        } else if update_registries {
            self.unschedule();
            game::with(|host| switching::leave(life(), face, self.of::<ALifeObjectFields>().graph_id, false, host));
        }
        self.stands();
    }

    pub unsafe fn add_offline(&self, children: &[u16], update_registries: bool) {
        let face = self.face();
        if self.is(Kind::ALifeInventoryBox) || self.brings_things() {
            game::with(|host| coming::children_offline(life(), face, children, update_registries, host));
        } else if update_registries && self.squad_of() == NOBODY {
            // One of a squad is not registered separately: the squad has the place of the game graph.
            self.schedule();
            game::with(|host| switching::enter(life(), face, self.of::<ALifeObjectFields>().graph_id, false, host));
        }
        self.stands();
    }

    /// The way where he goes begins anew.
    unsafe fn stands(&self) {
        if self.is(Kind::ALifeMonsterAbstract) {
            Brain::of(*self).movement.places.clear();
        }
    }

    pub unsafe fn attach(&self, item: Entity, to_list: bool) {
        if !deeds::attach(*self, item, to_list) {
            stop(line!(b"Item is already inside the inventory: ", item.label()));
        }
    }

    pub unsafe fn detach(&self, item: Entity, by_alife: bool, from_list: bool) {
        if !deeds::detach(*self, item, by_alife, from_list) {
            stop(line!(b"Can't detach an item which is not on my own: ", item.label()));
        }
    }

    // ---- who he is, and what he brings along ----

    pub unsafe fn choose_character(&self) {
        xr_rs_cast_choose(self.address());
    }

    /// He has another name.
    pub unsafe fn is_named(&self, name: *const c_char) {
        let trader = self.of::<ALifeTraderAbstractFields>();
        trader.set_name(name);
        trader.translate_name();
    }

    pub unsafe fn spawn_supplies(&self) {
        if self.is(Kind::ALifeMonsterBase) {
            return;
        }
        let is_human = self.is(Kind::ALifeHumanAbstract);
        if is_human {
            // What comes with the character is first with people, and last with traders and the player.
            self.choose_character();
            making::trader_supplies(*self);
        }
        let had_ini = !self.of::<AbstractFields>().ini_file.is_null();
        if had_ini || !self.of::<AbstractFields>().ini_string.text().is_empty() {
            making::supplies(*self, self.ini());
            if !had_ini {
                drop_ini(&mut self.of::<AbstractFields>().ini_file);
            }
        }
        if self.is(Kind::ALifeTraderAbstract) && !is_human {
            making::trader_supplies(*self);
        }
    }

    // ---- who lives ----

    pub unsafe fn on_death(&self, killer: *mut AbstractFields) {
        if !does(self.own_script(), c"on_death", shown(killer, Kind::Abstract)) {
            self.own_on_death();
        }
    }

    pub unsafe fn own_on_death(&self) {
        self.of::<ALifeCreatureAbstractFields>().died(game::time_or_that_of_the_level());
    }

    /// The number of the squad that he belongs to
    pub fn squad_of(&self) -> u16 {
        if self.is(Kind::ALifeMonsterAbstract) {
            self.of::<ALifeMonsterAbstractFields>().group_id
        } else {
            NOBODY
        }
    }

    unsafe fn leave_squad(&self) {
        if let Some(squad) = life_of(Of::Squads, self.squad_of()) {
            squad.unregister_member(self.id());
        }
    }

    pub unsafe fn kill(&self) {
        self.leave_squad();
        self.of::<ALifeCreatureAbstractFields>().health = 0.0;
    }

    /// Somebody is dead, as the server says.
    pub unsafe fn has_died(&self, killer: *mut AbstractFields) {
        if self.is(Kind::ALifeCreatureAbstract) {
            self.on_death(killer);
        }
        self.leave_squad();
    }

    /// Where he is shown on the map, on the way between two places
    pub unsafe fn place_on_map(&self) -> Vec3 {
        // One that was made but never registered has no brain yet.
        if self.is(Kind::ALifeMonsterAbstract) && !self.of::<MovementFields>().brain.is_null() {
            let movement = &raw const Brain::of(*self).movement;
            game::with(|host| Ok(crate::alife::travel::position_on_the_way(life(), self.face(), movement, host)))
        } else {
            self.of::<AbstractFields>().position
        }
    }

    // ---- terrains: only a script does something ----

    pub unsafe fn is_enabled(&self, npc: *mut AbstractFields) -> bool {
        ask(self.own_script(), c"enabled", shown(npc, Kind::ALifeMonsterAbstract)).unwrap_or(false)
    }

    pub unsafe fn suitability(&self, npc: *mut AbstractFields) -> f32 {
        ask(self.own_script(), c"suitable", shown(npc, Kind::ALifeMonsterAbstract)).unwrap_or(0.0)
    }

    pub unsafe fn register_npc(&self, npc: *mut AbstractFields) {
        does(self.own_script(), c"register_npc", shown(npc, Kind::ALifeMonsterAbstract));
    }

    pub unsafe fn task(&self, npc: *mut AbstractFields) -> *const Task {
        ask(self.own_script(), c"task", shown(npc, Kind::ALifeMonsterAbstract)).map_or(null(), |task: Pointer<Task>| task.0)
    }

    // ---- squads ----

    /// Who belongs to it, now. One that was read from a save is null until [`Entity::is_loaded`].
    pub unsafe fn squad(&self) -> Vec<(u16, *mut AbstractFields)> {
        Brain::of(*self).members.iter().map(|(&id, &it)| (id, it)).collect()
    }

    pub unsafe fn commander(&self) -> Option<u16> {
        let way = self.of::<MovementFields>();
        if way.brain.is_null() {
            None
        } else {
            (*way.brain).members.keys().next().copied()
        }
    }

    pub unsafe fn current_task(&self) -> *const Task {
        ask(self.own_script(), c"get_current_task", NoArguments).map_or(null(), |task: Pointer<Task>| task.0)
    }

    pub unsafe fn register_member(&self, id: u16) {
        let member = (*life()).objects.face(id);
        game::with(|host| squad::add_member(life(), self.face(), member, host));
    }

    pub unsafe fn unregister_member(&self, id: u16) {
        let Some(member) = Brain::of(*self).members.get(&id).copied() else { return };
        if !member.is_null() {
            let member = Entity::new(member);
            member.of::<ALifeMonsterAbstractFields>().group_id = NOBODY;
            game::with(|host| switching::place(life(), member.face(), host));
            member.schedule();
        }
        let brain = Brain::of(*self);
        brain.members.remove(&id);
        if brain.members.is_empty() {
            self.of::<ALifeObjectFields>().flags &= !USED_AI_LOCATIONS;
        }
    }

    /// `on_after_game_load`: everybody is there now.
    pub unsafe fn is_loaded(&self) {
        let ids = self.squad();
        Brain::of(*self).members.clear();
        for (id, _) in ids {
            self.register_member(id);
        }
    }

    pub unsafe fn add_location_type(&self, mask: *const c_char) {
        for one in [self.address()].into_iter().chain(self.squad().into_iter().map(|(_, member)| member)) {
            terrain::add_line(&mut Entity::new(one).of::<MovementFields>().terrains, CStr::from_ptr(mask).to_bytes());
        }
    }

    pub unsafe fn clear_location_types(&self) {
        for one in [self.address()].into_iter().chain(self.squad().into_iter().map(|(_, member)| member)) {
            Entity::new(one).of::<MovementFields>().terrains.resize(0);
        }
    }

    pub unsafe fn force_position(&self, position: Vec3) {
        let vertex = here::level(|graph, _| graph.vertex_id(position)).unwrap_or(u32::MAX);
        self.of::<AbstractFields>().position = position;
        self.of::<ALifeObjectFields>().node_id = vertex;
        let from = self.of::<ALifeObjectFields>().graph_id;
        game::with(|host| match host.place_of(vertex) {
            Some((to, _)) if to != from => switching::change_place(life(), self.face(), from, to, host),
            _ => Ok(()),
        });
    }
}

impl ALifeTraderAbstractFields {
    pub fn set_name(&mut self, to: *const c_char) {
        set_text(&mut self.own_name, to);
    }

    pub fn translate_name(&mut self) {
        // SAFETY: a text of the object
        let name = translated(self.own_name.c_str().unwrap_or_default());
        set_text(&mut self.shown_name, name.as_ptr());
    }
}

/// The other way round is [`Entity::face`].
pub fn fields_of(face: Face) -> *mut AbstractFields {
    face.cast()
}
