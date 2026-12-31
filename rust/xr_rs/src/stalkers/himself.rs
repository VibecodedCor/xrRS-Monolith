//! What the rules of a stalker ([`rules::stalker`](crate::rules::stalker)) and the questions of his planners
//! ([`rules::world`](crate::rules::world)) ask about him and Rust knows: whom he fights
//! and remembers, where he goes and looks, his squad, and what his plans have noted. All of that is answered here. What
//! only the game knows goes on to `src/xrGame/xr_rs_stalker.cpp` and `stalker_property_evaluators.cpp`.

use super::parts::Parts;
use super::thinking::Action;
use super::fighter::Fighter;
use super::looks::{is_reached, sort, Look, Looks};
use super::moves::Moves;
use super::squads::Squad;
use super::states::Storage;
use crate::game_settings;
use crate::math::scalar::similar;
use crate::math::{Vec3, EPS};
use crate::npc_memory::mind::{Ask as MindAsk, CHost, Mind, World};
use crate::navigation::journey::Journey;
use crate::npc_memory::{find_linked, Memory, Object};
use crate::rules::sight::Turn;
use crate::rules::plans::Property;
use crate::rules::stalker::{Ask, Place, Setting};
use crate::rules::{world, Game};
use core::cell::Cell;

/// `xr_rs_stalker_himself`: where all that is, for one call.
#[repr(C)]
pub struct Himself {
    mind: *const Mind,
    mind_game: *const CHost,
    fighter: *const Fighter,
    moves: *const Moves,
    looks: *const Looks,
    /// Null for somebody who has none, as some of the dead. Whatever is asked about it is 0 then
    squad: *const Squad,
    head: *mut Turn,
    body: *const Turn,
    /// What the planner has noted that asks, and the one above it, or null. For a question that is the first of all
    notes: Cell<*mut Storage>,
    above: Cell<*mut Storage>,
    journey: *const Journey,
    /// What he does, if that is what is asked about, or null
    action: Cell<*const Action>,
    pub now: u32,
    spare: u32,

    // ---- for the game, too ----
    /// What he remembers of the enemy or the danger that was asked for last
    remembered: Cell<Memory>,
    /// Where he is to look or go
    point: Cell<Vec3>,
    /// Distances and an angle for a cover
    limits: [Cell<u32>; 3],
    /// Fewest and most shots, shortest and longest pause
    burst: [Cell<u32>; 4],
    /// How long the next sound may wait, and the pause after it, longest and shortest
    sound_start: [Cell<u32>; 2],
    sound_stop: [Cell<u32>; 2],
}

const _: () = assert!(size_of::<Himself>() == 224);

/// `StalkerDecisionSpace::ESightActionType`: he looks in turn where he goes and where the enemy is.
const WATCH_AMMO: u32 = 0;
const WATCH_ENEMY: u32 = 1;
const WATCH_FOR: u32 = 3000;

impl Himself {
    pub(super) fn new(him: &Parts, mind: &Mind, squad: Option<&Squad>, now: u32) -> Himself {
        Himself {
            mind,
            mind_game: core::ptr::null(),
            fighter: him.fighter,
            moves: him.moves,
            looks: him.looks,
            squad: squad.map_or(core::ptr::null(), |squad| squad),
            head: him.head,
            body: him.body,
            notes: Cell::new(core::ptr::null_mut()),
            above: Cell::new(core::ptr::null_mut()),
            journey: him.journey,
            action: Cell::new(core::ptr::null()),
            now,
            spare: 0,
            remembered: Cell::default(),
            point: Cell::default(),
            limits: Default::default(),
            burst: Default::default(),
            sound_start: Default::default(),
            sound_stop: Default::default(),
        }
    }

    // SAFETY of these: who made it promises that all of it is there.
    pub(super) fn mind(&self) -> &Mind {
        unsafe { &*self.mind }
    }

