//! What a stalker does because his planners say so, and what they ask about him. It was `xr_rs_stalker.cpp`, `stalker_planner.cpp` and
//! `xr_rs_voices.cpp`. The rules are in [`rules::stalker`](crate::rules::stalker), [`rules::world`] and [`rules::voices`]. What Rust knows of him
//! by itself is answered in [`himself`](super::himself) before anything gets here.

use super::fighter::Setting;
use super::himself::Himself;
use super::looks::{sort, Look};
use super::parts::{Item, Parts};
use super::world::*;
use crate::alife::game::life;
use crate::creatures::player;
use super::smart_covers::{Cover, CoverPoint, SMART};
use super::squads::ffi::*;
use super::states::Storage;
use super::thinking::{Action, Room, Stalker};
use crate::area::{pick, target};
use crate::game_settings::*;
use crate::game_sound::voices::random32;
use crate::hit::{kind, Blow};
use crate::math::{Vec3, EPS_L};
use crate::navigation::here;
use crate::navigation::movement::*;
use crate::npc_memory::Memory;
use crate::object::{Kind, Object};
use crate::rules::orders::object as act;
use crate::rules::plans::{Plan, Property};
use crate::rules::stalker::makeup::{self, PlanMoment};
use crate::rules::stalker::{self as rules, Ask, Deed, Held, Item as Which, Place, Search, Stage};
use crate::npc_memory::mind::World;
use crate::rules::voices::{self, Occasion};
use crate::rules::{world, Game};
use crate::scripts::bind::offer::{New, Pointer};
use crate::scripts::calls::Function;
use crate::scripts::records::GameObject;
use crate::whole;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use ffi::xr_rs_random32;
use core::sync::atomic::{AtomicU32, Ordering};

/// `INV_SLOT_2`, `GRENADE_SLOT`, `BOLT_SLOT`
const PISTOLS: usize = 2;
const GRENADES: usize = 4;
const BOLTS: usize = 6;
/// `CWeapon::eReload`
const RELOADS: u32 = 7;
/// How far ahead he throws a bolt, and looks
const AHEAD: f32 = 10.0;
/// What his planner asks for `GrenadeId` if there is none
const NOBODY: u32 = u32::MAX;

/// `::Random32`
static AI_RANDOM: AtomicU32 = AtomicU32::new(0);

/// What a search for a cover is about. `XrRsStalkerWish`
#[repr(C)]
pub(super) struct Wish {
    pub(super) evaluator: Evaluator,
    /// 0: he may go anywhere. 1: only where nobody of his squad is. 2: his squad does not hear of it, too
    pub(super) minds_squad: u32,
    /// `setup`: from whom, where he was himself, distances and an angle, and a cell
    pub(super) danger: Vec3,
    pub(super) own: Vec3,
    pub(super) limits: [f32; 3],
    pub(super) cell: u32,
    /// Around where
    pub(super) middle: Vec3,
    pub(super) radius: f32,
}

#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Evaluator {
    Far, Close, Angle, Ambush, Best,
}

/// What only some of the questions need
struct Asked<'a> {
    him: &'a Parts,
    himself: &'a Himself,
    /// Of the planner that asks, if one does
    plans: *const Storage,
    room: Option<&'a Cell<Room>>,
    /// From BestCover, FindCover or GroupCover on
    cover: Cell<*const CoverPoint>,
    task: Cell<Task>,
    point_cell: Cell<u32>,
    zones: RefCell<Vec<u16>>,
}

pub(super) fn object(address: impl TryInto<usize>) -> Option<Object> {
    Object::new(address.try_into().ok().expect("an address") as *mut c_void)
}

/// `KNIFE_SLOT`, the first one
const KNIFE_SLOT: u32 = 1;

fn axis(place: Vec3, which: u32) -> u32 {
    [place.x, place.y, place.z][which as usize].to_bits()
}

impl Parts {
    unsafe fn in_slot(&self, slot: usize) -> Item {
        self.bag.thing_in(slot as u16).item()
    }

    unsafe fn enemy(&self) -> Option<Object> {
        object(self.with_himself(|himself| himself.enemy()))
    }

    /// The cover that his squad has given him
    unsafe fn cover_of_squad(&self) -> *const CoverPoint {
        self.squad().map_or(null_mut(), |squad| xr_rs_stalker_squad_cover(squad, self.it)).cast()
    }

