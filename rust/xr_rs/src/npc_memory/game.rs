//! What the game answers to those who see, hear and remember ([`Mind`]), and what it does for them. Port of the answers of `CNpcMind`, and of
//! what `CMemoryManager`, `CVisualMemoryManager`, `CHitMemoryManager`, `CEnemyManager` and `CItemManager` of `src/xrGame` asked of others.
//! What only C++ knows is a [`Need`], which `src/xrGame/xr_rs_minds.cpp` answers.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::ears::Sound;
use super::eyes::{Eye, Steps};
use super::mind::{Ask, Mind, World};
use super::{Hit, Memory, Place};
use crate::crews::ratings::judge;
use crate::crews::{being, is_alive, is_hidden, is_wounded, mind};
use crate::engine_device::data;
use crate::game_settings::*;
use crate::graphics::{self, hands as models};
use crate::math::{scalar::deg2rad, Vec3};
use crate::navigation::here::level;
use crate::object::{Kind, Object};
use crate::rules::enemies::{self, Ask as EnemiesAsk, Patience};
use crate::rules::npc_items::{self, Ask as ItemsAsk};
use crate::rules::voices::{self, Ask as Friends};
use crate::rules::Game;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::calls::Function;
use crate::scripts::records::GameObject;
use crate::common_npc::Npc;
use crate::mutants::beast::Beast;
use crate::player::Player;
use crate::items::bag::Carried;
use crate::senses::{xr_rs_eyes_clear, xr_rs_eyes_seen};
use crate::stalkers::moves::IN_DANGER;
use crate::stalkers::parts::Parts;
use crate::whole::game;
use core::ffi::c_void;
use core::mem::transmute;
use crate::scripts::bind::offer::New;
use crate::leftovers::spawn_waits::{self, Then};
use crate::scripts::listeners::Event;
use crate::scripts::ordered::xr_rs_ordered_hear;

fn of(object: u64) -> Object {
    Object::new(object as *mut c_void).expect("asked about somebody")
}

pub(crate) fn as_number(object: Option<Object>) -> u64 {
    object.map_or(0, |object| object.address() as u64)
}

fn stalker<'a>(me: Object) -> Option<&'a Parts> {
    Parts::of(me)
}

fn npc(me: Object) -> &'static Npc {
    Npc::of(me).expect("he sees and hears by himself")
}

/// `SetActorVisibility`: so much `me` sees of the player.
pub(crate) unsafe fn warn_player(me: Object, value: f32) {
    if let Some(player) = crate::things::viewer().and_then(crate::player::Player::of) {
        player.update().seen_by(me.id(), value);
    }
}

/// `tfGetRelationType`: `ALife::ERelationType` of one who is alive to another
pub(crate) unsafe fn relation(me: Object, other: Object) -> u32 {
    if me.is(Kind::Trader) {
        return crate::creatures::trader::relation(me, other);
    }
    Parts::of(me).and_then(|him| him.relation_to(other)).unwrap_or_else(|| me.as_living().relation(&other.as_living()) as u32)
}

/// `is_relation_enemy`: an enemy, or a bitter one
pub(crate) unsafe fn is_enemy(me: Object, other: Object) -> bool {
    // A controller has friends among all.
    let is_liked = me.whole::<Beast>().is_some_and(|me| (*me).likes(other.address()));
    !is_liked && matches!(relation(me, other), 2 | 3)
}

pub(crate) unsafe fn face(object: Option<Object>) -> Pointer<GameObject> {
    object.map_or(Pointer(core::ptr::null_mut()), |object| object.for_scripts())
}

/// The cell that it stands on
unsafe fn cell(object: Object) -> u32 {
    (*object.stands_on()).cell
}

/// `accessible`: may he stand where the object is?
unsafe fn may_go_to(me: Object, object: Object) -> bool {
    let ways = &*npc(me).movement;
    ways.may_stand(object.position(), crate::math::EPS_L) && ways.may_enter(cell(object), crate::math::EPS_L)
}

