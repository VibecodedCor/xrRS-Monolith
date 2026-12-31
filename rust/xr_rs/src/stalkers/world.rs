//! What a stalker asks of the things and of the others around him, and what he does with them: each in one place, by what it is about.

use super::cover_search::{CoverSearch, Searcher, Told};
use super::deeds::{Evaluator, Wish};
use super::detours::Footprint;
use super::fighting::Is;
use super::parts::{Item, Parts, Target};
use super::smart_covers::{CoverPoint, Name};
use super::squads::ffi::xr_rs_stalker_squad_take_cover;
use super::squads::Squad;
use super::walking::entry;
use crate::alife::game::{life, life_of};
use crate::alife::life::List as Of;
use crate::configs::{log, SharedStr};
use crate::core_math::start::is_given;
use crate::crews::{self, choices::choose};
use crate::engine_device;
use crate::entities::brain::Brain;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeMonsterAbstractFields, Entity, List};
use crate::follow::leader::Leader;
use crate::game_settings::{flags::AF_3D_PDA, psActorFlags};
use crate::game_sound::voices::Delays;
use crate::hit::Blow;
use crate::items::bag::Carried;
use crate::items::carried::Cartridges;
use crate::items::explosive;
use crate::items::gun::Arm as Gun;
use crate::items::hand_calls::Hand;
use crate::items::item::Item as Thing;
use crate::items::in_hands::InHands;
use crate::items::owner::Owner;
use crate::items::pda;
use crate::items::prices::TraderKept;
use crate::items::states::state;
use crate::items::thrown::Thrown;
use crate::math::{Matrix, Vec3};
use crate::navigation::ffi::CLevel;
use crate::navigation::here;
use crate::navigation::movement::{xr_rs_movement_change_zones, xr_rs_movement_speed};
use crate::rules::living::NO_WOUND;
use crate::rules::relations::{self as people, By};
use crate::npc_memory::game::{is_enemy, relation, transparency};
use crate::object::{Kind, Object};
use crate::physics::mover::Mover;
use crate::ragdoll::body::{xr_rs_body_update, xr_rs_body_walk};
use crate::ragdoll::support::{xr_rs_support_is_dying, xr_rs_support_walk_as};
use crate::reactions::walking::xr_rs_walker_starts;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::listeners::{there, Event};
use crate::scripts::records::GameObject;
use crate::the_level;
use crate::things::bits::GOES_SOON;
use crate::actor_movement::CROUCH;
use crate::player::Player;
use crate::solids::loose::Loose;
use super::looks::kind;
use crate::whole::{everybody, game, is, Kind as Whole};
use crate::zones::restrictor::{Restrictor, NOBODY as KEEPS_NOBODY};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};

/// `eRelationTypeEnemy`
const ENEMY: u32 = 2;
/// How long he does not feel again what he has just let go, in milliseconds
const LEAVES_IT: u32 = 2000;

/// Milliseconds of the game's clock
pub(super) fn now() -> u32 {
    // SAFETY: the engine has it from the start.
    unsafe { (*engine_device::data()).time.global_ms }
}

/// `-dbgact`: the log gets what everybody does.
pub(super) fn tells_acts() -> bool {
    is_given("dbgact")
}

/// `-dbgbullet`
pub(super) fn tells_hits() -> bool {
    is_given("dbgbullet")
}

pub(super) fn say(text: &str) {
    log(text.as_bytes());
}

// ---- things ----

/// `CInventoryItem` of an object. Null if it is none
pub(super) fn item_of(object: Option<Object>) -> Item {
    object.and_then(|object| object.part(Kind::InventoryItem)).map_or(null_mut(), |item| item.as_ptr())
}

pub(super) fn object_of_item(item: Item) -> Option<Object> {
    (!item.is_null()).then(|| Carried::of_class(item).object())
}

pub(super) fn gun(item: Item) -> Option<Gun> {
    object_of_item(item).and_then(Gun::of)
}

