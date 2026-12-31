//! A stalker as a whole: how he comes into the world and goes, is saved, what he does step by step, his model and what scripts order.
//! `CAI_Stalker`, which the game knows by `src/xrGame/ai/stalker/ai_stalker.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::animations::Animations;
use super::fighter::{Fighter, Setting};
use super::fighting::Is;
use super::handling::ANY_SHOTS;
use super::hands::Hands;
use super::looks::Looks;
use super::moves::Moves;
use super::parts::{Armor, Parts};
use crate::player::Player;
use crate::ragdoll::support;
use super::squads::ffi as squads;
use super::thinking::Planner;
use super::walking::Walker;
use super::world::*;
use crate::common_npc::{Nature, Npc};
use crate::rules::living::Sort;
use crate::condition;
use crate::common_npc::{lets_touch, feels};
use crate::conversations::Talks;
use crate::creatures::player;
use crate::engine_device;
use crate::entities::cast::Person;
use crate::entities::fields::{ALifeCreatureAbstractFields, ALifeObjectFields, ALifeTraderAbstractFields, Entity, MovementFields};
use crate::entities::kinds::Kind as Known;
use crate::game_server::events::ev;
use crate::game_settings::{NPCsLookAtActor, NPCsLookAtActorMinDistance};
use crate::game_sound::voices::Lesson;
use crate::gear::wearer::Wearer;
use crate::graphics::hands::{self as models, Instance};
use crate::items::bones as bone_scales;
use crate::items::item::Item as Thing;
use crate::items::owner::Owner;
use crate::items::small::xr_rs_bones_read;
use crate::items::stand::{self, Stand};
use crate::math::scalar::is_zero;
use crate::math::{angle, Matrix, Vec3, EPS_L, EPS_S};
use crate::mutants::settings::needed;
use crate::navigation::here;
use crate::navigation::movement::{xr_rs_movement_go_to_point, xr_rs_movement_learn_places, xr_rs_movement_read, Movement, xr_rs_movement_may_stand};
use crate::npc_memory::mind::World;
use crate::npc_order::Ask as Step;
use crate::object::{Kind, Object};
use crate::ragdoll::body::{xr_rs_body_die, xr_rs_body_leave, xr_rs_body_put};
use crate::ragdoll::support::{xr_rs_support_appear, xr_rs_support_change, xr_rs_support_forget, xr_rs_support_load};
use crate::reactions::walking::{xr_rs_walker_goes, xr_rs_walker_read, Walker as Feet};
use crate::rules::stanim::{Event as Motion, Part as Moving};
use crate::rules::{orders as rules, relations};
use crate::rules::sight::Turn;
use crate::rules::voices::{VOICES, sound};
use crate::scripts::ordered::Part;
use crate::scripts::orders::Order;
use crate::senses::{self, Feels, Touching};
use crate::things::{xr_rs_level_belongs_to, xr_rs_players};
use crate::weapon::Recoil;
use crate::weather_config::Section;
use crate::whole::{self, everybody, Deed, Me, What, Whole};
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_void, CStr};
use core::mem::MaybeUninit;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// `flGroupBehaviour` of `CSE_ALifeObject`, and `eTraderFlagInfiniteAmmo`
const IN_GROUP: u32 = 1 << 8;
const ENDLESS_AMMO: u32 = 1 << 0;
/// `eMovementTypeStand`, `eMentalStateFree`, `eBodyStateStand`, `eBodyStateCrouch`
const STANDS: u32 = 2;
const FREE: u32 = 1;
const UPRIGHT: u32 = 1;

/// `CAI_Stalker`
#[repr(C)]
pub struct Stalker {
    /// Zeros until C++ has made its half: [`xr_rs_stalker_is_made`]
    parts: MaybeUninit<Parts>,
    me: Me,
    owner: Cell<*mut Owner>,
    pub(crate) talks: Talks,
    /// What he touches
    touched: Touching,
    recoil: UnsafeCell<Recoil>,
    /// Null if neither his model nor his outfit says anything of his bones
    armor: Cell<*const Armor>,
    /// The gun on a stand that he uses, as an [`Object`], or null
    gun: Cell<*mut c_void>,
    seed: Cell<i32>,
    /// After the last look round. Bones are moved on other threads, when the memory may be changing.
    sees_player: AtomicBool,
}

/// Freed with [`Stalker`]
fn keep<T>(it: T) -> &'static T {
    Box::leak(Box::new(it))
}

