//! What a mutant asks of the world around it, and has its body, its voice, its ways and the scripts do. Each in one place, by what it is
//! about. The player is in [`super::person`].

use super::mind::{xr_rs_beast_may_drag, Grips};
use super::orders::map_point_of;
use super::*;
use crate::alife::{game::{life, life_of}, life::List as Of};
use crate::common_npc::{feels, Npc};
use crate::configs::log;
use crate::crews::{self, choices::choose};
use crate::engine_device;
use crate::entities::brain::Brain;
use crate::entities::fields::{ALifeMonsterAbstractFields, ALifeMonsterBaseFields, AbstractFields, Entity};
use crate::entities::kinds::Kind as Record;
use crate::game_settings::{g_telekinetic_objects_include_corpses, poltergeist_spawn_corpse_on_death};
use crate::game_sound::voices::{Delays, Lesson};
use crate::graphics::settings::{ps_r2_heatvision, ps_ssfx_grass_interactive};
use crate::grass::xr_rs_grass_blast;
use crate::items::bag::Carried;
use crate::items::carried::IS_FOR_A_QUEST;
use crate::items::owner::Owner;
use crate::navigation::journey::Goal;
use crate::navigation::movement::*;
use crate::navigation::zones_ffi::{xr_rs_zone_is_listed, xr_rs_zones_here};
use crate::npc_memory::game::relation;
use crate::npc_memory::mind::World;
use crate::object::Kind as Sort;
use crate::physics::hands;
use crate::physics::mover::{xr_rs_mover_would_get, Mover};
use crate::physics::shells::xr_rs_ph_shell_place;
use crate::physics::walker::*;
use crate::ragdoll::body::xr_rs_body_leave;
use crate::ragdoll::support::*;
use crate::reactions::bone_effects::{self, xr_rs_bone_effects_start_along, xr_rs_effect_on_bone, Player as Shows};
use crate::reactions::shown::burst;
use crate::reactions::walking::{xr_rs_walker_goes, xr_rs_walker_read, xr_rs_walker_starts};
use crate::rules::living::Living;
use crate::rules::relations::{xr_rs_people_name, By};
use crate::scripts::orders::Move;
use crate::scripts::ordered::{self, Ordered};
use crate::senses::{self, Feels, Touching};
use crate::the_level;
use crate::whole::{everybody, lines_of_config};

use crate::zones::restrictor::{Restrictor, NOBODY as KEEPS_NOBODY};

/// What it has besides itself. It is there as long as the mutant.
pub(in crate::mutants) struct Links {
    pub(super) npc: &'static Npc,
    body: *mut Support,
}

/// The world, for all mutants
#[derive(Clone, Copy)]
pub(in crate::mutants) struct Game;

pub(in crate::mutants) fn game() -> Game {
    Game
}

impl Game {
    pub fn now(self) -> u32 {
        // SAFETY: the engine has it from the start.
        unsafe { (*engine_device::data()).time.global_ms }
    }

    pub fn frame(self) -> u32 {
        // SAFETY: as above
        unsafe { (*engine_device::data()).frame }
    }