    unsafe fn seek_cover(&self, wish: &Wish) -> *const CoverPoint {
        self.look_for_cover(wish)
    }

    unsafe fn is_seen_by(&self, who: Option<Object>) -> bool {
        let mind = who.and_then(crate::crews::mind);
        mind.is_some_and(|mind| mind.sees(self.object.address() as usize, false, World::of(mind)))
    }

    unsafe fn may_stand(&self, place: Vec3) -> bool {
        xr_rs_movement_may_stand(self.walker.movement, &place, EPS_L)
    }

    unsafe fn may_enter(&self, cell: u32) -> bool {
        xr_rs_movement_may_enter(self.walker.movement, cell, EPS_L)
    }

    /// `wounded(restrictions)`: does this one lie wounded where `by` may go?
    unsafe fn lies_wounded_for(&self, by: &Parts) -> bool {
        self.fighter.get(Setting::IsWounded) != 0
            && by.may_stand(self.object.position())
            && by.may_enter((*self.object.stands_on()).cell)
    }

    // ---- what he says ----

    /// `CSoundPlayer::play`, with the longest and shortest time before it begins, and after it ends
    pub(super) unsafe fn play_sound(&self, sound: u32, times: [u32; 4]) {
        self.say_line(sound, times);
    }

    /// Has him say what fits, if anything does. `whom`: whom or what it is about. `times`: for occasions that have none of their own
    pub(super) unsafe fn talk(&self, occasion: Occasion, whom: Option<Object>, plans: *const Storage, times: [u32; 4]) -> bool {
        use voices::Ask;
        let grenade = if occasion == Occasion::Grenade { grenade(whom) } else { Grenade::default() };
        let creature = || whom.filter(|whom| whom.is(Kind::EntityAlive));
        let is_enemy = |who| self.is_enemy(who);
        let game = |what, _, _| -> u32 {
            match what {
                Ask::HasEnemy => self.enemy().is_some().into(),
                Ask::IsEnemyHuman => is_human(self.enemy().expect("there is an enemy")).into(),
                Ask::IsEnemyVisible => self.with_himself(|himself| himself.sees(himself.enemy())).into(),
                Ask::EnemyDistance => {
                    self.object.position().distance_to_sqr(self.with_himself(|himself| himself.place_of(himself.enemy()))).to_bits()
                }
                Ask::MayTalk => self.squad().is_some_and(|squad| xr_rs_stalker_squad_may_talk(squad, core::ptr::null()) != 0).into(),
                Ask::IsInGroup => self.squad().is_some_and(|squad| squad.member_count() > 1).into(),
                Ask::MemberCount => self.squad().map_or(0, |squad| squad.member_count()),
                Ask::FighterCount => self.squad().map_or(0, |squad| squad.fighter_count()),
                Ask::EnemyCount => self.squad().map_or(0, |squad| squad.enemy_count()),
                Ask::IsWounded => self.fighter.get(Setting::IsWounded),
                Ask::IsUnnoticed => plans.as_ref().is_some_and(|plans| plans.get(Property::UseSuddenness as u32)).into(),
                Ask::IsAttackingFromSide => self.squad().is_some_and(|squad| squad.detour_count() != 0).into(),
                Ask::MakesFireSense => self.does_fire_make_sense().into(),
                Ask::IsGrenade => grenade.is_there.into(),
                Ask::IsThrowerThere => grenade.thrower.is_some().into(),
                Ask::IsThrowerEnemy => is_enemy(grenade.thrower).into(),
                Ask::GrenadeDistance => whom.map_or(0.0, |whom| whom.position().distance_to(self.object.position())).to_bits(),
                Ask::GrenadeTime => grenade.end,
                Ask::IsMemberAlive => self.stalker(whom).is_some_and(|member| member.does_live()).into(),
                Ask::IsHitByCreature => creature().is_some().into(),
                Ask::IsHitByEnemy => is_enemy(creature()).into(),
                Ask::IsKilledByAnomaly => self.is_deadly_anomaly(whom).into(),
                _ => 0,
            }
        };
        let [max_start, min_start, max_stop, min_stop] = times;
        let mut line = voices::Line { sound: NOBODY, max_start, min_start, max_stop, min_stop };
        voices::say(occasion, now(), &mut line, Game(&game));
        if line.sound == NOBODY {
            return false;
        }
        self.play_sound(line.sound, [line.max_start, line.min_start, line.max_stop, line.min_stop]);
        true
    }