/// What the smart terrain wants of him
#[derive(Clone, Copy, Default)]
pub(super) struct Task {
    /// In the game, and on the level
    pub point: u32,
    pub cell: u32,
    pub place: Vec3,
}

/// What he has in his hands
#[derive(Clone, Copy, Default)]
pub(super) struct Held {
    /// Nothing, a weapon, a missile or something else: 0 to 3
    pub kind: u32,
    /// `animation_slot`
    pub slot: u32,
    /// `GetState`
    pub state: u32,
    /// `GetReloadState` of a weapon
    pub reload: u32,
}

/// What somebody holds, or could
#[derive(Clone, Copy, Default)]
pub struct Arm {
    pub object: Option<Object>,
    pub is_weapon: bool,
    pub is_missile: bool,
    pub has_scope: bool,
    /// `BaseSlot`
    pub slot: u32,
    /// `ef_weapon_type`
    pub kind: u32,
    /// `GetState`, `GetReloadState`, `GetAmmoElapsed`, `GetAmmoMagSize` and `animation_slot` of a weapon
    pub state: u32,
    pub step: u32,
    pub ammo: i32,
    pub magazine: i32,
    pub animation: u32,
    pub condition: f32,
}

pub(super) fn thrown<'a>(item: Item) -> Option<&'a Thrown> {
    let missile = crate::items::missile::missile(object_of_item(item)?)?;
    // SAFETY: each of them starts with it.
    Some(unsafe { &(*missile).seen })
}

/// If it can be shown in hands
pub(super) unsafe fn in_hands(item: Item) -> Option<Hand> {
    Hand::of(object_of_item(item)?)
}

/// `SetDropManual`
pub(super) fn discard(item: Item) {
    Carried::of_class(item).mark(true);
}

/// `Cost`
pub(super) unsafe fn price(item: Item) -> u32 {
    Thing::costs(Thing::of_class(item))
}

/// It is there again at once, whatever it did.
pub(super) unsafe fn stop_hiding(item: Item) {
    let hand = in_hands(item).expect("it is in his hands");
    let its: &mut InHands = hand.state();
    its.stop();
    (its.state, its.next_state) = (state::IDLE, state::IDLE);
    (its.since, its.step_since) = (now(), now());
}

/// If it is a box of them
pub(super) fn cartridges(item: Item) -> *mut Cartridges {
    let part = object_of_item(item).and_then(|object| object.part(Kind::WeaponAmmo));
    part.map_or(null_mut(), |ammo| ammo.as_ptr().cast())
}

/// Whose PDA it was at first. None if it is no PDA
pub(super) fn owner_of_pda(item: Item) -> Option<u16> {
    Some(pda::of_thing(object_of_item(item)?)?.first_owner())
}

/// `useful_for_NPC`
pub(super) fn is_for_npcs(item: Item) -> bool {
    !item.is_null() && Carried::of_class(item).is_for_npcs()
}

/// Who has thrown this explosive: a number
pub(crate) fn thrower_of(object: Object) -> u16 {
    let explosion = explosive::of(object).expect("only asked about explosives");
    // SAFETY: that is what this kind is.
    unsafe { (*explosion).blast.by }
}

/// A grenade that was thrown
#[derive(Default)]
pub(super) struct Grenade {
    pub thrower: Option<Object>,
    /// When it explodes
    pub end: u32,
    /// Is it one at all?
    pub is_there: bool,
}

pub(super) unsafe fn grenade(object: Option<Object>) -> Grenade {
    let grenade = object.filter(|object| object.is(Kind::Explosive));
    let Some((object, missile)) = grenade.and_then(|object| Some((object, crate::items::missile::missile(object)?))) else { return Grenade::default() };
    let thrower = game().find_any(thrower_of(object)).filter(|who| who.is(Kind::EntityAlive));
    Grenade { thrower, end: (*missile).seen.ends_at, is_there: true }
}

// ---- zones ----