    /// From the level to the screen
    pub fn view(self) -> &'static Matrix {
        // SAFETY: as above. It changes between the frames.
        unsafe { &(*engine_device::data()).numbers.full }
    }

    /// `::Random`
    pub fn random(self) -> &'static Shared {
        everybody().random()
    }

    pub fn lifts_corpses(self) -> bool {
        g_telekinetic_objects_include_corpses.get() != 0
    }

    /// Those who die as poltergeists leave a corpse.
    pub(super) fn ghosts_leave_corpses(self) -> bool {
        poltergeist_spawn_corpse_on_death.get() != 0
    }

    pub(super) fn sees_heat(self) -> bool {
        ps_r2_heatvision.get() > 0
    }

    /// `set_collision_hit_callback`: the next thing that is hit by one that flies counts as hit by that mutant, or as usual.
    pub unsafe fn hits(self, thing: Object, by: Option<Object>, how: &Hits) {
        match (by, how) {
            (None, _) | (_, Hits::Usually) => xr_rs_mover_thrown_by(thing, None, None),
            (Some(_), Hits::ForMe) => xr_rs_mover_thrown_by(thing, by, None),
            (Some(_), Hits::Hurts(damage)) => xr_rs_mover_thrown_by(thing, by, Some(damage)),
        }
    }

    // ---- others

    /// Null if it is no mutant
    pub(super) unsafe fn beast(self, who: Who) -> *const Beast {
        Object::new(who.cast_mut()).and_then(Object::whole::<Beast>).map_or(null(), |beast| beast.cast_const())
    }

    pub(in crate::mutants) unsafe fn life_of(self, who: Who) -> Option<Life> {
        let who = Object::new(who.cast_mut()).filter(|who| who.is(Sort::EntityAlive))?;
        Some(Life { being: (&raw const *crews::being(who)).cast_mut(), condition: crews::condition(who) })
    }

    /// The player, or null
    pub(in crate::mutants) unsafe fn actor(self) -> Who {
        everybody().player().map_or(null(), |player| player.address().cast_const())
    }

    /// False if that one has no memory
    pub(super) unsafe fn sees(self, who: Who, whom: Who, right_now: bool) -> bool {
        let mind = Object::new(who.cast_mut()).and_then(crews::mind);
        mind.is_some_and(|mind| mind.sees(whom as usize, right_now, World::of(mind)))
    }

    /// `ALife::ERelationType`
    pub(super) unsafe fn relation(self, me: Object, who: Who) -> u32 {
        relation(me, Object::new(who.cast_mut()).expect("somebody"))
    }

    pub(super) unsafe fn is_useful(self, me: Object, who: Who) -> bool {
        let mind = crews::mind(me).expect("a mutant remembers");
        Npc::of(me).is_some_and(|me| me.nature().minds_enemy(object(who))) && mind.is_useful_enemy(who as usize, World::of(mind))
    }

    /// Where somebody looks from, and how far
    pub(super) unsafe fn eyes(self, who: Who) -> Eyes {
        let who = object(who);
        if who.is(Sort::Actor) {
            return person::eyes(who);
        }
        let Some(npc) = Npc::of(who) else {
            // `CPhantom` and others that never look
            let (yaw, pitch, _) = who.place().hpb();
            return Eyes { place: who.position(), yaw, pitch, fov: 150.0, range: 30.0 };
        };
        // A stalker looks where his head is turned.
        let is_person = npc.nature().sort() == crate::rules::living::Sort::Person;
        let turned = (*if is_person { npc.head() } else { (*npc.movement).body() }).current;
        let present = &*npc.present;
        Eyes { place: who.position(), yaw: turned.yaw, pitch: turned.pitch, fov: present.eye_fov.get(), range: present.eye_range.get() }
    }

    /// What scripts have for somebody. Null for those who are not there
    pub(super) unsafe fn face(self, who: Who) -> *mut GameObject {
        Object::new(who.cast_mut()).filter(|who| !who.goes()).map_or(null_mut(), |who| who.for_scripts().0)
    }

    pub(super) unsafe fn is_for_quest(self, what: Object) -> bool {
        {
            let item = Carried::of(what);
            item.is_there() && item.is(IS_FOR_A_QUEST)
        }
    }

    pub(super) fn log(self, line: &str) {
        log(line.as_bytes());
    }

    /// The line `n` of a section, if there are so many
    pub(super) unsafe fn line(self, section: *const c_char, n: u32) -> Option<(*const c_char, *const c_char)> {
        let section = lines_of_config().section(text(section).to_bytes()).expect("a section of the config");
        section.lines().get(n as usize).map(|line| (line.first.c_text(), line.second.c_text()))
    }

    // ---- grass and particles

    /// Grass bends away from there.
    pub(super) unsafe fn bends_grass(self, by: Object, at: Vec3, dir: Vec3, speed: f32, radius: f32) {
        let [_, _, _, strength] = ps_ssfx_grass_interactive.get();
        xr_rs_grass_blast(by.id(), &at, &dir, 1.33, speed, strength, radius);
    }

    /// Particles on a body, until they are over
    pub(super) unsafe fn starts_particles(self, on: Object, name: *const c_char, dir: Vec3) {
        if let Some(player) = Shows::of(on) {
            xr_rs_bone_effects_start_along(player, name, u16::MAX, &dir, on.id(), u32::MAX);
        }
    }

    pub(super) unsafe fn stops_particles(self, on: Object, name: *const c_char) {
        bone_effects::hide(on, text(name));
    }

    // ---- the game that goes on without the level

    fn has_alife(self) -> bool {
        !life().is_null()
    }

    /// What the simulation knows of it
    unsafe fn record(self, who: Object) -> Option<Entity<'static>> {
        if self.has_alife() { life_of(Of::Objects, who.id()) } else { None }
    }

    pub(super) unsafe fn is_known(self, who: Object) -> bool {
        self.record(who).is_some()
    }
}