    // ---- one of his planners ----

    pub(super) unsafe fn decide(&self, deed: Deed, stage: Stage, room: &Cell<Room>, action: &Action, above: *const Storage) {
        self.with_himself(|himself| {
            himself.asked_by(action.notes(), above, action);
            let asked = Asked::new(self, himself, core::ptr::null(), Some(room));
            let mut note = room.get().note;
            let answer = |what, a, b| asked.answer(what, a, b);
            himself.play(Game(&answer), |game| rules::act(deed, stage, &mut note, game));
            room.set(Room { note, ..room.get() });
        })
    }

    pub(super) unsafe fn plan(&self, plan: Plan, moment: PlanMoment, is_loaded: bool, own: *const Storage, above: *const Storage) {
        self.with_himself(|himself| {
            himself.asked_by(own, above, core::ptr::null());
            let asked = Asked::new(self, himself, own, None);
            let answer = |what, a, b| asked.answer(what, a, b);
            himself.play(Game(&answer), |game| makeup::act(plan, moment, is_loaded, game));
        })
    }

    /// What an evaluator of his wants to know. `cover_from`: from where he looks for a cover
    pub(super) unsafe fn says(&self, question: world::Question, number: u32, cover_from: &Cell<Vec3>, notes: *const Storage) -> bool {
        self.with_himself(|himself| {
            himself.asked_by(notes, self.brain.notes(), core::ptr::null());
            let asked = Asked::new(self, himself, core::ptr::null(), None);
            let answer = |what, a, _| asked.tell(what, a, cover_from);
            himself.wonder(Game(&answer), |game| question.answer(number, self.object.position(), himself.now, game))
        })
    }
}

impl<'a> Asked<'a> {
    fn new(him: &'a Parts, himself: &'a Himself, plans: *const Storage, room: Option<&'a Cell<Room>>) -> Self {
        let task = Cell::new(Task::default());
        Asked { him, himself, plans, room, cover: Cell::new(core::ptr::null()), task, point_cell: Cell::new(0), zones: RefCell::default() }
    }

    unsafe fn cover(&self) -> &CoverPoint {
        &*self.cover.get()
    }

    fn take_cover(&self, cover: *const CoverPoint) -> u32 {
        self.cover.set(cover);
        (!cover.is_null()).into()
    }

    fn remembered(&self) -> Memory {
        self.himself.remembered()
    }

    fn enemy(&self) -> Option<Object> {
        object(self.himself.enemy())
    }

    fn danger_at(&self) -> Vec3 {
        self.himself.mind().danger().expect("there is a danger").position
    }

    unsafe fn arm(&self, item: Item) -> Arm {
        self.him.look_at(item)
    }

    /// `ItemFromSlot(INV_SLOT_2)`
    unsafe fn pistol(&self) -> Item {
        self.him.in_slot(PISTOLS)
    }

    unsafe fn item(&self, which: u32) -> Item {
        match which {
            x if x == Held::Active as u32 => self.him.active(),
            x if x == Held::Best as u32 => self.him.best_weapon(),
            x if x == Held::Slot as u32 => self.pistol(),
            x if x == Held::Bolt as u32 => self.him.in_slot(BOLTS),
            x if x == Held::Grenade as u32 => self.him.in_slot(GRENADES),
            _ => null_mut(),
        }
    }

    /// Something that he looks for
    unsafe fn thing(&self, which: u32) -> Option<Object> {
        let view = self.him.fighter.view();
        let item = match which {
            x if x == Which::Seen as u32 => return object(self.himself.mind().shown.item.get()),
            x if x == Which::ToKill as u32 => view.seen_weapon.get(),
            x if x == Which::Ammo as u32 => view.seen_ammo.get(),
            _ => view.weapon.get(),
        };
        self.arm(item.cast_mut().cast()).object
    }

    unsafe fn member(&self, at: u32) -> &Parts {
        let squad = self.him.squad().expect("he is in a squad");
        let face = xr_rs_stalker_squad_member(squad, at);
        object(face as usize).and_then(Parts::of).expect("all members are stalkers")
    }