fn restrictor<'a>(zone: Object) -> &'a Restrictor {
    let zone = zone.part(Kind::Restrictor).expect("each zone is one");
    // SAFETY: C++ gives it.
    unsafe { zone.cast().as_ref() }
}

/// Is this zone an anomaly that ways lead around?
pub(super) fn is_anomaly(zone: Object) -> bool {
    restrictor(zone).keeps != KEEPS_NOBODY
}

pub(super) fn is_radioactive(zone: Object) -> bool {
    matches!(restrictor(zone).me.kind, Whole::Radioactive)
}

// ---- somebody ----

pub(super) fn is_human(who: Object) -> bool {
    crate::npc_memory::game::is_human(who)
}

/// `Radius`
pub(super) unsafe fn size_of(object: Object) -> f32 {
    object.bounds_now().r
}

/// `is_ai_obstacle`
pub(super) unsafe fn is_obstacle(object: Object) -> bool {
    object.is_always(is::OBSTACLE) || object.part(Kind::PhysicObject).is_some_and(|loose| (*loose.cast::<Loose>().as_ptr()).is_in_the_way())
}

/// `feel_vision_mtl_transp`
pub(super) unsafe fn sees_through(object: *mut c_void, element: i32) -> f32 {
    transparency(Object::new(object), element as u32)
}

/// Whether the player sees with the eyes of its body, and whether it wants others to aim at its center: bits of [`kind`](super::looks::kind)
pub(super) unsafe fn target_kind(object: Object) -> u32 {
    let Some(player) = Player::of(object) else { return 0 };
    (if player.looks_out() { kind::FIRST_EYE } else { 0 }) | (if player.movement().state() & CROUCH != 0 { kind::AIMED_AT_CENTER } else { 0 })
}

pub(super) unsafe fn target(object: Object) -> Target {
    let center = object.bounds_now().p;
    let [first_eye, active_eye] = Player::of(object).map_or([Vec3::ZERO; 2], |player| [player.eye().numbers().at, player.camera().numbers().at]);
    Target { center, first_eye, active_eye }
}

impl Parts {
    pub(crate) unsafe fn does_live(&self) -> bool {
        crews::is_alive(self.object)
    }

    /// `eye_matrix`
    pub(super) unsafe fn eyes(&self) -> Matrix {
        (*self.npc.present).eyes.get()
    }

    /// `m_fCurSpeed`
    pub(super) unsafe fn speed(&self) -> &core::cell::Cell<f32> {
        &(*self.npc.present).speed
    }

    /// `level_graph().rust_view()`
    pub(super) unsafe fn level(&self) -> *const CLevel {
        here::played().cast()
    }

    /// Where his eyes are, for as long as he is there
    pub(super) unsafe fn eye_place(&self) -> *const Vec3 {
        (&raw const (*self.npc.present).eyes).cast::<Matrix>().wrapping_byte_add(core::mem::offset_of!(Matrix, c)).cast()
    }

    /// `update_critical_wounded`: is this hit one too many for this bone? Then he shows it.
    pub(super) unsafe fn takes_wound(&self, bone: u16, power: f32) -> bool {
        let living = &*self.npc.living;
        let is_wounded = living.is_too_much(power, now()) && self.can_show_wound() && living.is_wounded(bone);
        if is_wounded {
            self.show_wound(true);
        }
        is_wounded
    }

    /// What he has in his hands
    pub(super) unsafe fn held(&self) -> Held {
        let item = self.active();
        let Some(object) = object_of_item(item) else { return Held::default() };
        let gun = Gun::of(object);
        let kind = if gun.is_some() { 1 } else if object.is(Kind::Missile) { 2 } else { return Held { kind: 3, ..Held::default() } };
        let hands = in_hands(item).expect("weapons are held in hands").state();
        Held { kind, slot: hands.animation_slot, state: hands.state, reload: gun.map_or(0, |gun| gun.look().step) }
    }

    /// `CMovementManager::speed`: how fast he moves
    pub(super) unsafe fn moving_speed(&self) -> f32 {
        xr_rs_movement_speed(&*self.npc.movement, self.mover())
    }