/// `CObjectParams::fill`
unsafe fn place(object: Option<Object>) -> Place {
    match object {
        None => Place { level_vertex_id: u32::MAX, position: Vec3::ZERO },
        Some(object) => Place { level_vertex_id: cell(object), position: crate::ground::middle(object) },
    }
}

unsafe fn eye(m: &Mind, object: Object) -> Eye {
    let mut eye = Eye { range: f32::MAX, field_of_view: f32::MAX, ..Eye::default() };
    match m.him() {
        Some(me) => {
            let npc = npc(me);
            let present = &*npc.present;
            let bone = models::bone(models::bones(me.visual().cast()), present.eye_bone.get() as u16);
            eye.at = me.place().transform_tiny((*bone).c);
            let head = (*npc.head()).current;
            eye.direction = if npc.nature().rides() { me.place().k } else { Vec3::from_hp(-head.yaw, -head.pitch) };
            (eye.range, eye.field_of_view) = npc.sights(present.eye_range.get(), deg2rad(present.eye_fov.get()));
        }
        None => {
            (*m.client).eye(&mut eye);
        }
    };
    Eye { object: object.bounds_now().p, ..eye }
}

/// Things do not catch the eye by moving.
fn steps(m: &Mind, object: Object) -> Steps {
    let moments = m.fields().moments(object.address() as usize);
    let count = moments.all().len() as u32;
    let (last, previous) = (moments.back(0), if count == 1 { moments.back(0) } else { moments.back(1) });
    Steps {
        previous: previous.place,
        last: last.place,
        previous_time: previous.time,
        last_time: last.time,
        count: if object.is(Kind::EntityAlive) { count } else { 0 },
    }
}

unsafe extern "C-unwind" fn add(to: *mut c_void, object: Object) {
    (*to.cast::<Vec<usize>>()).push(object.address() as usize);
}

/// How fast it is noticed, if a script has a say in it
unsafe fn scripted_impression(m: &Mind, object: Object, told: [f32; 8]) -> u64 {
    let Some(ask) = Function::find(b"visual_memory_manager.get_visible_value") else { return 0 };
    // time_delta, time_quant, luminocity, velocity_factor, velocity, distance, object_distance, always_visible_distance
    let [time, quantum, light, factor, speed, distance, object_distance, always] = told;
    let me = m.him().map(|me| face(Some(me)));
    let value: f32 = ask.ask(((me, face(Some(object))), (time, quantum), light, factor, speed, distance, object_distance, always));
    1 << 32 | u64::from(value.to_bits())
}

fn kind_of(enemy: Object) -> u32 {
    match enemy.is(Kind::Stalker) {
        false => enemies::OTHER_KIND,
        true if is_wounded(enemy) => enemies::WOUNDED_STALKER,
        true => enemies::STANDING_STALKER,
    }
}

pub(crate) fn is_human(who: Object) -> bool {
    who.is(Kind::Stalker) || who.is(Kind::Actor)
}

/// `CEnemyManager::expedient`
fn is_expedient(m: &Mind, me: Object, enemy: Object) -> bool {
    const EXPEDIENCY: u32 = 135;
    let judge = judge();
    (judge.here().him, judge.here().enemy) = (Some(me), Some(enemy));
    judge.step(EXPEDIENCY, 2) != 0 || m.has_hit(enemy.address() as usize)
}

unsafe fn sees_him(who: Object, him: Object) -> bool {
    mind(who).is_some_and(|other| other.sees(him.address() as usize, false, World::of(other)))
}