fn keep_box<T>(it: Box<T>) -> &'static T {
    Box::leak(it)
}

unsafe fn let_go<T>(it: &'static T) {
    drop(Box::from_raw((&raw const *it).cast_mut()));
}

impl Drop for Stalker {
    fn drop(&mut self) {
        self.has_armor(None);
        if self.owner.get().is_null() {
            return; // C++ has never made its half.
        }
        // SAFETY: C++ makes its half before anybody else has him, and nobody has him any more.
        unsafe {
            let him = self.parts.assume_init_ref();
            senses::listens_no_more(self);
            let_go(&*him.feet);
            let_go(him.animations);
            Planner::free((&raw const *him.brain).cast_mut());
            let_go(him.looks);
            let_go(him.hands);
            let_go(him.fighter);
            let_go(him.walker);
            let_go(him.moves);
        }
    }
}

impl Feels for Stalker {
    fn touching(&self) -> &Touching {
        &self.touched
    }
    unsafe fn would_touch(&self, thing: Object) -> bool {
        let him = self.him();
        him.notices(thing) && feels(him.npc, thing.address(), 0.0) && lets_touch(thing, self.me.object)
    }
    unsafe fn begins_to_touch(&self, thing: Object) {
        self.him().touch(thing);
    }
    unsafe fn touches_no_more(&self, thing: Object) {
        self.him().fighter.take_left(thing.address());
    }
}

impl Stalker {
    /// What he has, for the functions of [`ffi`]
    pub(crate) fn parts(&self) -> &Parts {
        self.him()
    }
    fn him(&self) -> &Parts {
        // SAFETY: C++ makes its half before anybody else has him.
        unsafe { self.parts.assume_init_ref() }
    }

    unsafe fn person(&self) -> &Person {
        Owner::who(self.owner.get())
    }

    pub(crate) unsafe fn is_made(&'static mut self, npc: &'static Npc) {
        let owner = Owner::of(npc.it).expect("he has things");
        let him = self.parts.as_mut_ptr();
        let movement: &'static Movement = &*npc.movement;
        let moves = keep(Moves::default());
        let walker = keep(Walker::new(movement, moves));
        him.write(Parts {
            it: self.me.object.address(),
            object: self.me.object,
            moves,
            looks: keep(Looks::default()),
            hands: Box::leak(Hands::new()),
            fighter: keep(Fighter::new(now())),
            animations: keep(Animations::new()),
            head: walker.head(),
            body: movement.body(),
            recoil: self.recoil.get(),
            brain: &*Planner::of_stalker(him.cast()),
            journey: movement.journey(),
            walker,
            bag: Owner::bag(owner),
            npc,
            touching: &raw const self.touched,
            talker: npc.talker,
            support: support::of(npc.it),
            orders: npc.orders,
            feet: keep_box(Feet::new(self.me.object)),
            armor: self.armor.as_ptr().cast_const(),
            vehicle: self.gun.as_ptr().cast_const().cast(),
        });
        (*him).walks();
        self.owner.set(owner);
        senses::listens(self);
        npc.is_a(self);
    }

    fn has_armor(&self, armor: Option<Box<Armor>>) {
        let before = self.armor.replace(armor.map_or(null(), |it| Box::into_raw(it).cast_const()));
        // SAFETY: it came from here.
        bone_scales::xr_rs_bones_delete((!before.is_null()).then(|| unsafe { Box::from_raw(before.cast_mut()) }));
    }

    // ---- how he comes, goes and is saved ----

    /// `Load`
    unsafe fn reads(&self, deed: Deed) {
        let him = self.him();
        let section = deed.with().cast_const().cast();
        self.me.usual(deed);
        Owner::read(self.owner.get(), section);
        xr_rs_support_load(him.support, whole::game_config(), section);
        let chooses = self.me.with_section_of_game(deed.text(), |section| needed::<bool>(section, c"can_select_items"));
        him.fighter.set(Setting::CanSelectItems, chooses.into());
    }