    fn mover(&self) -> *mut Mover {
        // SAFETY: he has a body as long as he is there.
        unsafe { (*self.support).mover }
    }

    pub(super) unsafe fn noted_place(&self) -> Vec3 {
        (*self.npc.present).noted_place.get()
    }

    pub(super) unsafe fn is_invulnerable(&self) -> bool {
        (*self.npc.present).is_invulnerable.get()
    }

    pub(super) unsafe fn death_time(&self) -> u32 {
        (*self.npc.being).level_death
    }

    // ---- for scripts ----

    /// Of any object. Null, which is nil, for none
    pub(super) unsafe fn face_of(&self, of: Option<Object>) -> Pointer<GameObject> {
        Pointer(of.map_or(null_mut(), |of| of.for_scripts().0))
    }

    pub(super) unsafe fn face(&self) -> Pointer<GameObject> {
        self.face_of(Some(self.object))
    }

    pub(super) unsafe fn object_of(&self, face: Pointer<GameObject>) -> Option<Object> {
        if face.0.is_null() { None } else { there(face.0) }
    }

    /// `eScriptAnimation`: does a script wait for the end of an animation?
    pub(super) unsafe fn is_animation_awaited(&self) -> bool {
        self.object.is_heard(Event::ScriptAnimation)
    }

    pub(super) unsafe fn tell_of_animation(&self) {
        self.object.tell(Event::ScriptAnimation, ());
    }

    pub(super) unsafe fn tell_of_hit(&self, hit: &Blow) {
        self.object.tell_hit(hit);
    }

    /// `GetScriptControl`
    pub(super) unsafe fn is_controlled(&self) -> bool {
        (*self.orders).has_control()
    }

    /// How fast the script wants him that moves him now. 0 without any
    pub(super) unsafe fn script_speed(&self) -> f32 {
        if self.is_controlled() { (*self.orders).wanted_speed().unwrap_or(0.0) } else { 0.0 }
    }

    // ---- what he holds ----

    pub(super) unsafe fn look_at(&self, item: Item) -> Arm {
        let Some(object) = object_of_item(item) else { return Arm::default() };
        let carried = Carried::of_class(item);
        let mut arm = Arm { object: Some(object), slot: carried.own_slot().into(), condition: carried.thing().condition, ..Arm::default() };
        if let Some(gun) = Gun::of(object) {
            let look = gun.look();
            (arm.is_weapon, arm.has_scope, arm.kind, arm.state, arm.step) = (true, look.has_scope, look.kind, look.state, look.step);
            (arm.ammo, arm.magazine, arm.animation) = (look.loaded, look.size, look.animation);
        } else if let Some(thrown) = thrown(item) {
            (arm.is_missile, arm.kind) = (true, thrown.kind);
        }
        arm
    }

    /// `can_kill`: which of his things makes this one something to kill with. Null: none does
    pub(super) unsafe fn half_he_has(&self, item: Item) -> Item {
        let Some(gun) = gun(item) else { return null_mut() };
        if gun.needs_no_box(true) {
            return item;
        }
        let found = self.bag.all.iter().find(|thing| gun.takes(thing.object()));
        found.map_or(null_mut(), |thing| thing.item())
    }

    /// The same among those that he sees
    pub(super) unsafe fn half_he_sees(&self, item: Item) -> Item {
        let Some(gun) = gun(item) else { return null_mut() };
        if gun.needs_no_box(false) {
            return item;
        }
        let seen = self.mind().items().into_iter().filter_map(|it| Object::new(it as *mut c_void));
        item_of(seen.into_iter().find(|thing| thing.is(Kind::InventoryItem) && gun.takes(*thing)))
    }

    /// `can_make_killing`: which of his weapons this ammo is for
    pub(super) unsafe fn half_that_needs(&self, item: Item) -> Item {
        let Some(object) = object_of_item(item).filter(|object| object.is(Kind::WeaponAmmo)) else { return null_mut() };
        let takes = |thing: &crate::items::bag::Carried| Gun::of(thing.object()).is_some_and(|gun| gun.takes(object));
        self.bag.all.iter().find(takes).map_or(null_mut(), |thing| thing.item())
    }

