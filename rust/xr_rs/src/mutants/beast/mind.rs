//! What the states of a mutant ask and have it do: `CMutantMind::answer`

use super::super::common::{look_into_open, Ask as Look};
use super::super::home::Where;
use super::super::knows::Deed as Known;
use super::super::states::kinds::Whole;
use super::super::states::mutant::{GameHost, Parts};
use super::super::states::tree::Deed as Thought;
use super::super::states::Ask;
use super::living::WORLD;
use super::*;
use crate::area::{pick, target};
use crate::math::scalar::deg2rad;
use crate::math::PI_DIV_6;
use crate::object::Kind;
use crate::physics::hands as bodies;
use crate::rules::{Game as Rules, Question};
use crate::solids::Solid;
use crate::weather_config::Section;

/// `ALife::eRelationTypeWorstEnemy`
const WORST_ENEMY: u32 = 3;
/// `EHomeNode`
const HOMES: [Where; 4] = [Where::Any, Where::Cover, Where::Min, Where::Mid];
/// `EGrip`
const FAILS: u32 = 0;
const HOLDS: u32 = 1;
const KNOWS_NO_BONE: u32 = 2;

/// The bones by which a corpse may be dragged, and those below them
#[repr(C)]
pub struct Grips {
    model: Bones,
    bones: *const u16,
    count: u32,
}

unsafe extern "C-unwind" fn ask(ctx: *mut c_void, what: u32, a: u32, b: u32, who: Who, place: &mut Vec3) -> u32 {
    Beast::of(ctx).answers(Ask::of_number(what), a, b, who, place)
}

unsafe fn being<'a>(who: Who) -> &'a mut Being {
    &mut *game().life_of(who).unwrap_unchecked().being
}

/// `CPhysicsShellHolder` of somebody. Null if it is none
unsafe fn shell_of(who: Who) -> bodies::Shell {
    if object(who).is(Kind::PhysicsShellHolder) { object(who).body().unwrap_or(null_mut()) } else { null_mut() }
}

/// Sends a corpse flying.
unsafe fn kick(from: Object, corpse: Who) -> bool {
    const IMPULSE: f32 = 15.0;
    let shell = shell_of(corpse);
    if shell.is_null() {
        return false;
    }
    let way = object(corpse).position().sub(from.position()).add(from.direction());
    let (heading, pitch) = way.hp();
    let way = Vec3::from_hp(heading, pitch + 5.0 * crate::math::PI / 180.0).normalize();
    let count = bodies::part_count(shell);
    for i in 0..count {
        bodies::hit_part(bodies::part(shell, i), &way, IMPULSE * bodies::shell_mass(shell) / f32::from(count));
    }
    true
}

impl Beast {
    pub(super) unsafe fn thinks(&self, deed: Thought, a: u32) -> u32 {
        let host = GameHost {
            ctx: self.ctx(),
            ask,
            me: self.me(),
            actor: game().actor(),
            squad: self.squad().map_or(null(), |squad| squad),
            now: game().now(),
        };
        (*self.mind.get()).does(deed, a, &host)
    }

    pub(super) unsafe fn goes_on(&self) {
        if game().is_known(self.object) && self.life().is_alive() {
            self.thinks(Thought::Update, 0);
        }
    }

    /// `get_state_type`
    pub(super) unsafe fn state(&self) -> u32 {
        self.thinks(Thought::State, 0)
    }

    /// Where there is the least cover: `less_cover_direction`
    unsafe fn open_direction(&self) -> Vec3 {
        const NEAR: f32 = 3.0;
        let from = center(self.object);
        let way = level(|graph| graph.cover_angle(self.cell(), deg2rad(10.0), true, true));
        let is_wall_at = |_: Look, way: u32, _: u32| {
            let dir = Vec3::from_hp(f32::from_bits(way), 0.0);
            pick(from, dir, NEAR, target::STATIC, &[self.object.address()]).is_some_and(|hit| hit.range < NEAR).into()
        };
        Vec3::from_hp(look_into_open(way, Rules(&is_wall_at)), 0.0)
    }

    /// With the names of the bones that the config of a model says a corpse is dragged by
    unsafe fn with_grips<R>(corpse: Who, act: impl FnOnce(Bones, &CStr) -> R) -> Option<R> {
        const GRIPS: &CStr = c"capture_used_bones";
        let bones = bones(object(corpse));
        let ini = if bones.is_null() { null_mut() } else { models::settings(bones) };
        if ini.is_null() || !has_section_in(ini, GRIPS) {
            return None;
        }
        let config = config_of(ini);
        let names = Section::new(&config, GRIPS).ask_text(c"bones", false);
        names.map(|names| act(bones, names))
    }