    /// `reinit`
    unsafe fn begins_again(&self, deed: Deed) {
        let him = self.him();
        Owner::awaits(self.owner.get(), crate::configs::SharedStr::NULL, 0);
        him.begin_hands();
        him.looks.reset();
        self.me.usual(deed);
        him.animations.begin();

        let character = self.person().character();
        let voice = &*him.talker;
        voice.set_prefix(character.voice.c_str().unwrap_or_default());
        self.me.with_section(|own| {
            let bone = own.ask_text(c"bone_head", true).unwrap_or_default();
            for it in &VOICES {
                let prefix = own.ask_text(CStr::from_ptr(it.key), true).unwrap_or_default();
                let lesson = Lesson { prefix, max_count: 100, sound_type: it.kind, priority: it.priority, mask: it.mask, bone, is_speech: it.tells != 0 };
                voice.add(it.sound, &lesson);
            }
        });
        him.fighter.begin(character.wound_weights.text());

        self.seed.set(everybody().server_time() as i32);
        him.show_wound(false);
        (*him.npc.present).turns_only_when_told();
    }

    /// `reload`
    unsafe fn reads_again(&self, deed: Deed) {
        let him = self.him();
        let section: *const c_char = deed.with().cast_const().cast();
        him.brain.begin();
        self.me.usual(deed); // his way reads its part there
        xr_rs_walker_read(&*him.feet, section);
        Owner::begins(self.owner.get(), self.me.object);
        self.me.with_section_of_game(deed.text(), |from| {
            Wearer::allow(self.me.object, from.ask_text(c"attachable_items", false));
            him.read_look(from);
        });

        let config = whole::config();
        self.me.with_section(|own| {
            let bursts = own.ask_text(c"fire_queue_section", true).filter(|name| !name.is_empty() && self.me.game.has_section(name));
            let bursts = bursts.map(|name| Section::new(&config, name));
            him.fighter.read(&Section::new(&config, deed.text()), bursts.as_ref().unwrap_or(own));
        });
    }

    /// `net_Spawn`
    unsafe fn comes(&self, deed: Deed) -> bool {
        let (him, me, owner) = (self.him(), self.me, self.owner.get());
        let object = me.object;
        let record = me.record(deed);
        assert!(record.is(Known::ALifeHumanStalker), "a stalker comes who is no human");
        him.fighter.set(Setting::IsInGroup, (record.of::<ALifeObjectFields>().flags & IN_GROUP != 0).into());

        if !Owner::comes(owner, object, deed.with()) {
            return false;
        }
        him.fighter.set(Setting::HasEndlessAmmo, (record.of::<ALifeTraderAbstractFields>().flags & ENDLESS_AMMO != 0).into());
        if !me.usual(deed) {
            return false;
        }
        Owner::has_money(owner, record.of::<ALifeTraderAbstractFields>().money, false);
        him.takes_model(self.person().character().crouch_type);

        self.looks_along(&record);
        self.stands_there(&record);

        object.enable(true);
        if xr_rs_players[1].load(Relaxed).is_null() {
            xr_rs_level_belongs_to(Some(object));
        }
        if !him.does_live() {
            (*him.talker).set_mask(u32::MAX);
        }
        self.wears_as_model_says();
        self.is_like_his_character();
        him.look_on();
        self.knows_his_terrain();
        him.choose_look();
        him.turn_gaze(0.001);
        xr_rs_support_appear(him.support, deed.with(), record.address());

        if him.does_live() {
            let model = him.bones();
            models::tie(model, models::find(model, c"bip01_head".as_ptr()), models::CUSTOM, turns_head, (&raw const *self).cast_mut().cast(), false);
        }
        true
    }

    /// Head and body are turned as the server says.
    unsafe fn looks_along(&self, record: &Entity) {
        let him = self.him();
        let yaw = angle::normalize_signed(-record.of::<ALifeCreatureAbstractFields>().torso[0]);
        change(him.head, |head| (head.current.yaw, head.target.yaw) = (yaw, yaw));
        change(him.body, |body| {
            (body.current.yaw, body.target.yaw) = (yaw, yaw);
            (body.current.pitch, body.target.pitch) = (0.0, 0.0);
        });
    }

    /// His place on the map of the game, and the next one
    unsafe fn stands_there(&self, record: &Entity) {
        let movement = &*self.him().npc.movement;
        let point = u32::from(record.of::<ALifeObjectFields>().graph_id);
        let next = u32::from(record.of::<MovementFields>().next_graph_id);
        let place_of = |point: u32| here::map().and_then(|map| map.graph().vertices().get(point as usize)).map(|vertex| vertex.level_point);
        if place_of(point).is_some() {
            (*self.me.object.stands_on()).point = point as u16;
        }
        if place_of(next).is_some_and(|place| xr_rs_movement_may_stand(movement, &place, EPS_L)) {
            xr_rs_movement_go_to_point(movement, next);
        }
        assert!(
            here::map().is_some() && here::level(|_, _| ()).is_some(),
            "There is no AI-Map, level graph, cross table, or graph is not compiled into the game graph!"
        );
    }