    pub(super) fn game(&self) -> World<'_> {
        unsafe { World::new(self.mind_game, self.mind()) }
    }

    fn fighter(&self) -> &Fighter {
        unsafe { &*self.fighter }
    }

    pub(super) fn moves(&self) -> &Moves {
        unsafe { &*self.moves }
    }

    pub(super) fn journey(&self) -> &Journey {
        unsafe { &*self.journey }
    }

    fn looks(&self) -> &Looks {
        unsafe { &*self.looks }
    }

    pub(super) fn squad(&self) -> Option<&Squad> {
        unsafe { self.squad.as_ref() }
    }

    pub(super) fn head(&self) -> Turn {
        unsafe { self.head.read_unaligned() }
    }

    pub(super) fn set_head_speed(&self, speed: f32) {
        unsafe { (&raw mut (*self.head).speed).write_unaligned(speed) }
    }

    fn body(&self) -> Turn {
        unsafe { self.body.read_unaligned() }
    }

    /// `target_reached`
    pub(super) fn looks_there(&self) -> bool {
        is_reached(&self.head())
    }

    /// Who asks: what the planner and the one above it have noted, and the action, or null
    pub(super) fn asked_by(&self, notes: *const Storage, above: *const Storage, action: *const Action) {
        self.notes.set(notes.cast_mut());
        self.above.set(above.cast_mut());
        self.action.set(action);
    }

    // What the rules have told him for the game
    pub(super) fn remembered(&self) -> Memory {
        self.remembered.get()
    }

    pub(super) fn point(&self) -> Vec3 {
        self.point.get()
    }

    pub(super) fn cover_limits(&self) -> [f32; 3] {
        self.limits.each_ref().map(|limit| f32::from_bits(limit.get()))
    }

    pub(super) fn burst(&self) -> [u32; 4] {
        self.burst.each_ref().map(Cell::get)
    }

    /// How long the next sound may wait and the pause after it, longest and shortest
    pub(super) fn sound_times(&self) -> [u32; 4] {
        let [start, stop] = [&self.sound_start, &self.sound_stop];
        [start[0].get(), start[1].get(), stop[0].get(), stop[1].get()]
    }

    /// Has the rules play with a game that asks him first.
    ///
    /// # Safety
    /// All that he consists of is there as long as this runs, and nobody else changes the turns of head and body.
    pub unsafe fn play<T>(&self, game: Game<Ask>, rules: impl FnOnce(Game<Ask>) -> T) -> T {
        rules(Game(&|what, a, b| self.answer(what, a, b).unwrap_or_else(|| game.ask(what, a, b))))
    }

    /// The same for a question of a planner.
    ///
    /// # Safety
    /// As for [`Himself::play`].
    pub unsafe fn wonder<T>(&self, game: Game<world::Ask>, question: impl FnOnce(Game<world::Ask>) -> T) -> T {
        question(Game(&|what, a, b| self.tell(what, a).unwrap_or_else(|| game.ask(what, a, b))))
    }

    pub(super) fn enemy(&self) -> Object {
        self.mind().enemy(self.game())
    }

    /// `CMemoryManager::memory`: is there something? The dead do not remember.
    pub(super) fn remember(&self, who: Object) -> bool {
        self.remembered.set(self.recall(who).unwrap_or_default());
        self.remembered.get().object != 0
    }

    /// The same, but what the rules are asked for next stays what it was.
    pub(super) fn recall(&self, who: Object) -> Option<Memory> {
        let mind = self.mind();
        let shared = mind.shared().filter(|_| self.game().is(MindAsk::IsAlive, mind.own))?;
        shared.look(|lists| lists.recall(shared.fields.id(who), &shared.fields).last.copied()).filter(|memory| memory.object != 0)
    }

    pub(super) fn sees(&self, who: Object) -> bool {
        self.mind().sees(who, false, self.game())
    }

    /// `visible_object_time_last_seen`
    pub(super) fn last_seen(&self, who: Object) -> u32 {
        let time = |lists: &crate::npc_memory::mind::Lists, fields: &_| find_linked(&lists.seen, who, fields).map(|i| lists.seen[i].memory.time);
        self.mind().shared().and_then(|shared| shared.look(|lists| time(lists, &shared.fields))).unwrap_or(u32::MAX)
    }

    /// When this one last hit him
    fn hit_time(&self, who: Object) -> Option<u32> {
        let shared = self.mind().shared()?;
        shared.look(|lists| find_linked(&lists.hits, who, &shared.fields).map(|i| lists.hits[i].memory.time))
    }

    pub(super) fn remembered_at(&self) -> Vec3 {
        self.remembered.get().object_place.position
    }

    fn place(&self, what: u32) -> Option<Vec3> {
        match what & 0xff {
            x if x == Place::Own as u32 => Some(self.own_place()),
            x if x == Place::Enemy as u32 => Some(self.place_of(self.enemy())),
            x if x == Place::Known as u32 => Some(self.known_place(self.enemy())),
            x if x == Place::Remembered as u32 => Some(self.remembered_at()),
            x if x == Place::Danger as u32 => self.mind().danger().map(|danger| danger.position),
            _ => None,
        }
    }

    pub(super) fn look(&self, sort: u32, vector: Vec3, object: Object, with_body: bool, along_path: bool) {
        self.looks().set(Look::new(sort, vector, object, with_body, along_path));
    }

    /// None: only the game knows, or can do it.
    fn answer(&self, what: Ask, a: u32, b: u32) -> Option<u32> {
        let mind = self.mind();
        let yes = |answer: bool| Some(answer.into());
        let done = |(): ()| Some(0);
        // SAFETY: as for the others
        let action = unsafe { self.action.get().as_ref() };
        match what {
            // ---- the action itself ----
            Ask::SetInertia => action.map(|action| {
                action.set_inertia(a);
                0
            }),
            Ask::IsOver => action.map(|action| action.is_over().into()),
            Ask::IsFirstTime => action.map(|action| action.is_first_time().into()),

            // ---- where he goes ----
            Ask::HasArrived => yes(self.journey().is_completed()),
            Ask::ForceUpdate => done(self.moves().force(a != 0)),
            Ask::StopMoving => done(self.journey().enable(false, self.own_place())),
            Ask::SelectByMask => done(self.journey().choose_by((a == 0).into())),

            // ---- how he goes ----
            Ask::NoDirection => done(self.moves().wanted().set_direction(None)),
            Ask::NoPosition => done(self.moves().wanted().set_place(None)),
            Ask::SetPathType => done(self.moves().wanted().path.set(a)),
            Ask::SmoothPath => done(self.moves().wanted().go_smoothly()),
            Ask::GetBody => Some(self.moves().now().body.get()),
            Ask::SetBody => done(self.moves().wanted().body.set(a)),
            Ask::SetMove => done(self.moves().wanted().movement.set(a)),
            Ask::SetMental => done(self.moves().wanted().mental.set(a)),

            // ---- where he looks ----
            Ask::Look => done(self.look(a, Vec3::ZERO, 0, b & 1 != 0, b & 2 != 0)),
            Ask::SetPoint => {
                let mut point = self.point.get();
                *[&mut point.x, &mut point.y, &mut point.z][a as usize] = f32::from_bits(b);
                done(self.point.set(point))
            }
            Ask::LookAtPoint => done(self.look(sort::POSITION, self.point.get(), 0, true, false)),
            Ask::LookAtEnemy => {
                let sort = if a != 0 { sort::FIRE_OBJECT } else { sort::OBJECT };
                done(self.look(sort, Vec3::ZERO, self.enemy(), true, false))
            }
            Ask::LookAtLastEnemy => done(self.look(sort::FIRE_OBJECT, Vec3::ZERO, mind.shown.last_enemy.get(), true, false)),
            Ask::WatchAmmoAndEnemy => {
                self.looks().add(WATCH_AMMO, 1.0, WATCH_FOR, Look::new(sort::PATH_DIRECTION, Vec3::ZERO, 0, false, false));
                let enemy = Look::new(sort::POSITION, self.known_place(self.enemy()), 0, false, false);
                done(self.looks().add(WATCH_ENEMY, 1.0, WATCH_FOR, enemy))
            }
            Ask::WatchEnemy => done(self.looks().set_vector(WATCH_ENEMY, self.known_place(self.enemy()))),
            Ask::ClearLooks => done(self.looks().clear()),
            Ask::HasTurned => {
                let body = self.body();
                yes(similar(body.target.yaw, body.current.yaw, EPS))
            }
            Ask::HeadYaw => Some(self.head().current.yaw.to_bits()),
            Ask::HeadPitch => Some(self.head().current.pitch.to_bits()),
            Ask::IsHeadStill => {
                let head = self.head();
                yes(similar(head.current.yaw, head.target.yaw, EPS) && similar(head.current.pitch, head.target.pitch, EPS))
            }

            // ---- how he shoots ----
            Ask::SetBurst => done(self.burst[a as usize].set(b)),
            Ask::BurstDistance => Some(self.fighter().burst_distance(a, b - 1).to_bits()),
            Ask::BurstLimit => Some(self.fighter().burst_limit(a, b)),
            Ask::BurstScale => Some(self.fighter().burst_scale(a != 0).to_bits()),

            Ask::At => self.place(a).map(|place| part(place, b)),

            // ---- the enemy ----
            Ask::HasEnemy => yes(self.enemy() != 0),
            Ask::IsRemembered => yes(self.remember(self.enemy())),
            Ask::RememberedSince => Some(self.remembered.get().previous_time),
            Ask::IsVisible => yes(self.sees(self.enemy())),
            Ask::IsLastVisible => yes(self.sees(mind.shown.last_enemy.get())),
            Ask::LastSeen => Some(self.last_seen(self.enemy())),
            Ask::HasHit => yes(self.hit_time(self.enemy()).is_some()),
            Ask::HitTime => Some(self.hit_time(self.enemy()).unwrap_or(0)),
            Ask::ForgetEnemy => done(mind.enable(self.enemy(), false)),
            Ask::MayChangeEnemy => yes(mind.shown.may_change_enemy.get()),
            Ask::SetMayChangeEnemy => done(mind.shown.may_change_enemy.set(a != 0)),
            Ask::IsEnemyAlive => yes(self.game().is(MindAsk::IsAlive, self.enemy())),
            Ask::SetLimit => done(self.limits[a as usize].set(b)),
            Ask::ForgetCover => done(self.fighter().doubt_cover()),

            // ---- smart covers ----
            Ask::IsInSmartCover => yes(self.moves().now().cover().is_some()),
            Ask::DoesCheckKill => yes(self.moves().visit().checks_for_kill.get()),
            Ask::SetCheckKill => done(self.moves().visit().checks_for_kill.set(a != 0)),
            Ask::SetFightInCover => done(self.moves().visit().fights_here.set(a != 0)),

            // ---- dangers ----
            Ask::HasDanger => yes(mind.danger().is_some()),
            Ask::IsSourceRemembered => yes(self.remember(self.dangerous())),
            Ask::ForgetDanger => done(mind.enable(self.dangerous(), false)),
            Ask::SetDangerTime => done(mind.shown.time_line.set(a)),
            Ask::DetectSince => Some(self.fighter().anomaly_since()),
            Ask::SetDetectSince => done(self.fighter().detect_anomalies_since(a)),
            Ask::IgnoreUntil => done(self.fighter().ignore_anomalies_until(a)),

            // ---- his plans ----
            // SAFETY: they are there, and nobody has a borrow of them, see [`Himself::play`].
            Ask::Property => yes(unsafe { self.notes.get().as_ref() }?.get(a)),
            Ask::SetProperty => done(unsafe { self.notes.get().as_mut() }?.set(a, b != 0)),
            Ask::SetFightProperty => done(unsafe { self.above.get().as_mut() }?.set(a, b != 0)),
            Ask::SetSoundStart => done(set_both(&self.sound_start, [a, b])),
            Ask::SetSoundStop => done(set_both(&self.sound_stop, [a, b])),
            Ask::Setting => Some(setting(a)),
            Ask::IsAlive => yes(self.game().is(MindAsk::IsAlive, mind.own)),
            Ask::IsGone => yes(mind.fields().is_destroyed(mind.own)),
            Ask::Now => Some(self.now),
            Ask::MyId => Some(mind.fields().id(mind.own).into()),

            _ => self.ask_squad(what, a),
        }
    }

    /// Whoever is the danger, 0 if nobody knows
    fn dangerous(&self) -> Object {
        self.mind().danger().map_or(0, |danger| danger.object)
    }

    fn ask_squad(&self, what: Ask, a: u32) -> Option<u32> {
        let squad = self.squad()?;
        let me = self.mind().own as super::plans::Object;
        let enemy = || self.enemy() as super::plans::Object;
        match what {
            Ask::CanDetour => return Some(squad.can_detour().into()),
            Ask::IsDetouring => return Some((squad.detour_count() != 0).into()),
            Ask::SetDetour => squad.set_detour(me, a != 0),
            Ask::LeaveGroupCover => squad.leave_cover(me),
            Ask::MemberCount => return Some(squad.member_count()),
            Ask::IsMemberMe => return Some((squad.member_id(a) == Some(self.mind().fields().id(self.mind().own))).into()),
            Ask::IsWoundedDone => return Some(squad.is_finished(enemy()).into()),
            Ask::SetWoundedDone => squad.finish(enemy()),
            Ask::WoundedBy => return Some(squad.finisher(enemy()).into()),
            Ask::IsSquadFighting => return Some((squad.fighter_count() != 0).into()),
            Ask::JoinFight => squad.set_fighting(me, true),
            Ask::LeaveFight => squad.set_fighting(me, false),
            _ => return None,
        }
        Some(0)
    }

    /// The same as [`Himself::answer`] for the questions of the planners.
    fn tell(&self, what: world::Ask, a: u32) -> Option<u32> {
        use world::Ask;
        let mind = self.mind();
        let yes = |answer: bool| Some(answer.into());
        // SAFETY: they are there, and nobody has a borrow of them, see [`Himself::play`].
        let noted = |notes: *mut Storage, id| unsafe { notes.as_ref() }.map(|notes| notes.get(id).into());
        match what {
            Ask::Property => noted(self.notes.get(), a),
            Ask::FirstProperty => noted(self.above.get(), a),
            Ask::LeaveCover => {
                unsafe { self.notes.get().as_mut() }?.set(Property::CoverReached as u32, false);
                Some(0)
            }

            Ask::IsAlive => yes(self.game().is(MindAsk::IsAlive, mind.own)),
            Ask::HasArrived => yes(self.journey().is_completed()),
            Ask::IsInSmartCover => yes(self.moves().now().cover().is_some()),
            Ask::HasEnemy => yes(self.enemy() != 0),
            Ask::LastEnemyTime => Some(mind.shown.last_enemy_time.get()),
            Ask::IsMyWounded => {
                let finisher = self.squad()?.finisher(self.enemy() as super::plans::Object);
                yes(finisher == mind.fields().id(mind.own))
            }
            Ask::IsEnemyVisible => yes(self.sees(self.enemy())),
            Ask::IsEnemyRemembered => yes(self.remember(self.enemy())),
            Ask::RememberedAt => Some(part(self.remembered_at(), a)),
            Ask::HasItem => yes(mind.shown.item.get() != 0),

            Ask::LastThrowTime => Some(self.fighter().last_throw()),
            Ask::ThrowInterval => Some(self.fighter().throw_pause()),
            Ask::MayGroupThrow => yes(self.squad()?.can_throw(self.remembered_at(), self.now)),
            Ask::IgnoresAnomaliesUntil => Some(self.fighter().anomalies_ignored_until()),

            Ask::HasDanger => yes(mind.danger().is_some()),
            Ask::DangerType => mind.danger().map(|danger| danger.kind),
            Ask::IsGrenadeThere => yes(mind.danger().is_some_and(|danger| danger.dependent_object != 0)),
            Ask::HasCover => yes(self.cover().is_some()),
            Ask::CoverAt => self.cover().map(|place| part(place, a)),
            _ => None,
        }
    }

    /// Where the cover is that his squad has given him
    pub(super) fn cover(&self) -> Option<Vec3> {
        self.squad()?.cover_place(self.mind().own as super::plans::Object)
    }
}

