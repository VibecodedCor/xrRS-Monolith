//! What happens to everybody who can die, from the first moment to the last, and in which order: comes into the world, is
//! hit, dies, changes sides and goes. Port of `CEntity` and `CEntityAlive` (`src/xrGame/Entity.cpp`, `entity_alive.cpp`).
//!
//! Scripts take part in most of it and may do anything to the same body meanwhile, so no [`Being`] is borrowed over a question.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::traces::{self, World};
use super::{health_after, hit_from, Being, Move, Part};
use crate::scripts::listeners::Event;
use crate::alife;
use crate::condition::{read_immunities, Condition};
use crate::configs::log;
use crate::crews;
use crate::engine_core::configs::{config_of, settings};
use crate::engine_device::data;
use crate::entities::fields::{ALifeCreatureAbstractFields, Entity};
use crate::entities::kinds::Kind;
use crate::game_object::body as thing;
use crate::graphics::hands as models;
use crate::hit::{self, kind, pass_time, Blow, Hit, Life, Subject, Wound, NO_BONE};
use crate::items::bag::HELMET_SLOT;
use crate::items::small;
use crate::math::random::Random;
use crate::object::{Kind as Is, Object};
use crate::physics::mover::Mover;
use crate::physics::walker::{xr_rs_mover_look_down, xr_rs_mover_set_material, xr_rs_mover_tell_ground};
use crate::player::{is_god, Player};
use crate::ragdoll::body::xr_rs_body_die;
use crate::reactions::bone_effects::xr_rs_bone_effects_load;
use crate::rules::relations::{people, xr_rs_people_goodwill, By};
use crate::scripts::calls::Function;
use crate::stalkers::face::Stalker;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::owners::{given, Carrier};
use crate::scripts::records::Hit as Told;
use crate::weather_config::Section;
use crate::whole::{config, everybody, Struck};
use crate::world_things::{self, Scale};
use crate::{materials, materials::Meeting};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// The killer who is meant if there is none
const NOBODY: u16 = u16::MAX;
/// The game is for one player, who is on the server too: `OnServer`.
const ON_SERVER: bool = true;
/// `OUTFIT_SLOT` and the other: what is worn over the skin
const WORN: [u16; 2] = [7, HELMET_SLOT];
/// `eDeath`, `eActorBeforeDeath`: what scripts hear of
/// `STYPE_REACTTOSOUND`
const HEARS: u32 = 1 << 4;

mod event {
    pub const DIES: u16 = 6;
    pub const FORGETS_KILLER: u16 = 7;
}

/// One who can die, a `CEntity`, with everything that is owned here of it. Others change it too, whenever they are asked something.
#[derive(Clone, Copy)]
pub struct Body {
    pub it: Object,
    pub being: *mut Being,
    pub condition: *mut Condition,
}

impl Body {
    /// For as long as nobody is asked
    #[allow(clippy::mut_from_ref)]
    pub(crate) fn being(&self) -> &mut Being {
        // SAFETY: both live as long as the entity, and C++ waits.
        unsafe { &mut *self.being }
    }

    fn set_health(&self, health: f32) {
        unsafe { (*self.condition).health = health }
    }

    fn health(&self) -> f32 {
        unsafe { (*self.condition).health }
    }

    pub fn is_alive(&self) -> bool {
        self.health() > 0.0
    }

    /// Is it the player?
    unsafe fn is_played(&self) -> bool {
        everybody().player().is_some_and(|player| player.id() == self.it.id())
    }

    /// Is it a `CEntityAlive`? It has wounds, hears and is of a species. The others are cars and the helicopter.
    fn is_creature(&self) -> bool {
        self.it.is(Is::EntityAlive)
    }

    // ---- what its section says ----