unsafe extern "C-unwind" fn may_drag(grips: *const c_void, bone: u16) -> bool {
    xr_rs_beast_may_drag(&*grips.cast(), bone)
}

impl Feels for Beast {
    fn touching(&self) -> &Touching {
        &self.touched
    }
    unsafe fn would_touch(&self, thing: Object) -> bool {
        self.touches_one(thing.address());
        feels(self.npc(), thing.address(), 0.0)
    }
}

/// Its body, its voice and so on are as old as it is.
impl Beast {
    /// `_construct`: before anything else
    pub(crate) unsafe fn is_linked(&'static self, npc: &'static Npc) {
        self.being.set(npc.being);
        self.condition.set(npc.condition);
        self.zones.set((*npc.movement).npc());
        self.memory.set(npc.mind);
        self.present.set(npc.present);
        self.panic.set(Living::panics(npc.living));
        let movement = &*npc.movement;
        crate::mutants::controls::ffi::xr_rs_mutant_controls_body(&self.controls, movement.body().cast(), movement.journey());
        assert!(self.links.set(Links { npc, body: crate::ragdoll::support::of(self.object) }).is_ok(), "a mutant is made once");
        npc.is_a(self);
        movement.takes_habits(self);
        self.walker.has_feet(self);
        senses::listens(self);
    }

    fn links(&self) -> &Links {
        self.links.get().expect("a mutant that is made")
    }

    pub(super) fn npc(&self) -> &Npc {
        // SAFETY: of these: see above
        unsafe { &*self.links().npc }
    }

    /// `CStepManager::update`: the footsteps that nobody sees through
    pub(super) unsafe fn walks(&self) {
        xr_rs_walker_goes(&self.walker, false);
    }

    fn body(&self) -> *mut Support {
        self.links().body
    }

    fn mover(&self) -> *mut Mover {
        unsafe { (*self.body()).mover }
    }

    pub(super) fn movement(&self) -> &Movement {
        unsafe { &*self.npc().movement }
    }

    fn living(&self) -> &Living {
        unsafe { &*self.npc().living }
    }

    pub(super) fn orders(&self) -> &Ordered {
        unsafe { &*self.npc().orders }
    }

    // ---- scripts

    /// `GetScriptControl`
    pub(super) unsafe fn is_scripted(&self) -> bool {
        ordered::xr_rs_ordered_is_controlled(self.orders())
    }

    /// `ProcessScripts`
    pub(crate) unsafe fn obeys_scripts(&self) {
        if self.hears_scripts() {
            self.orders().obey();
            self.heard_scripts();
        }
    }

    pub(super) unsafe fn lets_scripts_take(&self, may: bool) {
        ordered::xr_rs_ordered_let_take(self.orders(), may);
    }

    pub(super) unsafe fn tells_of_sound(&self, who: Who, kind: u32, at: Vec3, power: f32) {
        ordered::xr_rs_ordered_hear(self.orders(), Object::new(who.cast_mut()), kind as i32, &at, power);
    }

    pub(super) unsafe fn tells_of_hit(&self, who: Who, amount: f32, dir: Vec3, bone: i16) {
        self.object.tell_hit(&Harmed { who: Object::new(who.cast_mut()), power: amount, dir, bone: bone as u16, ..Harmed::NONE });
    }

    // ---- its voice

    /// `ESoundTypes` of mutants, and how long it is silent afterwards at most, in milliseconds
    pub(super) unsafe fn says(&self, sound: u32, silent_for: u32) {
        (*self.npc().talker).say(sound, u32::MAX, &Delays { max_start: 0, min_start: 0, max_stop: silent_for, min_stop: 0 });
    }

    pub(super) unsafe fn learns_sound(&self, id: u32, lesson: &Lesson) {
        (*self.npc().talker).add(id, lesson);
    }

    // ---- its body

    /// Of its body, or below 0 if that does not move by itself
    pub(super) unsafe fn body_speed(&self) -> f32 {
        let mover = self.mover();
        if xr_rs_mover_is_awake(mover) { crate::math::scalar::clamp(Mover::speed_ahead(mover), 0.0, 15.0) } else { -1.0 }
    }

    pub(super) unsafe fn velocity(&self) -> Vec3 {
        Mover::own_speed(self.mover())
    }

    /// `SetAirControlFactor`
    pub(super) unsafe fn steers_in_air(&self, factor: f32) {
        xr_rs_mover_set_air_control(&mut *self.mover(), factor);
    }