    unsafe fn handle(&self, what: u32, item: Item, shots: [u32; 4]) {
        self.him.handle_shots(what, self.arm(item).object, &shots);
    }

    unsafe fn go_to(&self, cell: u32, place: Vec3) -> u32 {
        self.him.go_to_cell(cell);
        self.him.moves.wanted().set_place(Some(place));
        0
    }

    unsafe fn go_near(&self, place: Vec3, cell: u32) -> u32 {
        self.him.go_near(place, cell);
        0
    }

    unsafe fn wish(&self, search: Search, radius: f32) -> Wish {
        let remembered = self.remembered();
        let limits = self.himself.cover_limits();
        let own = self.him.object.position();
        let mut wish = Wish {
            evaluator: Evaluator::Close,
            minds_squad: 1,
            danger: remembered.object_place.position,
            own: Vec3::ZERO,
            limits,
            cell: u32::MAX,
            middle: own,
            radius,
        };
        match search {
            Search::Far => (wish.evaluator, wish.limits[2]) = (Evaluator::Far, 0.0),
            Search::Close => wish.minds_squad = 0,
            Search::CloseSafely => (),
            Search::CloseToDanger => (wish.danger, wish.minds_squad) = (self.danger_at(), 2),
            Search::BestFromDanger => (wish.danger, wish.evaluator) = (self.danger_at(), Evaluator::Best),
            Search::Angle | Search::AngleToDanger => {
                (wish.evaluator, wish.limits[2], wish.cell) = (Evaluator::Angle, 0.0, remembered.object_place.level_vertex_id);
                if search == Search::AngleToDanger {
                    wish.danger = self.danger_at();
                }
            }
            Search::Ambush | Search::AmbushDanger => {
                let whom = if search == Search::Ambush { wish.danger } else { self.danger_at() };
                (wish.evaluator, wish.limits) = (Evaluator::Ambush, [limits[0], 0.0, 0.0]);
                (wish.danger, wish.own, wish.middle) = (remembered.own_place.position, whom, whom);
            }
        }
        wish
    }

    unsafe fn tell_scripts(&self) {
        let room = self.room.expect("only actions look for covers");
        let cover = self.cover.get().cast::<c_void>();
        if cover == room.get().told_cover {
            return;
        }
        room.set(Room { told_cover: cover, ..room.get() });
        if let Some(told) = Function::find(b"_G.CAI_Stalker__OnTakeCoverDestination") {
            told.call((self.him.face(), New(self.cover().position), self.him.face_of(self.enemy())));
        }
    }

    unsafe fn is_magazined(&self, item: Item) -> bool {
        self.arm(item).object.is_some_and(|object| crate::items::gun::Arm::is_one_of(object, crate::items::states::kind::MAGAZINED))
    }

    /// `finish_wounded`: a blow that kills
    unsafe fn finish_wounded(&self, weapon: Item) {
        let enemy = self.enemy().expect("the enemy is there");
        let blow = Blow {
            who_id: self.him.object.id(),
            weapon_id: self.arm(weapon).object.expect("a weapon is there").id(),
            dir: Vec3::new(0.0, 0.0, 1.0),
            power: 1.0,
            bone: crate::graphics::hands::root(crate::graphics::hands::bones(enemy.visual().cast())),
            impulse: 1.0,
            kind: kind::WOUND,
            ..Blow::NONE
        };
        whole::send_hit(enemy.id(), &blow);
    }

    /// How far away what he looks at is
    unsafe fn look_distance(&self) -> f32 {
        let eyes = self.him.eyes();
        pick(eyes.c, eyes.k, AHEAD, target::STATIC, &[]).map_or(100.0, |hit| hit.range)
    }

    unsafe fn at(&self, what: u32) -> Vec3 {
        match what & 0xff {
            x if x == Place::Cover as u32 => self.cover().position,
            x if x == Place::Member as u32 => self.member(what >> 8).object.position(),
            x if x == Place::MemberDirection as u32 => self.member(what >> 8).object.place().k,
            _ => Vec3::ZERO,
        }
    }

    unsafe fn zone(&self, at: u32) -> Option<Object> {
        (*self.him.touching).at_place(at as usize).filter(|zone| zone.is(Kind::CustomZone))
    }