unsafe fn about_enemy(m: &Mind, enemy: Object, what: EnemiesAsk) -> u32 {
    let me = m.him().expect("the player chooses for himself");
    match what {
        // is this an enemy to fight?
        EnemiesAsk::IsAlive => is_alive(enemy).into(),
        EnemiesAsk::IsVisible => enemy.is_shown_to_ai().into(),
        EnemiesAsk::IsSelf => (me.id() == enemy.id()).into(),
        EnemiesAsk::IsEnemy => is_enemy(me, enemy).into(),
        EnemiesAsk::IsOnLevel => level(|level, _| level.valid(cell(enemy))).unwrap_or(false).into(),
        EnemiesAsk::IsHuman => is_human(me).into(),
        EnemiesAsk::AreTheyHuman => is_human(enemy).into(),
        EnemiesAsk::IsExpedient => is_expedient(m, me, enemy).into(),
        EnemiesAsk::AskScript => m.ask_script_of(|| (face(Some(me)), face(Some(enemy)))).into(),
        // how much he wants to fight this one
        EnemiesAsk::AreTheyWounded => (enemy.is(Kind::Stalker) && is_wounded(enemy) && may_go_to(me, enemy)).into(),
        EnemiesAsk::IsFinisher => m.squad().is_some_and(|squad| squad.is_taken(enemy.address(), me.address()) == Some(true)).into(),
        EnemiesAsk::DoesActorSee | EnemiesAsk::DoTheySee => sees_him(enemy, me).into(),
        EnemiesAsk::SelectedKind => kind_of(enemy),
        _ => unreachable!("nobody asks this about an enemy"),
    }
}