    /// The time of the jump there that needs the least speed
    pub(super) unsafe fn leap_time(&self, to: &Vec3) -> f32 {
        xr_rs_mover_time_to(self.mover(), to)
    }

    pub(super) unsafe fn leaps(&self, to: &Vec3, time: f32) {
        xr_rs_mover_leap_to(self.mover(), to, time);
    }

    /// `PHReleaseObject`
    pub(super) unsafe fn lets_go(&self) {
        xr_rs_mover_let_go(self.mover());
    }

    pub(super) unsafe fn is_gripping(&self) -> bool {
        Mover::is_loaded(self.mover())
    }

    /// By the bone of that name. Does it hold them?
    pub(super) unsafe fn captures(&self, whom: Who, bone: *const c_char) -> bool {
        let whom = object(whom);
        let bones = bones(whom);
        if bones.is_null() {
            return false;
        }
        xr_rs_mover_carry_bone(self.mover(), Some(whom), models::find(bones, bone));
        xr_rs_mover_holds(self.mover())
    }

    /// By one of these bones, or by any
    pub(super) unsafe fn grips(&self, corpse: Who, grips: Option<&Grips>) -> bool {
        let mover = self.mover();
        match grips {
            Some(grips) => xr_rs_mover_carry(mover, Some(object(corpse)), Some(may_drag), (&raw const *grips).cast()),
            None => xr_rs_mover_carry(mover, Some(object(corpse)), None, null()),
        }
        xr_rs_mover_holds(mover)
    }

    /// Where the bone of a corpse is that is nearest to it
    pub(super) unsafe fn nearest_part(&self, corpse: Who, place: &mut Vec3) {
        xr_rs_mover_nearest_part(self.mover(), object(corpse), place);
    }

    pub(super) unsafe fn body_reads(&self, section: *const c_char) {
        xr_rs_support_load(self.body(), crate::whole::game_config(), section);
    }

    pub(super) unsafe fn body_comes(&self, record: *mut c_void, fields: *mut AbstractFields) {
        xr_rs_support_appear(self.body(), record, fields);
    }

    pub(super) unsafe fn body_goes(&self) {
        xr_rs_body_leave(self.body().cast());
    }

    pub(super) unsafe fn body_is_saved(&self, packet: *mut c_void) {
        crate::ragdoll::support::xr_rs_support_saves(self.body(), &mut *packet.cast());
    }

    pub(super) unsafe fn body_forgets(&self, who: Object) {
        xr_rs_support_forget(self.body(), who);
    }

    /// It has another model.
    pub(super) unsafe fn body_changes(&self) {
        xr_rs_support_change(self.body());
    }

    /// It is not in the way any more.
    pub(super) unsafe fn loses_body(&self) {
        Mover::vanish(self.mover());
    }

    /// Where it stands
    pub(super) unsafe fn gets_body(&self) {
        Mover::put(self.mover(), self.place());
        Mover::appear(self.mover());
    }

    /// How far it can go on the way to a place
    pub(super) unsafe fn would_get(&self, to: Vec3) -> Vec3 {
        let mut there = Vec3::ZERO;
        xr_rs_mover_would_get(self.mover(), &to, &mut there);
        there
    }

    pub(super) unsafe fn puts_body(&self, there: Vec3) {
        Mover::put(self.mover(), there);
    }

    /// Whether others push it
    pub(super) unsafe fn collides(&self, on: bool) {
        xr_rs_mover_collides(self.mover(), on);
    }

    /// Its corpse is somewhere else.
    pub(super) unsafe fn moves_corpse(&self, there: &Matrix) {
        const NOT_SAID: i32 = 1; // `mh_unspecified`
        xr_rs_ph_shell_place(hands::sh(self.object.body().expect("a corpse")), there, NOT_SAID);
    }

    pub(super) unsafe fn steps_with(&self, motion: Motion, blend: *mut Blend) {
        xr_rs_walker_starts(&self.walker, motion, blend.cast());
        if !blend.is_null() {
            xr_rs_support_walk_as(self.body(), blend.cast());
        }
    }

    pub(super) unsafe fn learns_steps(&self, section: *const c_char) {
        xr_rs_walker_read(&self.walker, section);
    }

    // ---- wounds, and what hits do

    pub(super) unsafe fn is_invulnerable(&self) -> bool {
        (*self.present.get()).is_invulnerable.get()
    }