    /// `Load`
    pub unsafe fn reads(&self, section: &CStr) {
        self.it.show(false);
        let own = config();
        let from = Section::new(&own, section);
        self.being().read(Part::Teams, &from);
        if !self.is_creature() {
            return;
        }
        (*self.condition).read_of(&from);
        if let Some(name) = from.ask_name(c"immunities_sect", true) {
            read_immunities(&from.other(name), false, &mut (*self.condition).immunities);
        }
        self.being().read(Part::Food, &from);
        traces::read_once(&own);
        self.being().species = from.ask_text(c"species", true).and_then(|name| people().find(By::Species, name)).unwrap_or(-1);
    }

    /// `reload`
    pub unsafe fn reads_again(&self, section: &CStr) {
        self.being().scale = world_things::read_named(self.it, Some(settings()), section, c"damage");
        if self.is_creature() {
            self.being().read(Part::Types, &Section::new(&config(), section));
        }
    }

    /// How much hits do to its bones, from settings of its own, a `CInifile`
    pub unsafe fn reads_damage(&self, own: *mut c_void, section: &CStr) {
        self.being().scale = world_things::read_named(self.it, config_of(own.cast_const().cast()).as_ref(), section, c"damage");
    }

    /// What its model says of itself
    unsafe fn reads_model(&self) {
        let look = self.it.visual();
        let bones = if look.is_null() { return } else { models::bones(look.cast()) };
        let own = if bones.is_null() { null_mut() } else { models::settings(bones) };
        if own.is_null() {
            return;
        }
        let own = &*config_of(own.cast_const().cast());
        if own.section(b"damage_section").is_some() {
            let all = config();
            let name = Section::new(&all, c"damage_section").ask_text(c"damage", true).unwrap_or_default();
            self.being().scale = world_things::read(self.it, Some(own), name);
        }
        xr_rs_bone_effects_load(self.it.effects(), bones, own);
    }

    // ---- from its first moment to its last ----

    /// `net_Spawn`. False if it can't come. `record` is its `CSE_Abstract`.
    pub unsafe fn comes(&self, record: *mut c_void) -> bool {
        if !self.is_creature() {
            return self.comes_as_body(record);
        }
        (*self.condition).begin_again();
        let comes = self.comes_as_body(record);
        // It came with its wounds.
        traces::begin(&World::of(self.it), &mut *self.condition);
        comes
    }

    unsafe fn comes_as_body(&self, record: *mut c_void) -> bool {
        self.being().begin();
        let known = Entity::new(record.cast());
        if known.is(Kind::ALifeCreatureAbstract) {
            self.comes_as_creature(&known);
        } else {
            self.set_health(1.0);
            let is_other = [Kind::ALifeCar, Kind::ALifeTrader, Kind::ALifeHelicopter].into_iter().any(|kind| known.is(kind));
            assert!(is_other, "Invalid entity (no inheritance from CSE_CreatureAbstract, CSE_ALifeItemCar and CSE_ALifeTrader and CSE_ALifeHelicopter)!");
            self.set_team([0; 3]);
        }
        if self.is_alive() {
            self.being().is_member = true;
            self.joins();
            self.is_counted();
        }
        if !self.is_alive() && known.is(Kind::ALifeCreatureAbstract) {
            self.being().die((*data()).time.global_ms, known.of::<ALifeCreatureAbstractFields>().game_death_time);
        }
        let comes = thing::comes(self.it, record);
        if comes {
            self.reads_model();
        }
        comes
    }

    unsafe fn comes_as_creature(&self, known: &Entity) {
        let creature = known.of::<ALifeCreatureAbstractFields>();
        self.set_health(creature.health);
        if !self.being().take_killer(creature.killer_id, self.is_alive()) {
            let of = &*known.address();
            let name = if of.name_replace.is_null() { c"" } else { CStr::from_ptr(of.name_replace) };
            let says = format!("][{}] has a killer [{}] and is not dead", of.id, creature.killer_id);
            log(&[b"!server entity [", name.to_bytes(), says.as_bytes()].concat());
        }
        self.set_team([creature.team, creature.squad, creature.group].map(i32::from));
        if known.is(Kind::ALifeMonsterBase) {
            let team = people().team(By::Species, self.being().species);
            self.being().take_species(team.into());
        }
    }