    unsafe fn is_like_his_character(&self) {
        let him = self.him();
        him.fighter.read_rank(&Section::new(&whole::config(), c"ranks_properties"), self.person().rank);
        let panic = self.person().character().panic_threshold;
        if !is_zero(panic, EPS_S) {
            (*him.npc.living).panic = panic;
        }
    }

    unsafe fn knows_his_terrain(&self) {
        let terrain = self.person().character().terrain;
        if !terrain.text().is_empty() {
            xr_rs_movement_learn_places(self.him().walker.movement, terrain.c_text());
        }
    }

    /// `net_Destroy`
    unsafe fn goes(&self, deed: Deed) {
        self.leaves_gun();
        self.me.usual(deed);
        assert!(!Wearer::wears_any(self.me.object), "a stalker goes who still wears something");
        Owner::goes(self.owner.get());
        xr_rs_body_leave(self.him().support.cast());
        self.has_armor(None);
    }

    /// `net_Relcase`
    unsafe fn forgets(&self, deed: Deed) {
        let him = self.him();
        self.me.usual(deed);
        let Some(other) = Object::new(deed.with()) else { return };
        him.look_forgets(other.id());
        him.way_forgets(other);
        him.fighter.forget(other.address());
        if object_of_item(him.fighter.view().weapon.get().cast_mut()).is_some_and(|weapon| weapon.id() == other.id()) {
            him.fighter.lose_weapon();
        }
        if him.does_live() {
            if let Some(squad) = him.squad() {
                squads::xr_rs_stalker_squad_forget(squad, other.address(), other.id(), null());
            }
            xr_rs_support_forget(him.support, other);
        }
    }

    /// `renderable_Render`
    unsafe fn is_drawn(&self, deed: Deed) {
        self.me.usual(deed);
        Owner::draws(self.owner.get(), deed.with());
    }

    /// `net_Export`
    unsafe fn exports(&self, deed: Deed) {
        let him = self.him();
        let packet = deed.packet();
        him.npc.tells(packet);
        self.talks.with_first_dialog(|dialog| packet.w_string_z(dialog).expect("room for a stalker"));
    }

    // ---- what he does from frame to frame ----

    /// What a person does besides others
    unsafe fn takes_step(&self, what: Step, a: u32, killer: Option<Object>) -> Option<u32> {
        let him = self.him();
        let thing = |at: u32| him.bag.all.get(at as usize).expect("a thing that he has");
        match what {
            Step::Step => xr_rs_walker_goes(&*him.feet, false),
            Step::HasThingsToDo => return Some(him.has(Is::Handling).into()),
            Step::UseHands => {
                him.with_hands(|hands, w| hands.update(w));
                return Some(1);
            }
            Step::EmptyHands => him.handle_thing(rules::object::IDLE, None),
            Step::Speed => return Some(him.moving_speed().to_bits()),
            Step::Gait => return Some(him.moves.now().movement.get()),
            Step::Mood => return Some(him.moves.now().mental.get()),
            Step::Posture => return Some(him.moves.now().body.get()),
            Step::Pant => him.say_line(sound::RUNNING_IN_DANGER, [0; 4]),
            Step::ChooseSight => {
                him.choose_look();
                return Some(1);
            }
            Step::LookAhead => him.look_on(),
            Step::Recoil => {
                let recoil = &mut *self.recoil.get();
                if recoil.angles().is_some() {
                    recoil.update((*engine_device::data()).time.delta);
                }
            }

            // ---- an update that is planned ----
            Step::EndAnimations => him.is_animated(Motion::Tell),
            Step::AskAboutPlayer => him.asks_about_player(),
            Step::UpdateSquad => {
                // A corpse that lives again may have none.
                if let Some(squad) = him.squad() {
                    squads::xr_rs_stalker_squad_update(squad, null());
                }
            }
            Step::LearnFromFriends => {
                him.mind().learn_from_friends(World::of(him.mind()));
            }
            Step::NotePlayer => {
                let sees = player().is_some_and(|player| him.mind().sees(player.address() as usize, true, World::of(him.mind())));
                self.sees_player.store(sees, Relaxed);
            }
            Step::FeelAround => {
                let ball = self.me.object.bounds_now();
                senses::feel(self, ball.p, ball.r)
            },
            Step::UpdateOwner => Owner::frame(self.owner.get()),
            Step::Plan => {
                let _ = him.brain.update(); // what was thrown ends it for this time
            }
            Step::ChoosePath => him.walk(),

            // ---- death ----
            Step::Stop => him.lets_go_of_doors(),
            Step::TellFriends => him.tell_hitter(killer),
            Step::ScreamsWhenDead => return Some(him.fighter.get(Setting::HasDeathSound)),
            Step::Scream => {
                him.talk(crate::rules::voices::Occasion::Death, killer, null(), [0; 4]);
            }
            Step::MayHoldTrigger => return Some(him.fighter.get(Setting::MayHoldTrigger)),
            Step::HasStrapped => return Some(him.has(Is::NotingStrapped).into()),
            Step::Random => return Some(everybody().random().rand_i_range(0, a as i32) as u32),
            Step::HoldTrigger => him.fighter.set(Setting::HoldsTrigger, (a != 0).into()),
            Step::LeaveVehicle => self.leaves_gun(),
            Step::CloseSlots => him.bag.use_slots(false),
            Step::HasWeapon => return Some(gun(him.active()).is_some().into()),
            Step::ThingCount => return Some(him.bag.all.len() as u32),
            Step::IsAmmo => return Some(gun(him.active()).is_some_and(|gun| gun.takes(thing(a).object())).into()),
            Step::DestroyThing => whole::send_event(ev::DESTROY, thing(a).id(), |_| ()),
            _ => return None,
        }
        Some(0)
    }