    pub(super) unsafe fn is_wounded(&self) -> bool {
        self.living().has_wound()
    }

    /// `update_critical_wounded`: a hit may be one too many.
    pub(super) unsafe fn may_be_wounded(&self, bone: u16, power: f32) {
        let living = self.living();
        let may_suffer = || self.steers(|controls| controls.may_start(part::SEQUENCER)) && self.controls.stands();
        if living.is_too_much(power, game().now()) && may_suffer() && living.is_wounded(bone) {
            self.steers(|controls| controls.suffers(living.motion().map_or(null(), CStr::as_ptr)));
        }
    }

    pub(super) unsafe fn ends_wound(&self) {
        self.living().end_wound();
    }

    /// What the config says of hits on its bones
    pub(super) unsafe fn learns_harm(&self) {
        self.object.as_living().reads_again(CStr::from_ptr(self.object.section().c_text()));
    }

    // ---- others

    /// `is_relation_enemy`, but for what a controller likes
    pub(super) unsafe fn is_foe_of(&self, who: Who) -> bool {
        const ENEMY: u32 = 2;
        const WORST_ENEMY: u32 = 3;
        !self.likes(who) && matches!(game().relation(self.object, who), ENEMY | WORST_ENEMY)
    }

    /// Of an owner of things who is no mutant: a text, or null
    pub(super) unsafe fn community_of(&self, who: Who) -> *const c_char {
        let who = object(who);
        if who.is(Sort::BaseMonster) {
            return null();
        }
        Owner::of(who).map_or(null(), |owner| xr_rs_people_name(By::Community, Owner::person(owner).community()))
    }

    /// `feel_vision_get`
    pub(super) unsafe fn has_in_view(&self, who: Who) -> bool {
        Object::new(who.cast_mut()).is_some_and(|who| (*self.npc().seeing).sees(who))
    }

    /// Of fight or flee: up to 4, 0 is the least
    pub(super) unsafe fn threat(&self) -> u32 {
        const FARTHEST: f32 = 30.0;
        let being = &*self.being.get();
        let place = [being.team as i32, being.squad as i32, being.group as i32];
        choose(self.object, place, 0, &[self.living().panic, 0.0, 0.0, 0.0], FARTHEST)
    }

    /// Another team, squad and group
    pub(super) unsafe fn joins_team(&self, [team, squad, group]: [i32; 3]) {
        self.object.as_living().changes_team([team, squad, group]);
    }

    // ---- where it goes

    pub(super) unsafe fn forgets_way(&self) {
        xr_rs_movement_begin_again(self.movement());
    }

    /// It looks for the next part of its way.
    pub(super) unsafe fn looks_for_way(&self) {
        xr_rs_movement_update(self.movement());
    }

    /// By the map of the game, to that point of it
    pub(super) unsafe fn heads_for_point(&self, point: u32) {
        let movement = self.movement();
        movement.journey().aim_at(Goal::GamePath);
        xr_rs_movement_go_to_point(movement, point);
    }

    pub(super) unsafe fn has_new_way_since(&self, time: u64) -> bool {
        u64::from(self.movement().journey().smooth().built_at()) >= time
    }

    pub(super) unsafe fn is_way_actual(&self) -> bool {
        self.movement().journey().is_all_actual()
    }

    pub(super) unsafe fn is_way_done(&self) -> bool {
        self.movement().journey().is_completed()
    }

    pub(super) unsafe fn patrols(&self, order: *const Move) {
        let movement = self.movement();
        movement.journey().aim_at(Goal::PatrolPath);
        xr_rs_movement_take_path(movement, (*order).way.cast(), (*order).way_name.text().0);
        let patrol = movement.journey().patrol();
        patrol.set_start((*order).way_start as u32);
        patrol.set_route((*order).way_end as u32);
        patrol.set_random((*order).is_random);
    }

    pub(super) unsafe fn patrols_from(&self, point: u32) {
        xr_rs_movement_set_point(self.movement(), point, false);
    }

    /// A script leads it from now on.
    pub(super) unsafe fn is_led_anew(&self) {
        let journey = self.movement().journey();
        journey.patrol().outdate();
        if !journey.goes_between_levels() {
            journey.smooth().outdate();
        }
    }

    /// It may go where that one may.
    pub(super) unsafe fn shares_zones(&self, of: Object) {
        let names = xr_rs_zones_here().lock().names(of.id()).map(|names| CString::new(names).unwrap_or_default());
        xr_rs_movement_change_named(self.movement(), &[names[0].as_ptr(), names[1].as_ptr()], true);
    }