    pub(super) unsafe fn owner(&self) -> &Owner {
        &*Owner::of(self.object).expect("a stalker has things")
    }

    /// Do his `trade_parameters` let him sell this, or show it?
    pub(super) unsafe fn is_in_trade(&self, item: Item, to_sell: bool) -> bool {
        const SELLS: usize = 1;
        const SHOWS: usize = 2;
        let section = object_of_item(item).expect("asked about a thing").section();
        let list = if to_sell { SELLS } else { SHOWS };
        TraderKept::trades(&*self.owner().trader, crate::items::prices::all_there(), list, section.c_str().unwrap_or_default())
    }

    /// `CInventory::Action`
    pub(super) unsafe fn use_hands(&self, command: u32, on: bool) {
        const START: u32 = 1; // `CMD_START`
        const STOP: u32 = 2; // `CMD_STOP`
        self.bag.action(command, if on { START } else { STOP }, psActorFlags.get() & AF_3D_PDA != 0);
    }

    pub(super) unsafe fn has_room_for(&self, thing: Object) -> bool {
        self.bag.can_take(Carried::of(thing))
    }

    pub(super) unsafe fn receive(&self, thing: Object) {
        game().hold(thing, Some(self.object), false);
        self.bag.comes(Carried::of(thing), false, false);
    }

    /// Somebody else has it, or nobody. `is_hidden`: nobody is to see it fall
    pub(super) unsafe fn lose(&self, thing: Object, is_doomed: bool, is_hidden: bool) {
        thing.set_bit(GOES_SOON, is_doomed);
        xr_rs_body_update(self.support.cast());
        self.bag.goes(Carried::of(thing), is_hidden, is_hidden);
        if !thing.goes() {
            (*self.touching).deny(thing.address(), now().wrapping_add(LEAVES_IT));
        }
    }

    /// The section of the ammo that comes for him
    pub(super) unsafe fn awaited_ammo(&self) -> *const c_char {
        self.owner().awaited().c_text()
    }

    /// Another box like that comes, or none any more.
    pub(super) unsafe fn await_ammo(&self, item: Item) {
        let owner = Owner::of(self.object).expect("a stalker has things");
        let Some(object) = object_of_item(item) else { return Owner::awaits(owner, SharedStr::NULL, 0) };
        let section = object.section();
        the_level::spawn_item(section.c_text(), self.object.position(), (*self.object.stands_on()).cell, self.object.id(), false);
        let size = cartridges(item).as_ref().expect("a box of ammo").size;
        Owner::awaits(owner, section, size.into());
    }

    // ---- whom he fights ----

    /// `is_relation_enemy`
    pub(super) unsafe fn is_enemy(&self, who: Option<Object>) -> bool {
        who.filter(|who| who.is(Kind::EntityAlive)).is_some_and(|who| is_enemy(self.object, who))
    }

    pub(super) unsafe fn is_living_enemy(&self, who: Object) -> bool {
        who.is(Kind::EntityAlive) && crews::is_alive(who) && relation(self.object, who) == ENEMY
    }

    /// `dwfChooseAction`: is his group too weak?
    pub(super) unsafe fn panics(&self) -> bool {
        let being = &*self.npc.being;
        let place = [being.team as i32, being.squad as i32, being.group as i32];
        choose(self.object, place, 2000, &[(*self.npc.living).panic, 0.0, 0.0, 0.0], 300.0) != 0
    }

    /// `is_special_killer`
    pub(super) unsafe fn is_deadly_anomaly(&self, what: Option<Object>) -> bool {
        what.is_some_and(|what| (*self.npc.living).is_special_killer(what.class()))
    }

    // ---- his body ----

    /// `critical_wound_type`. [`u32::MAX`] if he has none
    pub(super) unsafe fn wound(&self) -> u32 {
        (*self.npc.living).wound.get()
    }