    fn set_team(&self, [team, squad, group]: [i32; 3]) {
        let being = self.being();
        (being.team, being.squad, being.group) = (team, squad, group);
    }

    // ---- its group ----

    fn group(&self) -> crews::Place {
        let being = self.being();
        [being.team, being.squad, being.group]
    }

    unsafe fn joins(&self) {
        crews::join(self.it, self.group());
    }

    unsafe fn is_counted(&self) {
        crews::count_in(self.group());
    }

    unsafe fn leaves_group(&self) {
        crews::leave(self.it, self.group());
    }

    /// `net_Destroy`, and a part of `Die`
    pub unsafe fn leaves(&self) {
        if self.being().leave() {
            self.leaves_group();
        }
    }

    /// `net_Destroy`
    pub unsafe fn goes(&self) {
        self.leaves();
        thing::goes(self.it);
    }

    /// Of `net_Relcase`: that one is no more.
    pub unsafe fn forgets(&self, other: Option<Object>) {
        if (*self.condition).last_hitter == other {
            ((*self.condition).last_hitter, (*self.condition).last_hitter_id) = (Some(self.it), self.it.id());
        }
    }

    /// `Die`
    pub unsafe fn dies(&self, who: Option<Object>) {
        if self.is_creature() { self.falls(who) } else { self.is_dead_now() }
    }

    unsafe fn is_dead_now(&self) {
        if !self.being().was_dead() {
            self.being().dies_now();
        }
        self.set_health(-1.0);
        self.leaves();
    }

    /// `CalcCondition`: what a hit costs it
    unsafe fn pays(&self, hit: f32) -> f32 {
        if self.is_creature() {
            self.lives_through();
            return (*self.condition).body.health_lost;
        }
        self.loses(hit);
        hit
    }

    /// The same of one without wounds
    pub unsafe fn loses(&self, hit: f32) {
        loses(&mut *self.condition, hit, self.it.is_local());
    }

    /// `HitScale`
    pub unsafe fn scale(&self, bone: u16, is_aimed: bool) -> Scale {
        let usual = self.being().scale;
        usual.on(self.it, bone, is_aimed)
    }

    /// `Hit`
    pub unsafe fn is_hit(&self, hit: *mut Blow) {
        if self.is_creature() { self.is_struck(&*hit) } else { self.is_harmed(hit) }
    }

    unsafe fn is_harmed(&self, hit: *mut Blow) {
        let mut blow = Struck { hit, from: hit_from(&self.it.place(), (*hit).dir), lost: 0.0 };
        blow.lost = self.pays((*hit).power);
        if (*hit).bone != NO_BONE {
            self.it.feels(&blow);
        }
        if self.being().has_to_die(self.it.is_local(), self.is_alive(), true) {
            self.is_killed((*hit).who_id, false);
        }
        thing::is_hit(self.it, hit);
    }

    /// `KillEntity`. Scripts are asked before the player dies, unless he dies `anyway`.
    pub unsafe fn is_killed(&self, who: u16, anyway: bool) {
        if !anyway && self.is_played() {
            // To kill the player, a script calls db.actor:kill(level:object_by_id(who), true) in actor_before_death. Then
            // everything is destroyed as it should.
            if let Some(player) = Player::of(self.it) {
                player.gets_out(false);
            }
            self.it.tell(Event::ActorBeforeDeath, (f64::from(who),));
            return;
        }
        self.being().killer = who;
        self.being().dies_now();
        if !self.it.goes() {
            self.it.send_event(event::DIES, |packet| {
                let _ = packet.w_u16(who).and_then(|()| packet.w_u32(0));
            });
        }
    }

    unsafe fn tell_killer(&self, who: u16) {
        self.it.send_event(event::FORGETS_KILLER, |packet| {
            let _ = packet.w_u16(who);
        });
    }