    /// What the rules want of the game
    fn answer(&self, what: Ask, a: u32, b: u32) -> u32 {
        // SAFETY: as for all deeds: he is there, and this is the game's own thread.
        unsafe { self.obey(what, a, b) }
    }

    unsafe fn obey(&self, what: Ask, a: u32, b: u32) -> u32 {
        let him = self.him;
        let yes = |answer: bool| u32::from(answer);
        let done = |()| 0;
        match what {
            // ---- where he goes ----
            Ask::StayNear => done(him.stay_near()),
            Ask::GoToCover => self.go_to(self.cover().cell & !SMART, self.cover().position),
            Ask::IsCoverSmart => yes(self.cover().cell & SMART != 0),
            Ask::GoIntoSmartCover => done(him.moves.wanted().go_into((*self.cover.get().cast::<Cover>()).name)),
            Ask::IsReachable => yes(him.may_enter(self.remembered().object_place.level_vertex_id)),
            Ask::GoToRemembered => done(him.go_to_cell(self.remembered().object_place.level_vertex_id)),
            Ask::GoToRememberedPlace => {
                let place = self.remembered().object_place;
                self.go_to(place.level_vertex_id, place.position)
            }
            Ask::GoNearRemembered => {
                let place = self.remembered().object_place;
                self.go_near(place.position, place.level_vertex_id)
            }
            Ask::GoNearVertex => {
                let cell = self.remembered().object_place.level_vertex_id;
                self.go_near(here::level(|level, _| level.position(cell)).expect("the level is there"), cell)
            }
            Ask::DistanceToTarget => him.journey.smooth().rest().to_bits(),
            Ask::IsFartherThan => yes(xr_rs_movement_is_farther(him.walker.movement, f32::from_bits(a))),

            // ---- how he goes ----
            Ask::SetBodyInFight => {
                let chosen = Function::find_for::<f64>(b"_G.CAI_Stalker__CombatSetBodyState")
                    .map_or(b, |chooses| chooses.ask::<f64>((him.face(), f64::from(a), f64::from(b))) as u32);
                done(him.moves.wanted().body.set(chosen))
            }

            // ---- where he looks ----
            Ask::LookDistance => self.look_distance().to_bits(),

            // ---- what he holds ----
            Ask::Goal => self.hands(a, b),
            Ask::GoalInBursts => done(self.handle(a, self.item(b), self.himself.burst())),
            Ask::HasActive => yes(!him.active().is_null()),
            Ask::HasBestWeapon => yes(!him.best_weapon().is_null()),
            Ask::IsBestActive => yes(!him.active().is_null() && him.active() == him.best_weapon()),
            Ask::IsSlotActive => {
                let pistol = self.pistol();
                yes(!pistol.is_null() && him.active() == pistol && self.is_magazined(pistol))
            }
            Ask::HasSlotItem => yes(!self.pistol().is_null()),
            Ask::IsSlotMagazined => yes(self.is_magazined(self.pistol())),
            Ask::CanSlotKill => yes(gun(self.pistol()).is_some_and(|gun| gun.can_kill())),
            Ask::WeaponType => self.arm(him.best_weapon()).kind,
            Ask::WeaponRange => self.himself.range().to_bits(),
            Ask::At => axis(self.at(a), b),

            // ---- what he knows about the enemy ----
            Ask::DoesEnemySeeMe => yes(him.is_seen_by(self.enemy())),
            Ask::IsFireWorthIt => yes(him.does_fire_make_sense()),

            // ---- covers ----
            Ask::BestCover => {
                let from = if a != 0 { self.danger_at() } else { self.remembered().object_place.position };
                self.take_cover(him.best_cover(from).cast())
            }
            // SAFETY: the rules give a kind of search.
            Ask::FindCover => {
                let wish = self.wish(core::mem::transmute::<u32, Search>(a), f32::from_bits(b));
                self.take_cover(him.seek_cover(&wish))
            }
            Ask::InvalidateCovers => done(him.best_cover_search().doubt()),
            Ask::AffectCover => done(him.brain.affects_cover.set(a != 0)),
            Ask::TellScripts => done(self.tell_scripts()),

            // ---- his group ----
            Ask::IsReadyToDetour => yes(him.is_ready_to_detour()),
            Ask::GroupCover => self.take_cover(him.cover_of_squad()),
            Ask::AvoidCover => done(if a != 0 {
                him.avoid_cover(g_ai_cover_unknown_time.get(), g_ai_cover_unknown_radius.get(), false)
            } else {
                him.avoid_cover(g_ai_cover_detour_time.get(), g_ai_cover_detour_radius.get(), true)
            }),
            Ask::HasMemberEnemy => yes(self.member(a).enemy().is_some()),
            Ask::IsPointFree => {
                let point = self.himself.point();
                let cell = here::level(|level, _| Some(level.vertex_id(point)).filter(|&cell| level.valid(cell) && level.accessible(cell)));
                let cell = cell.flatten();
                self.point_cell.set(cell.unwrap_or(u32::MAX));
                yes(cell.is_some())
            }
            Ask::GoToPoint => self.go_to(self.point_cell.get(), self.himself.point()),

            // ---- wounded enemies ----
            Ask::HasClearShot => yes(him.would_hit_enemy() && !him.would_hit_member()),
            Ask::FinishWounded => done(self.finish_wounded(self.item(a))),

            // ---- sounds ----
            Ask::PlaySound => done(him.play_sound(a, self.himself.sound_times())),
            Ask::Say => {
                // SAFETY: the rules give an occasion.
                let occasion = core::mem::transmute::<u32, Occasion>(a);
                yes(him.talk(occasion, None, self.plans, self.himself.sound_times()))
            }
            Ask::StopSounds => done((*him.talker).fall_silent(a)),
            Ask::IsSaying => him.is_saying().into(),
            Ask::SetSoundMask => done((*him.talker).set_mask(a)),
            Ask::Random => dice().draw(|random| random.rand_i_max(a as i32)) as u32,
            Ask::Random32 => xr_rs_random32(a),
            Ask::OwnRandom => {
                let room = self.room.expect("only actions have numbers of their own");
                let mut now = room.get();
                let number = random32(&mut now.random, a);
                room.set(now);
                number
            }

            // ---- grenades and bolts ----
            Ask::GrenadeId => self.arm(him.in_slot(GRENADES)).object.map_or(NOBODY, |grenade| grenade.id().into()),
            Ask::EndThrow => done(him.end_throw()),
            Ask::ThrowAtEnemy => {
                let enemy = self.enemy().expect("he throws at somebody");
                let (place, cell) = if a != 0 {
                    (enemy.position(), (*enemy.stands_on()).cell)
                } else {
                    let place = self.remembered().object_place;
                    (place.position, place.level_vertex_id)
                };
                done(him.throw_at(place, Some(cell), Some(enemy)))
            }
            Ask::ThrowAhead => done(him.throw_at(him.eyes().transform_tiny(Vec3::new(0.0, 0.0, AHEAD)), None, None)),

            // ---- danger ----
            Ask::HasActiveWeapon => yes(self.arm(him.active()).is_weapon),
            Ask::CanStrapActive => yes(gun(him.active()).expect("a weapon").can_be_strapped()),
            Ask::IsActiveBest => yes(!him.best_weapon().is_null() && him.best_weapon() == him.active()),
            Ask::IsActiveStrapped => yes(gun(him.active()).expect("a weapon").is_strapped()),

            // ---- items ----
            Ask::HasItem => yes(self.thing(a).is_some()),
            Ask::GoToItem => {
                let thing = self.thing(a).expect("it is there");
                self.go_to((*thing.stands_on()).cell, thing.position())
            }
            Ask::LookAtItem => {
                let thing = self.thing(a).expect("it is there");
                done(him.looks.set(if a == Which::Seen as u32 {
                    Look::new(sort::POSITION, thing.position(), 0, false, false)
                } else {
                    Look::new(sort::OBJECT, Vec3::ZERO, thing.address() as _, true, false)
                }))
            }
            Ask::TakeIgnoredItem => done(him.take_left(self.thing(Which::Seen as u32))),
            Ask::IsStrapped => yes(him.is_strapped(him.best_weapon(), true)),
            Ask::FindTask => {
                self.task.set(him.task().unwrap_or_else(|| panic!("Smart terrain is assigned but returns no task")));
                0
            }
            Ask::IsAtTask => yes(u32::from((*him.object.stands_on()).point) == self.task.get().point),
            Ask::GoTowardsTask => done(xr_rs_movement_go_to_point(him.walker.movement, self.task.get().point)),
            Ask::IsTaskReachable => yes(him.may_enter(self.task.get().cell)),
            Ask::GoToTask => self.go_to(self.task.get().cell, self.task.get().place),
            Ask::GoNearTask => self.go_near(self.task.get().place, self.task.get().cell),

            // ---- anomalies ----
            Ask::IsKnownToALife => yes(him.is_known_to_alife()),
            Ask::ZoneCount => (*him.touching).count() as u32,
            Ask::IsAnomaly => yes(self.zone(a).is_some_and(is_anomaly)),
            Ask::IsRadioactive => yes(self.zone(a).is_some_and(is_radioactive)),
            Ask::IsAllowed => yes(self.zone(a).is_some_and(|zone| him.may_enter_zone(zone.id()))),
            Ask::Avoid => done(self.zones.borrow_mut().extend(self.zone(a).map(|zone| zone.id()))),
            Ask::KeepOut => done(him.keep_out(&self.zones.borrow())),

            // ---- death ----
            Ask::Weight => him.bag.weight().to_bits(),
            Ask::Ammo => self.arm(him.active()).ammo as u32,
            Ask::IsTriggerHeld => him.fighter.get(Setting::HoldsTrigger),
            Ask::CanDropWeapon => yes(him.can_drop_weapon()),
            Ask::DeathTime => him.death_time(),
            Ask::StartFire => him.start_fire(),
            Ask::ActiveSlot => him.bag.active().into(),
            Ask::IsSlotFull => yes(!him.in_slot(a as usize).is_null()),
            Ask::ShootAll => {
                let weapon = him.active();
                done(gun(weapon).expect("a weapon").shoot_at_once(self.arm(weapon).ammo))
            }
            Ask::FirstSlot => KNIFE_SLOT,
            Ask::LastSlot => him.bag.last_slot().into(),
            Ask::PutAway => yes(him.bag.to_bag(him.bag.thing_in(a as u16), false)),
            Ask::Drop => done(discard(him.in_slot(a as usize))),

            // ---- his planners ----
            Ask::ReactToGrenades => done(him.react_to(true)),
            Ask::ReactToDeaths => done(him.react_to(false)),
            Ask::ClearPath => done(xr_rs_movement_clear(him.walker.movement)),
            Ask::SetTriggerHeld => done(him.fighter.set(Setting::MayHoldTrigger, (a != 0).into())),
            Ask::KeepWeapon => {
                let pistol = self.pistol();
                if !pistol.is_null() && him.active() == pistol && self.is_magazined(pistol) {
                    self.hands(act::IDLE, Held::Slot as u32);
                }
                0
            }
            _ => 0,
        }
    }