    /// Is that an anomaly that it does not keep away from yet?
    pub(super) unsafe fn is_new_anomaly(&self, what: Object) -> bool {
        const TO_AVOID: usize = 1;
        let Some(zone) = Some(what).filter(|what| what.is(Sort::CustomZone)).and_then(|zone| zone.part(Sort::Restrictor)) else { return false };
        if (**zone.as_ptr().cast::<*const Restrictor>()).keeps == KEEPS_NOBODY {
            return false;
        }
        let avoided = CString::new(xr_rs_zones_here().lock().names(self.object.id())[TO_AVOID]).unwrap_or_default();
        xr_rs_zone_is_listed(avoided.as_ptr(), what.name().c_text()) == 0
    }

    /// It keeps away from the first ones and no more from the others.
    pub(super) unsafe fn avoids(&self, now: &[u16], no_more: &[u16]) {
        self.movement().change_zones([&[], now], true);
        self.movement().change_zones([&[], no_more], false);
    }

    /// `feel_touch_update`: what is so near
    pub(super) unsafe fn feels_near(&self, reach: f32) {
        senses::feel(self, self.place(), reach);
    }

    // ---- the game that goes on without the level

    /// What the simulation knows of it. It has to.
    unsafe fn record(&self) -> Entity<'static> {
        game().record(self.object).expect("the simulation knows each mutant")
    }

    unsafe fn known(&self) -> &'static mut ALifeMonsterAbstractFields {
        self.record().of::<ALifeMonsterAbstractFields>()
    }

    pub(super) unsafe fn has_group(&self) -> bool {
        game().record(self.object).is_some_and(|me| me.of::<ALifeMonsterAbstractFields>().group_id != u16::MAX)
    }

    /// Whom it follows, if a script leads that one
    pub(super) unsafe fn leader(&self) -> Option<Object> {
        let squad = life_of(Of::Squads, self.known().group_id)?;
        let id = squad.commander().filter(|&id| id != self.object.id())?;
        let leader = crate::whole::game().find_any(id)?;
        (leader.is(Sort::CustomMonster) && crate::scripts::people::is_scripted(leader)).then_some(leader)
    }

    pub(super) unsafe fn has_alife(&self) -> bool {
        game().has_alife()
    }

    pub(super) unsafe fn is_phantom(&self) -> bool {
        self.record().is(Record::ALifePsyDogPhantom)
    }

    pub(super) unsafe fn selects_task(&self) {
        Brain::select_task(self.record());
    }

    pub(super) unsafe fn has_terrain(&self) -> bool {
        self.known().smart_terrain_id != u16::MAX
    }

    pub(super) unsafe fn has_arrived(&self) -> bool {
        self.known().task_reached != 0
    }

    pub(super) unsafe fn takes_task(&self) {
        self.task.set(Brain::task(self.record()));
    }

    /// Is its task still the one that it has taken?
    pub(super) unsafe fn has_same_task(&self) -> bool {
        let now = Brain::task(self.record());
        !now.is_null() && now == self.task.get()
    }

    /// The task that it has taken: the point of the map and the cell
    pub(super) unsafe fn task_point(&self) -> u16 {
        (*self.task.get()).place()
    }

    pub(super) unsafe fn task_cell(&self) -> u32 {
        (*self.task.get()).vertex()
    }

    pub(super) unsafe fn is_at_task(&self) -> bool {
        map_point_of(self.object) == self.task_point()
    }

    /// One of its phantoms comes into the world.
    pub(super) unsafe fn makes_phantom(&self, section: *const c_char, cell: u32, place: Vec3) {
        let phantom = the_level::spawn_item(section, place, cell, u16::MAX, true);
        Entity::new(phantom).of::<ALifeMonsterBaseFields>().spec_object_id = self.object.id();
        the_level::send_made(phantom);
    }

    /// Particles where that blow hits
    pub(super) unsafe fn sparks(&self, name: *const c_char, blow: &Harmed) {
        let mut place = Matrix::IDENTITY;
        xr_rs_effect_on_bone(self.object.address(), blow.bone, &{ blow.dir }, &{ blow.place.0 }, &mut place);
        burst(text(name), &place, true, false);
    }

    /// Somebody or something is hit by it at once.
    pub(super) unsafe fn hits_at_once(&self, what: Object, blow: &mut Harmed) {
        what.is_told(crate::whole::Deed::hit_with(&mut *blow));
    }
}