    /// Of `shedule_Update`
    pub unsafe fn ages(&self) {
        if self.being().forget_killer(self.it.goes(), self.is_alive(), (*data()).time.global_ms) {
            self.tell_killer(NOBODY);
        }
        if self.is_creature() {
            self.lives_on();
        }
    }

    /// Is it dead, and does it know?
    pub fn is_known_dead(&self) -> bool {
        self.being().was_dead()
    }

    /// `ChangeTeam`
    pub unsafe fn changes_team(&self, team: [i32; 3]) {
        let [to, squad, group] = team;
        if self.being().change_team(to, squad, group) == Move::Lists {
            self.it.changes_squad(false);
            self.leaves_group();
            self.set_team(team);
            self.joins();
            self.it.changes_squad(true);
        }
    }
}

impl Being {
    /// `set_death_time`
    pub unsafe fn dies_now(&mut self) {
        self.die((*data()).time.global_ms, everybody().world_time());
    }
}

/// `CalcCondition` of one without wounds
pub fn loses(condition: &mut Condition, hit: f32, is_local: bool) {
    if is_local && condition.health > 0.0 {
        condition.health = health_after(condition.health, hit);
    }
}

/// Whoever is hit or wears down, as [`hit`] asks
struct Suffering {
    who: Body,
    /// Null: only time passes.
    blow: *mut Blow,
}

impl Life for Suffering {
    /// `HitOutfitEffect`
    fn armor(&mut self, power: f32, add_wound: bool) -> (f32, bool) {
        // SAFETY: what it wears stays on while it is hit.
        unsafe {
            let Some(person) = Carrier::of(self.who.it) else { return (power, add_wound) };
            let Blow { bone, armor_piercing, kind, .. } = *self.blow;
            let worn = WORN.map(|slot| person.bag().in_slot(slot)).into_iter().filter(|it| it.is_there());
            (worn.fold(power, |power, it| small::stops(it.object(), power, bone as i16, armor_piercing, kind)), add_wound)
        }
    }

    fn before(&mut self, power: f32, part: f32) -> (f32, u32) {
        let part = if part > 0.0 { part } else { 1.0 };
        // SAFETY: a script may do anything to the hit, but it stays there.
        unsafe {
            let Some(script) = Function::find_for::<()>(b"_G.CBeforeHitAfterCalcs") else { return (power, (*self.blow).kind) };
            let mut told = Told::of(&*self.blow, (*self.blow).who.map_or(null_mut(), |who| who.for_scripts().0));
            told.set_power(power * part);
            script.call((Pointer(&raw mut told), self.who.it.for_scripts(), f64::from((*self.blow).bone)));
            told.set_power(told.power() / part);
            told.give_back(&mut *self.blow);
            let who = given(told.draftsman).ok().and_then(|who| Object::new(who.cast()));
            (*self.blow).who = who;
            (*self.blow).who_id = who.map_or(NOBODY, Object::id);
            (told.power(), (*self.blow).kind)
        }
    }

    fn random(&mut self) -> &mut Random {
        unsafe { &mut *everybody().random_unlocked() }
    }

    fn losing(&mut self, _: u32, _: f32) {}
}

/// Of a `CEntityAlive`, which is a `CEntity` too
impl Body {
    fn suffers(&self, blow: *mut Blow) -> Suffering {
        Suffering { who: *self, blow }
    }

    /// `UpdateCondition`
    unsafe fn lives_through(&self) {
        if (*self.condition).player.is_some() {
            Player::of(self.it).expect("only the player has it").lives(); // it comes back to `wears_down`
        } else {
            self.wears_down(false);
        }
    }

    pub unsafe fn wears_down(&self, asleep: bool) {
        hit::update(&mut Subject::new(self.condition, ON_SERVER, asleep), &mut self.suffers(null_mut()), (*data()).time.global);
    }