/// The answer to `ask`, as [`Ask`] tells it
///
/// # Safety
/// The objects exist.
pub(super) unsafe fn answer(m: &Mind, ask: Ask, a: u64, b: u64) -> u64 {
    let object = || of(a);
    let me = || m.him().expect("only an NPC asks this");
    let yes = |is: bool| u64::from(is);
    match ask {
        Ask::IsSelfAlive => yes(m.him().is_some_and(is_alive)),
        Ask::IsAlert => stalker(me()).map_or_else(|| yes(npc(me()).nature().is_fighting()), |him| yes(him.moves.now().mental.get() == IN_DANGER)),

        Ask::IsEntity => yes(Object::new(a as *mut c_void).is_some_and(|object| object.is(Kind::EntityAlive))),
        Ask::IsAlive => yes(is_alive(object())),
        Ask::IsStalker => yes(object().is(Kind::Stalker)),
        Ask::IsActor => yes(Object::new(a as *mut c_void).is_some_and(|object| object.is(Kind::Actor))),
        Ask::IsEnemy => yes(is_enemy(me(), object())),
        Ask::Relation => relation(me(), object()).into(),
        Ask::IsOtherTeam => yes(being(object()).team != being(me()).team),
        Ask::HasKiller => yes(being(object()).killer() != u16::MAX),
        Ask::Position => {
            *(b as *mut Vec3) = object().position();
            0
        }
        Ask::Fill => {
            let object = Object::new(a as *mut c_void);
            *(b as *mut Memory) = Memory {
                time: now(),
                previous_time: 0,
                enabled: true,
                object: a as usize,
                object_place: place(object),
                own_place: place(m.him()),
                squad: 0,
            };
            0
        }

        Ask::IsIgnored => yes(object().is(Kind::BaseMonster) && is_hidden(object())),
        Ask::Look => {
            *(b as *mut Eye) = eye(m, object());
            0
        }
        Ask::Steps => {
            *(b as *mut Steps) = steps(m, object());
            0
        }
        Ask::Light => graphics::light_track::brightness_of(object()).to_bits().into(),
        Ask::ScriptedImpression => scripted_impression(m, object(), *(b as *const [f32; 8])),
        Ask::VisionSpeed => g_ai_vision_speed_boost.get().to_bits().into(),
        Ask::LookAround => {
            let mut seen = Vec::new();
            xr_rs_eyes_seen(&*m.vision, (&raw mut seen).cast(), add);
            m.take_view(seen) as u64
        }
        Ask::InView => m.in_view(a as usize) as u64,
        Ask::ActorToWarn => as_number(crate::whole::everybody().player().filter(|&player| is_enemy(me(), player))),
        Ask::WarnActor => {
            warn_player(me(), f32::from_bits(a as u32));
            0
        }

        Ask::IsOwnItem => yes(object().parent().is_some_and(|parent| parent.id() == me().id())),
        Ask::IsCarriedByEntity => yes(object().parent().is_some_and(|parent| parent.is(Kind::EntityAlive))),
        Ask::CarrierRelation => relation(me(), object().parent().expect("somebody carries it")).into(),
        Ask::BeAlarmed => {
            stalker(me()).expect("only stalkers hear their friends").moves.wanted().mental.set(IN_DANGER);
            (*data()).time.delta.to_bits().into()
        }
        Ask::FeelShot => {
            // this is fake!
            m.be_hit(0.0, Vec3::new(0.0, 0.0, 1.0), a as usize, 0, World::of(m));
            0
        }

        Ask::IsUsefulEnemy => yes(npc(me()).nature().minds_enemy(object()) && super::ffi::xr_rs_npc_is_useful_enemy(m, object().address() as usize, core::ptr::null()) != 0),
        // SAFETY: the rules ask, with a question of their own.
        Ask::AboutEnemy => about_enemy(m, object(), transmute::<u32, EnemiesAsk>(b as u32)).into(),
        Ask::Patience => {
            *(a as *mut Patience) = Patience {
                to_somebody: ENEMY_INERTIA_TIME_TO_SOMEBODY.get(),
                to_actor: ENEMY_INERTIA_TIME_TO_ACTOR.get(),
                from_actor: ENEMY_INERTIA_TIME_FROM_ACTOR.get(),
            };
            0
        }
        Ask::TrustScriptFor => enemy_manager_useful_cache_time.get() as u32 as u64,
        Ask::PrepareEstimates => {
            *judge().here() = crate::crews::ratings::Here { him: Some(me()), enemy: Some(object()), item: None, enemy_item: None };
            0
        }
        Ask::TellEnemyChanged => {
            npc(me()).nature().enemy_changes();
            0
        }
        Ask::TellScriptEnemyChanged => {
            if let Some(tell) = Function::find(b"_G.CAI_Stalker__OnEnemySelected") {
                tell.call((face(Some(me())), Object::new(a as *mut c_void).map(|enemy| face(Some(enemy)))));
            }
            0
        }
        Ask::IsEnemyWithId => yes(game().find_any(a as u16).is_some_and(|it| it.is(Kind::EntityAlive) && is_enemy(me(), it))),
        Ask::FriendMind => match object() {
            other if other.is(Kind::Stalker) && !is_enemy(me(), other) => mind(other).map_or(0, |mind| &raw const *mind as u64),
            _ => 0,
        },
        Ask::ShareEnemies => {
            if let Some(squad) = m.squad() {
                squad.share_enemies_now();
            }
            0
        }

        Ask::IsUsefulItem => yes(npc(me()).nature().wants(object())),
        Ask::RateItem => npc(me()).nature().rates(object()).to_bits().into(),
        Ask::IsItemAllowed => yes(may_go_to(me(), object())),

        Ask::DangerFactors => {
            // In the order of `CDangerObject::EDangerType`
            *(b as *mut [f32; 8]) = [
                &g_ai_danger_ricochet_mult,
                &g_ai_danger_attack_sound_mult,
                &g_ai_danger_entity_attacked_mult,
                &g_ai_danger_entity_death_mult,
                &g_ai_danger_corpse_mult,
                &g_ai_danger_attacked_mult,
                &g_ai_danger_grenade_mult,
                &g_ai_danger_enemy_sound_mult,
            ]
            .map(|factor| factor.get());
            0
        }

        Ask::IsWorthSaving => yes(object().is(Kind::EntityAlive) && (!is_alive(object()) || is_enemy(me(), object()))),
        Ask::Find => as_number(game().find_any(a as u16).filter(|it| b == 0 || it.is(Kind::EntityAlive))),
        Ask::AsEntity => as_number(Some(object()).filter(|it| it.is(Kind::EntityAlive))),
        Ask::WaitFor => {
            spawn_waits::wait(a as u16, me().id(), Then::Mind(mind(me()).expect("it is he who asks")));
            0
        }
        Ask::StopWaiting => spawn_waits::stop(a as u16, me().id()).into(),
    }
}