    /// Turns his head to the player, on a thread that moves bones
    unsafe fn looks_at_player(&self, bone: *mut Matrix) {
        let him = self.him();
        let is_wounded = him.fighter.get(Setting::IsWounded) != 0;
        let Some(player) = player().filter(|_| him.does_live() && !is_wounded && (*bone).is_valid()) else { return };
        let watches = rules::watches(
            player.position().distance_to(self.me.object.position()),
            NPCsLookAtActorMinDistance.get(),
            NPCsLookAtActor.get() != 0 && self.sees_player.load(Relaxed),
            him.fighter.get(Setting::MayLookAtPlayer) != 0,
        );
        let eyes = watches.then(|| {
            Player::of(player).expect("the player").is_seen_from()
        });
        him.fighter.turn_head(&mut *bone, &self.me.object.place(), eyes, now(), (*engine_device::data()).time.delta);
    }

    /// `destroy_anim_mov_ctrl`: an animation does not move him any more, and he looks where it has left him.
    pub(crate) unsafe fn is_let_go(&self) {
        let him = self.him();
        if !him.does_live() || self.me.object.goes() {
            return;
        }
        let body = him.body.read_unaligned().current;
        change(him.head, |head| {
            (head.current.yaw, head.target.yaw) = (body.yaw, body.yaw);
            (head.current.pitch, head.target.pitch) = (body.pitch, body.pitch);
        });
        him.journey.is_outdated();
        him.walk();
    }

    // ---- his model and outfit ----

    /// `None`: none of them. What his model says of them comes first.
    unsafe fn wears(&self, immunities: Option<&CStr>, bones: Option<&CStr>) {
        let him = self.him();
        if let Some(name) = immunities {
            assert!(self.me.game.has_section(name), "{name:?}");
            condition::read_immunities(&Section::new(&whole::config(), name), false, &mut (*him.npc.condition).immunities);
        }
        if let Some(name) = bones {
            let before = self.armor.replace(null());
            let before = (!before.is_null()).then(|| Box::from_raw(before.cast_mut()));
            self.has_armor(Some(xr_rs_bones_read(before, name.as_ptr(), self.me.object.visual())));
        }
    }

    unsafe fn wears_as_model_says(&self) {
        let own = models::settings(self.him().bones());
        if own.is_null() {
            return;
        }
        let config = self.me.config_at(own);
        let immunities = self.me.has_section(own, c"immunities").then(|| Section::new(&config, c"immunities"));
        let bones = self.me.has_section(own, c"bone_protection").then(|| Section::new(&config, c"bone_protection"));
        self.wears(
            immunities.as_ref().map(|from| from.ask_text(c"immunities_sect", true).unwrap_or_default()),
            bones.as_ref().and_then(|from| from.ask_text(c"bones_protection_sect", false)),
        );
    }