    /// The corpse that it eats, by the bones that its config names
    unsafe fn grips_eaten(&self, corpse: Who) -> u32 {
        let grips = |model, names: &CStr| {
            let bones: Vec<u16> = names
                .to_bytes()
                .split(|&c| c == b',')
                .map(|name| {
                    let name = std::ffi::CString::new(name.trim_ascii()).unwrap_or_default();
                    models::find(model, name.as_ptr())
                })
                .collect();
            let grips = Grips { model, bones: bones.as_ptr(), count: bones.len() as u32 };
            self.grips(corpse, Some(&grips))
        };
        Self::with_grips(corpse, grips).map_or(KNOWS_NO_BONE, |holds| if holds { HOLDS } else { FAILS })
    }

    unsafe fn answers(&self, what: Ask, a: u32, b: u32, who: Who, place: &mut Vec3) -> u32 {
        let game = game();
        let random = game.random();
        let told = *place;
        match what {
            Ask::PlaceOf => *place = object(who).position(),
            Ask::DirectionOf => *place = object(who).direction(),
            Ask::HeadOf => *place = head_of(object(who)),
            Ask::BoneOf => {
                let shell = shell_of(who);
                if shell.is_null() || !bodies::is_active(shell) {
                    *place = object(who).position();
                } else {
                    self.nearest_part(who, place);
                }
            }
            Ask::NodeOf => return cell_of(object(who)),
            Ask::IsBeingDestroyed => return object(who).goes().into(),

            Ask::NodePlace => *place = level(|graph| graph.position(a)),
            Ask::OpenDirection => *place = self.open_direction(),

            Ask::MayGo => return self.zones().allow_place(told).into(),
            Ask::MayGoNearest => {
                let (cell, found) = self.zones().nearest_or(told, told);
                *place = found;
                return cell;
            }
            Ask::IsOnLevel => return level(|graph| graph.valid_position(told)).into(),
            Ask::NodeAt => return level(|graph| graph.vertex_id(told)),
            Ask::NodeUnder => return level(|graph| graph.cell_near(told, 4.0)).unwrap_or(NONE),
            Ask::NodeTowards => {
                let from = if b != 0 { self.place() } else { level(|graph| graph.position(a)) };
                return straight(a, from, told);
            }
            Ask::IsNode => return level(|graph| graph.valid(a)).into(),

            Ask::SeesEnemy => return self.sees_enemy().into(),
            Ask::EnemyDistance => return object(who).position().distance_to(self.place()).to_bits(),
            Ask::IsWorstEnemy => return (game.relation(self.object, who) == WORST_ENEMY).into(),
            Ask::EnemySees => return self.is_seen_by_enemy().into(),

            Ask::HomeNode => return self.lives_at(HOMES[a as usize & 3], self.object.direction()),
            Ask::HomeNodeTowards => return self.lives_at(Where::Towards, told),
            Ask::OpenAngle => return level(|graph| graph.cover_angle(self.cell(), PI_DIV_6, true, false)).to_bits(),
            Ask::NodeAround => {
                const AROUND_SELF: u32 = 0;
                let (cell, is_there) = if b == AROUND_SELF { self.cell_around(a, 5.0, 25.0, 10) } else { self.cell_around(a, 8.0, 20.0, 5) };
                return if is_there { cell } else { NONE };
            }
            Ask::Cover => {
                let Some(found) = self.best_cover(self.place(), told, f32::from_bits(a), f32::from_bits(b)) else { return NONE };
                *place = found.place;
                return found.cell;
            }
            Ask::CoverNearHit => {
                let wish = CoverWish { from: self.place(), place: told, least: 10.0, most: 20.0, deviation: 0.0, radius: 15.0, is_close: true };
                let Some(found) = self.cover(&wish) else { return NONE };
                *place = found.place;
                return found.cell;
            }
            Ask::MayStay => return self.zones().allow_place(self.place()).into(),
            Ask::CellSize => return level(|graph| graph.header.cell_size).to_bits(),
            Ask::CorpseIsTaken => return being(who).is_taken(game.now()).into(),
            Ask::Health => return (*self.condition.get()).health.to_bits(),
            Ask::WeaponReloads => return super::person::person().is_some_and(|person| person.is_reloading()).into(),
            Ask::Proposed => return self.asks_script_what_to_do(),

            Ask::NumberInSquad => return (*self.being.get()).squad_index.into(),
            Ask::SquadSize => return self.squad().map_or(0, |squad| squad.count(&WORLD)),
            Ask::DoNumberSquad => {
                if let Some(squad) = self.squad() {
                    squad.rank(who, true, &WORLD);
                }
            }
            Ask::DoGiveOrders => {
                if let Some(squad) = self.squad() {
                    squad.update(&WORLD);
                }
            }
            Ask::SquadNear => return self.squad().map_or(0, |squad| squad.near(self.me(), 20.0, &WORLD)),

            Ask::HasAlife => return self.has_alife().into(),
            Ask::IsPhantom => return self.is_phantom().into(),
            Ask::DoSelectTask => self.selects_task(),
            Ask::HasTerrain => return self.has_terrain().into(),
            Ask::HasArrived => return self.has_arrived().into(),
            Ask::IsTaskNode => return self.is_at_task().into(),
            Ask::TaskNode => return self.task_cell(),
            Ask::TaskVertex => return self.task_point().into(),
            Ask::IsSameTask => return self.has_same_task().into(),
            Ask::DoTakeTask => self.takes_task(),

            Ask::Roll => return random.rand_i_range(0, a as i32) as u32,
            Ask::RollBetween => return random.rand_i_range(a as i32, b as i32) as u32,
            Ask::RollTo => return random.rand_f_max(f32::from_bits(a)).to_bits(),
            Ask::RollFraction => return random.rand_f_range(f32::from_bits(a), f32::from_bits(b)).to_bits(),
            Ask::Rand => return rand() as u32,

            Ask::Variants => return self.controls.variants(a),
            Ask::HitTime => {
                let time = if self.moves().is_null() { 0.5 } else { self.steers(|controls| controls.hits_after(a, b)) };
                return time.to_bits();
            }
            Ask::AnimationLength => {
                let about = if self.moves().is_null() { None } else { self.steers(|controls| controls.about_motion(a, b)) };
                return about.map_or(0.0, |(_, length)| length).to_bits();
            }
            Ask::DoSay => self.says(a, b),

            Ask::DoTakeCorpse => being(who).eat(true, game.now()),
            Ask::MayDragEaten => {
                let eaten = self.knows.shown.eaten.get();
                return (!eaten.is_null() && Self::with_grips(eaten, |_, _| ()).is_some()).into();
            }
            Ask::DoRelease => self.lets_go(),
            Ask::DoEat => being(who).food -= self.settings().eat_slice_weight,
            Ask::DoGrip if a != 0 => return self.grips_eaten(who),
            Ask::DoGrip => return if self.grips(who, None) { HOLDS } else { FAILS },
            Ask::IsGripping => return self.is_gripping().into(),
            Ask::DoKick => return kick(self.object, who).into(),
            Ask::DoMindAnomalies => self.anomalies.set_active(a != 0),
            Ask::NodeNearest => {
                let (cell, _) = self.zones().nearest_or(self.place(), Vec3::ZERO);
                return if cell != NONE && self.zones().allow_cell(cell) { cell } else { NONE };
            }

            Ask::DoMindScriptEnemy => {
                if who == self.knows.shown.script_enemy.get() {
                    self.learns(Known::NoteEnemy, who);
                    let has_enemy = !self.knows.shown.enemy.get().is_null();
                    self.knows.shown.script_enemy.set(if has_enemy { null() } else { who });
                }
            }
            Ask::DoLeaveFight => {
                if let Some(life) = game.life_of(who) {
                    let being = &mut *life.being;
                    if a == 0 {
                        being.is_aggressive = false;
                    } else if !life.is_alive() {
                        being.is_aggressive = false;
                        being.starts_attack = false;
                    }
                }
                self.knows.shown.script_enemy.set(null());
            }
            _ => return self.answers_of_kind(what, a, b, who, place),
        }
        0
    }
}

extern "C" {
    pub(super) fn rand() -> i32;
}

impl Beast {
    /// It thinks from now on. What only its kind has is null if there is nothing.
    pub(super) unsafe fn begins_to_think(&self, kind: Whole, special: *const c_void) {
        let parts = Parts {
            knows: &self.knows.shown,
            home: &*self.home,
            common: &*self.common,
            settings: self.settings.as_ptr(),
            on_move: self.on_move.as_ptr(),
            special,
            lifting: self.lifts.get().map_or(null(), |lifts| &raw const lifts.lifting),
            melee: &*self.melee,
            controls: &*self.controls,
        };
        let before = self.mind.replace(Box::into_raw(Box::new(Tree::new(kind, parts))));
        if !before.is_null() {
            drop(Box::from_raw(before));
        }
    }
}

exports! {
    /// May a corpse be dragged by this bone?
    fn xr_rs_beast_may_drag(grips: &Grips, bone: u16) -> bool {
        let named = core::slice::from_raw_parts(grips.bones, grips.count as usize);
        let mut bone = bone;
        while bone != models::root(grips.model) {
            if named.contains(&bone) {
                return true;
            }
            bone = models::parent(grips.model, bone);
        }
        false
    }
}