    pub(super) unsafe fn end_wound(&self) {
        (*self.npc.living).wound.set(NO_WOUND);
    }

    /// `CCustomMonster::Hit`
    pub(super) unsafe fn feel_hit(&self, hit: *mut Blow) {
        self.npc.is_hit(hit);
    }

    /// His body for the physics
    pub(super) unsafe fn walk_as_body(&self, on: bool) {
        if on { xr_rs_body_walk(self.support.cast()) } else { Mover::vanish(self.mover()) }
    }

    /// `set_use_hit_anims`
    pub(super) unsafe fn show_hits(&self, on: bool) {
        (*self.support).body.flinches = on;
    }

    /// Does a dead hand let go now?
    pub(super) unsafe fn can_drop_weapon(&self) -> bool {
        !xr_rs_support_is_dying(self.support) && (*self.support).body.is_free
    }

    /// `on_animation_start`: his steps are those of this motion, and his body goes with it.
    pub(super) unsafe fn walks_as(&self, motion: u32, blend: *mut crate::graphics::hands::Blend) {
        xr_rs_walker_starts(&*self.feet, motion, blend);
        if !blend.is_null() {
            xr_rs_support_walk_as(self.support, blend);
        }
    }

    /// `Holder`: the gun on a stand that he uses
    pub(crate) unsafe fn gun_on_stand(&self) -> Option<Object> {
        if self.vehicle.is_null() { None } else { Object::new(self.vehicle.read_unaligned().cast_mut()) }
    }

    /// Whether he uses one
    pub(crate) unsafe fn is_in_vehicle(&self) -> bool {
        !self.vehicle.is_null() && !self.vehicle.read_unaligned().is_null()
    }