    /// `ResetBoneProtections`: of the outfit, or as usual
    unsafe fn wears_outfit(&self, immunities: Option<&CStr>, bones: Option<&CStr>) {
        let own = models::settings(self.him().bones());
        let config = (!own.is_null()).then(|| self.me.config_at(own));
        let of_model = |section: &CStr, line: &CStr| {
            let config = config.as_ref().filter(|_| self.me.has_section(own, section))?;
            Section::new(config, section).ask_text(line, false).map(CStr::to_owned)
        };
        let of_model = [of_model(c"immunities", c"immunities_sect"), of_model(c"bone_protection", c"bones_protection_sect")];
        self.wears(
            of_model[0].as_deref().or(immunities).or(Some(c"stalker_immunities")),
            of_model[1].as_deref().or(bones).or(Some(c"stalker_damage")),
        );
    }

    /// `ChangeVisual`
    pub(crate) unsafe fn looks_like(&self, name: &CStr) {
        let (him, object) = (self.him(), self.me.object);
        if name.is_empty() || object.visual_name().c_str() == Some(name) {
            return;
        }
        crate::things::change_model(object, crate::configs::shared(name.to_bytes()));
        if !him.motions().is_null() {
            let section = object.section().c_text();
            if him.does_live() {
                xr_rs_walker_read(&*him.feet, section);
            } else {
                xr_rs_body_die(him.support.cast(), false);
            }
            object.as_living().reads_again(CStr::from_ptr(section));
            self.wears_outfit(None, None);
            Wearer::hang_again(object);
            xr_rs_support_change(him.support);
            him.takes_model(self.person().character().crouch_type);
            xr_rs_movement_read(him.walker.movement, section);
        }
        models::calculate_anew(him.bones());
    }

    // ---- how he fights ----

    pub(crate) unsafe fn fires(&self, weapon: Option<Object>) {
        let recoil = self.recoil.get();
        (*recoil).seed(self.seed.get(), (*engine_device::data()).frame);
        if let Some(gun) = weapon.and_then(crate::items::gun::Arm::of) {
            gun.recoils(&mut *recoil);
        }
        self.him().tell_shot(weapon);
    }

    // ---- what scripts order ----

    /// `bfAssignMovement`
    unsafe fn obeys_way(&self, order: &Order) {
        let him = self.him();
        him.handle_shots(order.object.action as u32, None, &ANY_SHOTS);
        let wanted = him.moves.wanted();
        wanted.path.set(him.moves.now().path.get());
        wanted.smooth.set(order.go.path as u32);
        wanted.body.set(order.go.body as u32);
        wanted.movement.set(order.go.gait as u32);
        wanted.mental.set(order.motion.mood as u32);
        him.look_as_told(order.look.kind as u32, order.look.at);
        him.walk();
        him.choose_look();
    }

    // ---- his squad ----

    /// `on_before_change_team`: he will fight in the new squad as he did in the old one.
    pub(crate) unsafe fn leaves_squad(&self) {
        let him = self.him();
        if let Some(squad) = him.squad() {
            him.fighter.set(Setting::FoughtInSquad, squad.is_fighting(him.it).into());
        }
    }

    pub(crate) unsafe fn has_joined_squad(&self) {
        let him = self.him();
        if let Some(squad) = him.squad().filter(|_| him.fighter.get(Setting::FoughtInSquad) != 0) {
            squad.set_fighting(him.it, true);
        }
    }

    // ---- the gun on a stand ----

    pub(crate) fn gun_on_stand(&self) -> Option<Object> {
        Object::new(self.gun.get())
    }

    unsafe fn on_gun(&self, what: What, with: *mut c_void) -> bool {
        let gun = Object::new(self.gun.get()).and_then(|gun| gun.whole::<Stand>());
        gun.is_some_and(|gun| Stand::does(gun, Deed::of(what, 0, with)))
    }

    /// `use_HolderEx`. Nothing: he leaves it. He can only use a gun that stands on the ground.
    pub(crate) unsafe fn uses(&self, what: Option<Object>) -> bool {
        let (him, me) = (self.him(), self.me.object);
        let Some(object) = what else {
            self.leaves_gun();
            return true;
        };
        let Some(gun) = object.whole::<Stand>().filter(|_| self.gun.get().is_null()) else { return false };
        if !Stand::does(gun, Deed::of(What::Boards, 0, me.address())) {
            return false;
        }
        self.gun.set(object.address());
        him.animations.drop_scripts();
        let wanted = him.moves.wanted();
        wanted.movement.set(STANDS);
        wanted.mental.set(FREE);
        wanted.body.set(UPRIGHT);
        stand::poses(gun);
        true
    }