/// `Device.dwTimeGlobal`
pub(super) fn now() -> u32 {
    // SAFETY: the engine has it from the start.
    unsafe { (*data()).time.global_ms }
}

impl Mind {
    /// The NPC, or nobody if it is that of the player or a car
    pub(crate) fn him(&self) -> Option<Object> {
        Object::new(self.own as *mut c_void)
    }

    fn has_hit(&self, who: usize) -> bool {
        self.shared().is_some_and(|shared| shared.look(|lists| super::find_linked::<Hit>(&lists.hits, who, self.fields()).is_some()))
    }

    /// `CMemoryManager::reinit`, and that of the player's eyes
    pub(crate) unsafe fn begin(&self) {
        self.forget();
        if let Some(me) = self.him() {
            xr_rs_eyes_clear(&*npc(me).seeing);
        }
    }

    /// Somebody whom he knows from a saved game is there now.
    pub(crate) unsafe fn meets(&self, object: Object) {
        self.arrived(object.address() as usize, World::of(self));
    }

    /// `CHitMemoryManager::add`. `who`: 0 for nobody
    pub(crate) unsafe fn be_hit(&self, amount: f32, direction: Vec3, who: usize, bone: i16, w: World) {
        let Some(me) = self.him().filter(|&me| is_alive(me)) else { return };
        let by = Object::new(who as *mut c_void);
        if by.is_some_and(|by| by.id() == me.id()) {
            return;
        }
        if let Some(by) = by.filter(|_| amount.abs() >= crate::math::EPS_S) {
            self.shown.last_hit_by.set(by.id());
            self.shown.last_hit_time.set(now());
        }
        me.tell(Event::Hit, (me.for_scripts(), amount, New(direction), face(by), f64::from(bone)));
        self.feel_hit(who, amount, w);
    }

    /// Who hit him last, if that one is still there
    pub(crate) unsafe fn last_hitter(&self) -> Option<Object> {
        let who = self.shown.last_hit_by.get();
        (who != super::NO_ID).then(|| game().find_any(who)).flatten()
    }

    /// The things that he sees lie around
    pub(crate) fn items(&self) -> Vec<usize> {
        self.look(|inner| inner.items.clone())
    }

    /// `CSoundMemoryManager::feel_sound_new`. `speaker`: the stalker who says it, or 0 for other sounds
    pub(super) unsafe fn hear_all(&self, sound: &Sound, speaker: usize, w: World) {
        let Some(me) = self.him().filter(|_| self.shared().is_some()) else { return };
        if let Some(speaker) = Object::new(speaker as *mut c_void).filter(|_| self.is_stalker) {
            self.hear_friend(me, speaker, w);
        }
        xr_rs_ordered_hear(&*npc(me).orders, Object::new(sound.object as *mut c_void), sound.kind as i32, &sound.position, sound.power);
        self.hear(sound, w);
    }