    /// `animation_movement`: what moves him with an animation, if there is one
    pub(super) unsafe fn leader(&self) -> Option<&'static mut Leader> {
        self.object.leader().map(|leader| &mut *leader)
    }

    /// `create_anim_mov_ctrl`. `from`: null for where he is
    pub(super) unsafe fn begin_leading(&self, blend: *mut crate::graphics::hands::Blend, from: *const Matrix, is_local: bool) {
        self.object.lead(blend, from, is_local);
    }

    pub(super) unsafe fn end_leading(&self) {
        self.object.is_led_no_more();
    }

    // ---- his voice ----

    /// Longest and shortest time before it begins, and after it ends
    pub(super) unsafe fn say_line(&self, sound: u32, [max_start, min_start, max_stop, min_stop]: [u32; 4]) {
        (*self.talker).say(sound, u32::MAX, &Delays { max_start, min_start, max_stop, min_stop });
    }

    pub(super) unsafe fn is_saying(&self) -> bool {
        (*self.talker).active_count(true) != 0
    }

    // ---- his eyes ----

    /// How wide his view is, in degrees
    pub(super) unsafe fn field_of_view(&self) -> f32 {
        let fov = (*self.npc.present).eye_fov.get();
        if !self.uses_sights() {
            return fov;
        }
        let active = self.active();
        fov * gun(active).map_or_else(|| Carried::of_class(active).thing().sight_fov, |gun| gun.sight().1)
    }

    pub(super) unsafe fn sees_now(&self, object: Object) -> bool {
        (*self.npc.seeing).sees(object)
    }

    /// The point of it that he sees
    pub(super) unsafe fn seen_point(&self, object: Object) -> Vec3 {
        (*self.npc.seeing).point_of(Some(object))
    }

    // ---- others ----

    /// His squad, if he has one
    pub(crate) unsafe fn squad(&self) -> Option<&Squad> {
        crews::crew_of(self.object).stalkers().as_ref()
    }

    /// The parts of another stalker, if it is one
    pub(crate) unsafe fn stalker(&self, other: Option<Object>) -> Option<&'static Parts> {
        Parts::of(other?)
    }

    pub(crate) fn is_in_cover(&self) -> bool {
        // SAFETY: as long as he is there
        unsafe { self.moves.now().cover().is_some() }
    }

    pub(crate) fn of(object: Object) -> Option<&'static Parts> {
        // SAFETY: C++ gives them, and they stay as long as he does.
        object.part(Kind::Stalker).map(|parts| unsafe { parts.cast().as_ref() })
    }

    // ---- the offline world ----

    unsafe fn record(&self) -> Option<Entity<'static>> {
        if life().is_null() { None } else { life_of(Of::Objects, self.object.id()) }
    }

    /// Is he a stalker of the offline world?
    pub(super) unsafe fn is_known_to_alife(&self) -> bool {
        self.record().is_some()
    }

    /// `select_task`: has he got a smart terrain?
    pub(super) unsafe fn choose_task(&self) -> bool {
        let Some(me) = self.record() else { return false };
        Brain::select_task(me);
        me.of::<ALifeMonsterAbstractFields>().smart_terrain_id != u16::MAX
    }

    /// Where the terrain wants him: in the game, on the level, and the place
    pub(super) unsafe fn task(&self) -> Option<Task> {
        let task = Brain::task(self.record()?).as_ref()?;
        Some(Task { point: task.place().into(), cell: task.vertex(), place: task.position() })
    }

    /// Does the offline world let him into this zone?
    pub(super) unsafe fn may_enter_zone(&self, zone: u16) -> bool {
        self.record().is_some_and(|me| me.of::<ALifeCreatureAbstractFields>().in_restrictions.all().contains(&zone))
    }

    /// He may not enter these zones any more.
    pub(super) unsafe fn keep_out(&self, zones: &[u16]) {
        xr_rs_movement_change_zones(&*self.npc.movement, &[&List::of(&[]), &List::of(zones)], true);
    }

    // ---- covers ----

    /// A cover as his plans want it
    pub(super) unsafe fn look_for_cover(&self, wish: &Wish) -> *const CoverPoint {
        let all = &self.fighter.searches;
        let search = match wish.evaluator {
            Evaluator::Far => &all.far,
            Evaluator::Close => &all.close,
            Evaluator::Angle => &all.angle,
            Evaluator::Ambush => &all.ambush,
            Evaluator::Best => &all.best,
        };
        let [min_distance, max_distance, deviation] = wish.limits;
        search.tell(Told { enemy: wish.danger, my_position: wish.own, min_distance, max_distance, deviation, cell: wish.cell });
        self.search(search, wish.middle, wish.radius, wish.minds_squad != 0, wish.minds_squad < 2)
    }

    fn searcher<'a>(&'a self, fires: &'a dyn Fn(Vec3) -> bool, minds_squad: bool) -> Searcher<'a> {
        Searcher {
            fires: Some(fires),
            is_locked: None,
            zones: here::restrictions(),
            // SAFETY: he is there.
            squad: unsafe { self.squad() }.map_or(null(), |squad| squad),
            member: self.it,
            place: self.object.position_pointer(),
            visited: self.moves.now().cover().map_or(null(), |cover| cover),
            now: now(),
            id: self.object.id().into(),
            is_restricted: minds_squad,
            minds_enemies: minds_squad,
        }
    }

    /// Is he at a loophole that looks there, and can he fire right now?
    unsafe fn fires_from_cover(&self, at: Vec3) -> bool {
        let Some((cover, loophole)) = self.cover_here().zip(self.loophole_here()) else { return false };
        cover.sees(loophole, true, at) && self.can_fire_right_now()
    }

    /// `minds_squad`: he only takes what is free there. `tells`: his squad hears of it
    pub(super) unsafe fn search(&self, search: &CoverSearch, middle: Vec3, radius: f32, minds_squad: bool, tells: bool) -> *const CoverPoint {
        let fires = |at| self.fires_from_cover(at);
        let (found, is_new) = search.find_here(middle, radius, &self.searcher(&fires, minds_squad));
        let found = found.cast::<CoverPoint>();
        if is_new && minds_squad && tells {
            if let Some(squad) = self.squad() {
                let place = found.as_ref().map_or(null(), |found| &raw const found.position);
                xr_rs_stalker_squad_take_cover(squad, self.it, found.cast(), place, null());
            }
        }
        found
    }

    pub(crate) unsafe fn best_cover_search(&self) -> &CoverSearch {
        &self.fighter.searches.best
    }

    // ---- for scripts ----

    /// A cover from this enemy, without a word to his squad. `least`, `most`: how far from the enemy
    pub(crate) unsafe fn cover_from(&self, place: Vec3, enemy: Vec3, radius: f32, least: f32, most: f32) -> *const CoverPoint {
        let search = &self.fighter.searches.best;
        search.tell(Told::about(enemy, [least, most, 0.0]));
        self.search(search, place, radius, false, false)
    }

    pub(crate) unsafe fn safe_cover(&self, place: Vec3, radius: f32, least: f32) -> *const CoverPoint {
        let search = &self.fighter.searches.safe;
        search.tell(Told::about(Vec3::ZERO, [least, 0.0, 0.0]));
        self.search(search, place, radius, false, false)
    }

    /// Does something choose what his whole body plays?
    pub(crate) unsafe fn is_led(&self) -> bool {
        super::animations::ffi::xr_rs_stalker_animations_is_led(self.animations)
    }

    /// Without anything in his hands there is no point from which he fires.
    pub(crate) unsafe fn hits_enemy(&self) -> bool {
        !self.active().is_null() && self.has(Is::HittingEnemy)
    }

    pub(crate) unsafe fn hits_member(&self) -> bool {
        !self.active().is_null() && self.has(Is::HittingMember)
    }

    pub(crate) unsafe fn is_fire_worth_it(&self) -> bool {
        self.has(Is::FireWorthIt)
    }

    /// `weapon_strapped`, `weapon_unstrapped`
    pub(crate) unsafe fn holds_strapped(&self, on: bool) -> bool {
        self.has(if on { Is::HoldingStrapped } else { Is::HoldingUnstrapped })
    }

    /// The weapon that he would take, if he still has it himself
    pub(crate) unsafe fn best_of_his(&self) -> Pointer<GameObject> {
        let weapon = object_of_item(self.best_weapon());
        self.face_of(weapon.filter(|weapon| weapon.parent().is_some_and(|who| who.id() == self.object.id())))
    }

    pub(crate) unsafe fn rank(&self) -> i32 {
        self.owner().rank()
    }

    pub(crate) unsafe fn rank_name(&self) -> *const c_char {
        people::xr_rs_people_name(By::Rank, people::xr_rs_people_level(By::Rank, self.rank()))
    }

    /// Null if he aims with none
    pub(crate) fn aim_bone(&self) -> *const c_char {
        self.looks.aim_bone.get().text()
    }

    pub(crate) unsafe fn set_aim_bone(&self, bone: *const c_char) {
        let is_none = bone.is_null() || *bone == 0;
        self.looks.aim_bone.set(if is_none { Name::NONE } else { entry(CStr::from_ptr(bone)) });
    }

    /// How bad a cover is for what the search was told
    pub(super) unsafe fn rate_cover(&self, cover: *const CoverPoint) -> f32 {
        let fires = |at| self.fires_from_cover(at);
        self.best_cover_search().rate_here(cover.cast_mut().cast(), self.object.position(), &self.searcher(&fires, true))
    }
}

/// `::Random`
pub(super) fn dice() -> &'static crate::math::random::Shared {
    everybody().random()
}

/// `Device.dwFrame`
pub(super) fn frame() -> u32 {
    // SAFETY: as for `now`
    unsafe { (*engine_device::data()).frame }
}

/// `Device.fTimeDelta`, in seconds
pub(super) fn frame_time() -> f32 {
    // SAFETY: as for `now`
    unsafe { (*engine_device::data()).time.delta }
}

pub(super) fn footprint_of(object: Object) -> *const Footprint {
    object.footprint().cast()
}