    unsafe fn lives_on(&self) {
        pass_time(&mut (*self.condition).body, alife::game::time_of_the_level());
        self.lives_through();
        traces::go_on(&World::of(self.it), &mut *self.condition, (*data()).time.global);
        (*self.condition).keep_wounds(|wound| wound.healed == 0);
        if self.being().has_to_die(self.it.is_local(), self.is_alive(), false) {
            // Whoever hit it last, or itself
            let Condition { last_hitter, last_hitter_id, .. } = *self.condition;
            self.is_killed(if last_hitter.is_some() { last_hitter_id } else { self.it.id() }, false);
        }
    }

    /// `ConditionHit`: the wound that a hit made or made worse, or null
    unsafe fn takes(&self, blow: *mut Blow) -> *mut Wound {
        if (*self.condition).player.is_some() && is_god() {
            return null_mut();
        }
        let who = (*blow).who;
        ((*self.condition).last_hitter, (*self.condition).last_hitter_id) = (who, who.map_or(0, Object::id));
        let Blow { power, kind, bone, add_wound, .. } = *blow;
        let strike = Hit { power, kind, bone: bone.into(), add_wound: add_wound.into() };
        hit::hit(&mut Subject::new(self.condition, ON_SERVER, false), &mut self.suffers(blow), &strike).expect("unknown hit type")
    }

    unsafe fn is_struck(&self, hit: &Blow) {
        let mut hit = *hit;
        if hit.kind == kind::WOUND_2 {
            hit.kind = kind::WOUND;
        }
        let hit = &raw mut hit;
        let scale = self.scale((*hit).bone, (*hit).is_aimed);
        let body = &raw mut (*self.condition).body;
        ((*body).hit_bone_scale, (*body).wound_bone_scale) = (scale.hit, scale.wound);
        let wound = self.takes(hit);
        traces::hit(&World::of(self.it), wound.as_mut(), &*hit);
        (*body).delta_time = 0.0;
        self.is_harmed(hit);
        if self.is_alive() {
            self.it.blame((*hit).who, Some((*hit).power));
        }
    }

    unsafe fn falls(&self, who: Option<Object>) {
        self.it.blame(who, None);
        self.is_dead_now();
        self.it.tell_death(who.filter(|who| who.is(Is::GameObject)));
        if !self.it.goes() {
            // The killer can be gone, or away from the level.
            self.tell_killer(who.map_or(self.being().killer, Object::id));
        }
        self.it.set_in_tree(HEARS, false);
        let support = self.it.support();
        if !support.is_null() {
            xr_rs_body_die(support.cast(), true);
        }
    }

    // ---- others and the ground ----

    /// `tfGetRelationType`: what its species thinks of another one, an `ALife::ERelationType`
    pub fn relation(&self, other: &Body) -> i32 {
        super::relation(xr_rs_people_goodwill(By::Species, self.being().species, other.being().species))
    }

    /// `read_material`: what its body is made of
    pub unsafe fn reads_material(&self, section: &CStr) {
        self.being().material = materials::index_of(Section::new(&config(), section).text(c"material"));
    }

    unsafe fn mover<'a>(&self) -> &'a mut Mover {
        &mut *(*self.it.support()).mover
    }

    /// `begin_on_ground`: when it comes into the world
    pub unsafe fn begins_on_ground(&self) {
        self.being().ground = materials::index_of(b"default");
        // The steps of mutants are the same on any ground.
        if !self.it.is(Is::BaseMonster) {
            xr_rs_mover_tell_ground(self.mover(), &raw mut (*self.being).ground);
        }
        xr_rs_mover_set_material(self.mover(), self.being().material);
    }

    /// `look_at_ground`: what its feet and what is under them are together. Null: nothing
    pub unsafe fn looks_at_ground(&self) -> *const Meeting {
        xr_rs_mover_look_down(self.mover());
        materials::xr_rs_materials_meet(self.being().material, self.being().ground)
    }
}