    /// `detach_Holder`
    unsafe fn leaves_gun(&self) {
        if self.gun.get().is_null() {
            return;
        }
        let mut exit = Vec3::ZERO;
        self.on_gun(What::WayOut, (&raw mut exit).cast());
        xr_rs_body_put(self.him().support.cast(), &Matrix { c: exit, ..self.me.object.place() });
        self.on_gun(What::Alights, null_mut());
        self.gun.set(null_mut());
    }
}

/// The angles are packed to single bytes there.
unsafe fn change(turn: *mut Turn, how: impl FnOnce(&mut Turn)) {
    let mut now = turn.read_unaligned();
    how(&mut now);
    turn.write_unaligned(now);
}

/// SAFETY: the head of a stalker, tied to him
unsafe extern "C-unwind" fn turns_head(bone: *mut Instance) {
    let him = &*(*bone).callback_param().cast::<Stalker>();
    him.looks_at_player(Instance::matrices(bone).0);
}

impl Whole for Stalker {
    const IS: u32 = 0;
    const WANTS: u32 = What::Reads.bit()
        | What::ReadsAgain.bit()
        | What::BeginsAgain.bit()
        | What::Forgets.bit()
        | What::Drawn.bit();

    unsafe fn new(me: Me) -> Stalker {
        Stalker {
            parts: MaybeUninit::zeroed(),
            me,
            owner: Cell::new(null_mut()),
            talks: Talks::new(me.object, false),
            touched: Touching::default(),
            recoil: UnsafeCell::new(Recoil::at_rest()),
            armor: Cell::new(null()),
            gun: Cell::new(null_mut()),
            seed: Cell::new(0),
            sees_player: AtomicBool::new(false),
        }
    }

    unsafe fn does(it: *mut Stalker, deed: Deed) -> bool {
        let it = &*it;
        let owner = it.owner.get();
        match deed.what {
            What::Comes => return it.comes(deed),
            What::Goes => it.goes(deed),
            What::Reads => it.reads(deed),
            What::ReadsAgain => it.reads_again(deed),
            What::BeginsAgain => it.begins_again(deed),
            What::Forgets => it.forgets(deed),
            What::Drawn => it.is_drawn(deed),
            What::Exports => it.exports(deed),
            What::Hit => it.him().be_hit(deed.blow()),
            What::SaveState => {
                it.me.usual(deed);
                support::xr_rs_support_saves(it.him().support, deed.packet());
            }
            What::Save => {
                it.me.usual(deed);
                Owner::save(owner, deed.packet());
                it.him().brain.save(deed.packet()).expect("room for what he thinks");
            }
            What::Load => {
                it.me.usual(deed);
                Owner::load(owner, deed.with());
                it.him().brain.load(deed.with().cast());
            }
            What::Event => {
                it.me.usual(deed);
                if deed.which as u16 == ev::INFO_TRANSFER {
                    Owner::event(owner, deed.packet());
                }
                it.him().hear(deed.which as u16, deed.packet());
            }
            _ => return it.me.usual(deed),
        }
        true
    }
}

impl Nature for Stalker {
    fn sort(&self) -> Sort {
        Sort::Person
    }

    unsafe fn watches(&self, other: Object) -> bool {
        crate::crews::is_alive(self.me.object) && (other.is(Kind::EntityAlive) || other.is(Kind::InventoryItem))
    }

    unsafe fn follows(&self, npc: &Npc, part: Part, order: *mut Order) {
        let usual = || (*npc.orders).follow(part, order);
        let him = self.him();
        match part {
            Part::Move if usual() => self.obeys_way(&*order),
            Part::Look if usual() => _ = him.obey_look(&mut (*order).look),
            Part::Object => {
                let is_wanted = usual();
                him.obey_handling(&mut (*order).object, is_wanted);
            }
            Part::Motion if usual() && *(*order).motion.name.text().0 != 0 => {
                him.animations.reset(Moving::Torso as u32);
                him.animations.reset(Moving::Legs as u32);
            }
            Part::Move | Part::Look | Part::Motion => {}
            _ => _ = usual(),
        }
    }

    unsafe fn is_let_go(&self) {
        Stalker::is_let_go(self);
    }

    unsafe fn takes(&self, _: &Npc, step: Step, a: u32, killer: Option<Object>) -> Option<u32> {
        self.takes_step(step, a, killer)
    }