fn set_both(cells: &[Cell<u32>; 2], values: [u32; 2]) {
    cells[0].set(values[0]);
    cells[1].set(values[1]);
}

/// What the console says of a [`Setting`]
fn setting(which: u32) -> u32 {
    use game_settings::*;
    match which {
        x if x == Setting::RunToCover as u32 => (g_ai_move_to_cover_run.get() != 0).into(),
        x if x == Setting::CloseDistance as u32 => g_ai_close_move_distance.get().to_bits(),
        x if x == Setting::LookOutTime as u32 => g_ai_crouch_look_out_delta.get(),
        x if x == Setting::HoldTime as u32 => g_ai_hold_position_inertia_base.get() as u32,
        x if x == Setting::HoldRandomTime as u32 => g_ai_hold_position_inertia_random.get() as u32,
        x if x == Setting::SmartCoverTime as u32 => g_ai_wait_in_smart_cover_time.get(),
        x if x == Setting::AimAngle as u32 => g_ai_aim_fire_angle.get().to_bits(),
        x if x == Setting::KeepWeapons as u32 => (npc_dont_drop_weapons_on_death.get() != 0).into(),
        _ => 0,
    }
}

/// The bits of x, y or z
fn part(place: Vec3, which: u32) -> u32 {
    [place.x, place.y, place.z][which as usize].to_bits()
}