    unsafe fn hands(&self, what: u32, which: u32) -> u32 {
        let thing = self.arm(self.item(which)).object;
        self.him.handle_thing(what, thing);
        0
    }

    // ---- what his planners want to know ----

    fn tell(&self, what: world::Ask, a: u32, cover_from: &Cell<Vec3>) -> u32 {
        // SAFETY: as for `answer`
        unsafe { self.know(what, a, cover_from) }
    }

    unsafe fn know(&self, what: world::Ask, a: u32, cover_from: &Cell<Vec3>) -> u32 {
        use world::Ask;
        let him = self.him;
        let yes = |answer: bool| u32::from(answer);
        let done = |()| 0;
        let best = || self.arm(him.best_weapon());
        match what {
            // ---- himself ----
            Ask::HasALife => yes(!life().is_null()),
            Ask::HasTask => yes(him.choose_task()),
            Ask::IsAnimated => yes(super::animations::ffi::xr_rs_stalker_animations_is_led(him.animations)),
            Ask::IsPanic => yes(him.panics()),

            // ---- the enemy ----
            Ask::EnemyAt => axis(self.enemy().map_or(Vec3::ZERO, |enemy| enemy.position()), a),
            Ask::IsEnemyHuman => yes(is_human(self.enemy().expect("there is an enemy"))),
            Ask::DoesEnemySeeMe => yes(him.is_seen_by(self.enemy())),
            Ask::IsEnemyWounded => yes(him.stalker(self.enemy()).is_some_and(|enemy| enemy.lies_wounded_for(him))),
            Ask::IsEnemyDying => yes(him.stalker(self.enemy()).is_some_and(|enemy| enemy.is_badly_wounded())),

            // ---- the player ----
            Ask::IsPlayerEnemy => yes(him.is_enemy(player())),
            Ask::IsPlayerVisible => yes(player().is_some_and(|player| self.himself.sees(player.address() as _))),
            Ask::IsPlayerInTheWay => yes(player().is_some_and(|player| him.is_in_the_way(player, 2.0))),

            // ---- weapons ----
            Ask::HasItemToKill => yes(him.has(super::fighting::Is::HasWeapon)),
            Ask::CanItemKill => yes(him.has(super::fighting::Is::HasAmmo)),
            Ask::FindItemToKill => yes(him.has(super::fighting::Is::SeesWeapon)),
            Ask::FindAmmo => yes(him.has(super::fighting::Is::SeesAmmo)),
            Ask::IsReadyToKill => yes(him.is_ready_to_kill()),
            Ask::IsReadyToDetour => yes(him.is_ready_to_detour()),
            Ask::HasWeapon => yes(!him.best_weapon().is_null()),
            Ask::Ammo => best().ammo as u32,
            Ask::MagazineSize => best().magazine as u32,
            Ask::IsReloading => yes(best().state == RELOADS),

            // ---- grenades to throw ----
            Ask::HasGrenade => yes(!him.in_slot(GRENADES).is_null()),
            Ask::SetThrowTarget => {
                let place = self.remembered().object_place;
                done(him.throw_at(place.position, Some(place.level_vertex_id), self.enemy()))
            }
            Ask::HoldsGrenade => yes(him.in_slot(GRENADES) == him.active()),
            Ask::IsThrowFree => yes(him.can_throw()),
            // Scripts may forbid it, for example by his rank.
            Ask::DoesScriptAllow => {
                yes(Function::find_for::<bool>(b"_G.CAI_Stalker__ShouldThrow").is_none_or(|may| may.ask((him.face(),))))
            }

            // ---- anomalies ----
            Ask::IsNearAnomaly => yes(him.feels_anomaly()),
            Ask::IsInAnomaly => yes(him.is_in_anomaly()),

            // ---- danger, and cover from it ----
            Ask::SearchFromHere => done(cover_from.set(him.object.position())),
            Ask::IsSearchFromHere => yes(cover_from.get().similar(him.object.position(), EPS_L)),
            Ask::HasFoundCover => yes(him.best_cover_search().has_found()),
            Ask::ForgetFoundCover => done(him.best_cover_search().doubt()),
            Ask::FindCover => {
                let cover = him.seek_cover(&Wish {
                    evaluator: Evaluator::Best,
                    minds_squad: 2,
                    danger: self.danger_at(),
                    own: Vec3::ZERO,
                    limits: [10.0, 170.0, 10.0],
                    cell: u32::MAX,
                    middle: cover_from.get(),
                    radius: f32::from_bits(a),
                });
                self.cover.set(cover);
                if cover.is_null() { 0 } else if cover == him.cover_of_squad() { 1 } else { 2 }
            }
            Ask::FoundCoverAt => axis(self.cover().position, a),
            Ask::KeepCover => {
                self.cover.set(him.cover_of_squad());
                0
            }
            Ask::TakeCover => {
                let cover = self.cover.get();
                let place = cover.as_ref().map_or(core::ptr::null(), |cover| &raw const cover.position);
                if let Some(squad) = him.squad() {
                    xr_rs_stalker_squad_take_cover(squad, him.it, cover as *mut c_void, place, core::ptr::null());
                }
                0
            }
            _ => 0,
        }
    }
}

// ---- for his planners ----

/// `Stalker` is where his [`Parts`] are.
pub(super) unsafe fn parts<'a>(stalker: Stalker) -> &'a Parts {
    &*stalker.cast::<Parts>()
}

pub(super) unsafe fn face(stalker: Stalker) -> *mut GameObject {
    let Pointer(face) = parts(stalker).face();
    face
}

mod ffi {
    use super::*;

    /// `::Random32.random(range)`
    #[no_mangle]
    pub extern "C" fn xr_rs_random32(range: u32) -> u32 {
        let mut seed = AI_RANDOM.load(Ordering::Relaxed);
        let number = random32(&mut seed, range);
        AI_RANDOM.store(seed, Ordering::Relaxed);
        number
    }
}