    unsafe fn poses(&self) {
        if !engine_device::is_paused() {
            self.him().is_animated(Motion::Frame);
        }
    }

    unsafe fn head(&self) -> Option<*const Turn> {
        Some(self.him().head)
    }

    unsafe fn turns(&self, _: &Npc, time: f32) {
        self.him().turn_gaze(time);
    }

    /// Through sights he sees farther, and at a gun on a stand as far as that lets him.
    unsafe fn looks_through(&self, range: &mut f32, angle: &mut f32) {
        let him = self.him();
        if him.has(Is::UsingSights) {
            let sight = gun(him.active()).expect("he looks through it").sight();
            (*range, *angle) = (*range * sight.0, *angle * sight.1);
        }
        if let Some(gun) = Object::new(self.gun.get()).and_then(|gun| gun.whole::<Stand>()) {
            *range = stand::range(gun, him.object, *range);
        }
    }

    unsafe fn rides(&self) -> bool {
        !self.gun.get().is_null()
    }

    /// Is this enemy his to fight, or has somebody else of his squad got it already?
    unsafe fn minds_enemy(&self, who: Object) -> bool {
        let him = self.him();
        him.squad().is_none_or(|squad| !squad.is_fighting(him.it) || squads::xr_rs_stalker_squad_is_taken(squad, who.address(), him.it) != 0)
    }

    unsafe fn enemy_changes(&self) {
        self.him().fighter.doubt_cover();
    }

    unsafe fn wants(&self, thing: Object) -> bool {
        self.him().wants(thing)
    }

    /// The nearest is the best. Never 0
    unsafe fn rates(&self, thing: Object) -> f32 {
        let distance = self.me.object.position().distance_to_sqr(thing.position());
        if distance.abs() < EPS_S { EPS_L } else { distance }
    }

    unsafe fn may_show_wound(&self) -> bool {
        self.him().has(Is::ShowingWound)
    }

    unsafe fn shows_wound(&self, _: &Npc) {
        self.him().show_wound(true);
    }
}

impl Parts {
    /// The stalker who has these
    pub(crate) unsafe fn whole(&self) -> &Stalker {
        &*self.object.whole::<Stalker>().expect("he is a stalker")
    }

    /// `use_HolderEx`: a gun that stands on the ground, or nothing any more
    pub(crate) unsafe fn uses_gun(&self, gun: Option<Object>) -> bool {
        self.whole().uses(gun)
    }

    /// `ResetBoneProtections`: sections, or null for what his model says
    ///
    /// # Safety
    /// They are texts.
    pub(crate) unsafe fn wears(&self, immunities: *const c_char, bones: *const c_char) {
        let [immunities, bones] = [immunities, bones].map(|name| (!name.is_null()).then(|| CStr::from_ptr(name)));
        self.whole().wears_outfit(immunities, bones);
    }

    /// The gun goes, or he leaves it.
    pub(crate) unsafe fn leaves_gun(&self) {
        self.whole().leaves_gun();
    }

    /// `on_weapon_shot_start`
    pub(crate) unsafe fn fires(&self, gun: Object) {
        self.whole().fires(Some(gun));
    }

    /// `unlimited_ammo`
    pub(crate) unsafe fn shoots_endlessly(&self) -> bool {
        self.has_endless_ammo() && self.does_live()
    }

    /// `tfGetRelationType`. None: as for others
    pub(crate) unsafe fn relation_to(&self, other: Object) -> Option<u32> {
        const NOT_KNOWN: u32 = u32::MAX;
        let other = Owner::of(other).filter(|_| !other.is(Kind::BaseMonster))?;
        let me = Owner::of(self.object).expect("a stalker has things");
        Some(relations::relation(&Owner::person(me), &Owner::person(other))).filter(|&relation| relation != NOT_KNOWN)
    }
}

pub mod ffi {
    //! For `src/xrGame/ai/stalker/ai_stalker.h`: what only a stalker has. `him` is his [`Parts`].
    use super::*;

    macro_rules! entries {
        ($($(#[$about:meta])* fn $name:ident($him:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            $(#[$about])*
            /// # Safety
            /// He is there, and so is all that is given.
            #[no_mangle]
            pub unsafe extern "C-unwind" fn $name($him: &Parts $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        fn xr_rs_stalker_setting(him, which: Setting) -> u32 { him.fighter.get(which) }
    }
}