    /// `CStalkerSoundDataVisitor`: what a stalker shouts tells him whom that one fights or what he is afraid of.
    unsafe fn hear_friend(&self, me: Object, speaker: Object, w: World) {
        let Some(other) = mind(speaker) else { return };
        let their_enemy = || Object::new(other.enemy(World::of(other)) as *mut c_void);
        let game = |what: Friends, _: u32, _: u32| -> u32 {
            match what {
                Friends::HasEnemy => self.enemy(w) != 0,
                Friends::IsFriend => !is_enemy(me, speaker),
                Friends::HasFriendEnemy => their_enemy().is_some(),
                Friends::HasDanger => self.danger().is_some(),
                Friends::HasFriendDanger => other.danger().is_some(),
                Friends::TakeDanger => {
                    if let Some(danger) = other.danger() {
                        self.add_danger(&danger, w);
                    }
                    false
                }
                Friends::IsFriendsEnemyGone => their_enemy().is_some_and(Object::goes),
                Friends::IsFriendsEnemyHis => their_enemy().is_some_and(|enemy| is_enemy(me, enemy)),
                Friends::IsFriendAlive => is_alive(speaker),
                Friends::IsAlive => is_alive(me),
                Friends::TakeEnemy => {
                    self.be_told_by(other, as_number(their_enemy()) as usize, w);
                    false
                }
                _ => false,
            }
            .into()
        };
        voices::hear(Game(&game));
    }

    /// `CItemManager::useful`
    pub(crate) unsafe fn may_want(&self, item: Object) -> bool {
        let me = self.him().expect("only an NPC wants things");
        let answer = |what: ItemsAsk, _: u32, _: u32| -> u32 {
            match what {
                ItemsAsk::IsDestroyed => item.goes(),
                ItemsAsk::IsEnabled => item.is_enabled(),
                ItemsAsk::HasPlace => true,
                ItemsAsk::IsVisible => item.is_shown_to_ai(),
                ItemsAsk::IsNpcDestroyed => me.goes(),
                // we do not want to keep in memory attached objects
                ItemsAsk::IsNpcCarried => me.parent().is_some(),
                ItemsAsk::UsesPlaces => item.uses_cells(),
                ItemsAsk::IsForNpcs => item.part(Kind::InventoryItem).is_some_and(|item| Carried::of_class(item.as_ptr()).is_for_npcs()),
                ItemsAsk::IsStalker => self.is_stalker,
                ItemsAsk::CanBeTaken => {
                    let thing = item.part(Kind::InventoryItem).map_or(core::ptr::null_mut(), |it| it.as_ptr());
                    stalker(me).expect("only stalkers take things").can_take(thing)
                }
                ItemsAsk::HasEnemy => self.enemy(World::of(self)) != 0,
                ItemsAsk::IsPositionAllowed => (*npc(me).movement).may_stand(item.position(), crate::math::EPS_L),
                ItemsAsk::IsVertexAllowed => (*npc(me).movement).may_enter(cell(item), crate::math::EPS_L),
                ItemsAsk::HasLevel => level(|_, _| ()).is_some(),
                ItemsAsk::IsVertexValid => level(|level, _| level.valid(cell(item))).unwrap_or(false),
                ItemsAsk::IsInsideVertex => level(|level, _| level.inside(cell(item), item.position())).unwrap_or(false),
                _ => false,
            }
            .into()
        };
        npc_items::is_useful(Game(&answer))
    }
}

/// `CMemoryManager::memory`: when an NPC last knew of an object. 0 for the dead, and if he does not know it
pub(super) fn last_time(m: &Mind, object: usize) -> u32 {
    let shared = m.shared().filter(|_| m.him().is_some_and(is_alive));
    shared.map_or(0, |shared| shared.look(|lists| lists.recall(m.fields().id(object), m.fields()).last.map_or(0, |last| last.time)))
}

/// `feel_vision_mtl_transp`: how much of a look goes through the material of a bone, or of a triangle of the level if there is no object
///
/// # Safety
/// The object is there.
pub(crate) unsafe fn transparency(object: Option<Object>, element: u32) -> f32 {
    let material = match object {
        None => crate::area::wall_material(element as i32),
        Some(object) if object.visual().is_null() => return 1.0,
        Some(object) => match models::bones(object.visual().cast()) {
            bones if bones.is_null() => return 1.0,
            bones => models::material(bones, element as u16),
        },
    };
    crate::physics::hands::lets_see(material)
}
