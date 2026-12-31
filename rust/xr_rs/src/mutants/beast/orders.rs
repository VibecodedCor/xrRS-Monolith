//! What scripts order a mutant to do: `base_monster_script.cpp`

use super::super::body::state;
use super::super::knows::Deed as Known;
use super::super::states::tree::Deed as Thought;
use super::*;
use crate::rules::orders::{self, Ask, Delay, Follower, MapGoal};
use crate::rules::Game as Rules;
use crate::scripts::ordered::Part;
use crate::scripts::orders::{Move, Order};

/// `eSP_ForceSpeed`
const FORCE_SPEED: i32 = 1;
/// `EMonsterState`, by `orders::State`
const STATES: [u32; 4] = [state::REST, state::EAT, state::ATTACK, state::PANIC];

fn coordinate(place: Vec3, axis: u32) -> u32 {
    [place.x, place.y, place.z][axis as usize].to_bits()
}

impl Beast {
    /// `ProcessScripts` before it follows its orders. May it?
    pub(super) unsafe fn hears_scripts(&self) -> bool {
        let common = &self.common;
        if !self.life().is_alive() || common.runs_script.get() {
            return false;
        }
        common.runs_script.set(true);
        common.looks_left.set(false);
        common.looks_right.set(false);
        common.obeys_script.set(false);
        true
    }

    /// The same afterwards
    pub(super) unsafe fn heard_scripts(&self) {
        let common = &self.common;
        self.remembers();
        self.controls.coast();
        let obeys = common.obeys_script.get();
        if obeys {
            self.thinks(Thought::GoOnForced, 0);
        }
        self.takes_pace();
        if common.obeys_script.get() {
            self.learns(Known::UnforceEnemy, null());
            self.learns(Known::UnforceCorpse, null());
        }
        common.moves_as_wanted.set(false);
        common.runs_script.set(false);
    }

    /// `AssignGamePathIfNeeded`: does it have to go by the map?
    unsafe fn goes_by_map(&self, to: Vec3, cell: u32) -> bool {
        let common = &self.common;
        let answer = |what, a: u32, _: u32| match what {
            Ask::IsCell => level(|graph| graph.valid(a)).into(),
            Ask::IsPlace => level(|graph| graph.valid_position(to)).into(),
            Ask::CellAt => level(|graph| graph.vertex_id(to)),
            Ask::PathCell => self.controls.target().0.cell,
            Ask::IsPathActual => self.controls.target().1.into(),
            Ask::PathTarget => coordinate(self.controls.target().0.place, a),
            Ask::MapPointOf => here::place_of(a).unwrap_or(u16::MAX).into(),
            Ask::IsMapPoint => here::map().is_some_and(|map| (a as usize) < map.graph().vertices().len()).into(),
            Ask::OwnMapPoint => map_point_of(self.object).into(),
            Ask::GoByMap => {
                self.controls.way().wander(Some(a));
                self.heads_for_point(a);
                0
            }
            _ => 0,
        };
        let mut goal = MapGoal { place: common.map_place.get(), cell: common.map_cell.get() };
        let goes = orders::go_by_map(&mut goal, to, cell, Rules(&answer));
        common.map_place.set(goal.place);
        common.map_cell.set(goal.cell);
        goes
    }

    /// `bfAssignMovement`. Is it still on its way?
    unsafe fn is_sent(&self, order: *mut Order) -> bool {
        let common = &self.common;
        let to: *mut Move = &raw mut (*order).go;
        let goal = || object((*to).object);
        let leader = Cell::new(None::<Object>);
        let offset = Cell::new(Vec3::ZERO);
        let beside = |z: u32| {
            let leader = leader.get().expect("a leader");
            (leader, leader.position().add(Vec3 { z: f32::from_bits(z), ..offset.get() }))
        };
        let of_all = |name: &CStr, usual: f32| self.thing.with_section_of_game(c"monsters_common", |all| all.float_if(name).unwrap_or(usual)).to_bits();
        let goes = |place, cell| {
            self.controls.way().go_to(Spot { cell, place });
            0
        };
        let answer = |what, a: u32, b: u32| match what {
            Ask::IsDead => (!self.life().is_alive()).into(),
            Ask::IsWayNew => {
                self.has_new_way_since((*order).until.start).into()
            }
            Ask::EndDistance => (*to).to_end.to_bits(),
            Ask::IsNearEnd => self.controls.is_way_over(self.place(), f32::from_bits(a)).into(),
            Ask::IsWayActual => self.is_way_actual().into(),
            Ask::IsWayDone => self.is_way_done().into(),
            Ask::Animate => {
                self.controls.wants_action(a);
                0
            }
            Ask::ForceSpeed => {
                common.moves_as_wanted.set(a != 0);
                0
            }
            Ask::GoesByMapToObject => self.goes_by_map(Vec3::ZERO, cell_of(goal())).into(),
            Ask::HeadForObject => goes(goal().position(), cell_of(goal())),
            Ask::Patrol => {
                self.controls.patrols();
                self.patrols(to);
                0
            }
            Ask::HasPreviousPoint => ((*to).previous_point != NONE).into(),
            Ask::SetPreviousPoint => {
                self.patrols_from((*to).previous_point);
                0
            },
            Ask::GoesByMapToPlace => self.goes_by_map((*to).place, NONE).into(),
            Ask::HeadForPlace => goes((*to).place, NONE),
            Ask::HasGroup => self.has_group().into(),
            Ask::HasLeader => {
                leader.set(self.leader());
                leader.get().is_some().into()
            }
            Ask::LeastOffset => of_all(c"script_move_min_offset_from_leader", 3.0),
            Ask::MostOffset => of_all(c"script_move_max_offset_from_leader", 9.0),
            Ask::Random => game().random().rand_f_max(1.0).to_bits(),
            Ask::Offset => {
                offset.set(Vec3::new(f32::from_bits(a), f32::from_bits(b), 0.0));
                0
            }
            Ask::CellBesideLeader => {
                let (leader, place) = beside(a);
                straight(cell_of(leader), leader.position(), place)
            }
            Ask::IsCell => level(|graph| graph.valid(a)).into(),
            Ask::FollowLeader => goes(beside(a).1, NONE),
            Ask::GoesByMapToCell => self.goes_by_map((*to).place, (*to).cell).into(),
            Ask::HeadForCell => goes((*to).place, (*to).cell),
            Ask::Jump => {
                self.steers(|controls| controls.jump_there((*to).place, Some((*to).to_end)));
                0
            }
            _ => 0,
        };
        let mut is_done = (*to).is_done;
        let mut follower = Follower { offset: common.beside_leader.get(), chosen: common.beside_leader_since.get() };
        let (kind, action, is_fast) = ((*to).goal, (*to).action as u32, (*to).is_fast == FORCE_SPEED);
        let goes_on = orders::send_monster(&mut is_done, kind, action, is_fast, &mut follower, game().now(), Rules(&answer));
        (*to).is_done = is_done;
        common.beside_leader.set(follower.offset);
        common.beside_leader_since.set(follower.chosen);
        goes_on
    }

    /// `bfAssignWatch`
    unsafe fn is_turned(&self, order: *mut Order) -> bool {
        let look = &raw mut (*order).look;
        let to = Cell::new(Vec3::ZERO);
        let answer = |what, a: u32, b: u32| {
            match what {
                Ask::Animate => self.controls.wants_action(a),
                Ask::Place => return coordinate(self.place(), b),
                Ask::Aim => to.set(Vec3::new(f32::from_bits(a), f32::from_bits(b), 0.0)),
                Ask::LookAt => {
                    to.set(Vec3 { z: f32::from_bits(a), ..to.get() });
                    self.looks_at(to.get());
                }
                Ask::IsTurning => return self.controls.is_turning().into(),
                _ => (),
            }
            0
        };
        let mut is_done = (*look).is_done;
        let goes_on = orders::turn_monster(&mut is_done, (*look).kind as u32, (*look).at, Rules(&answer));
        (*look).is_done = is_done;
        goes_on
    }

    /// `bfAssignAnimation`
    unsafe fn is_moved(&self, order: *mut Order) -> bool {
        let motion = &(*order).motion;
        if motion.is_done {
            return false;
        }
        if let Ok(action) = u32::try_from(orders::motion_of(motion.action as u32)) {
            self.controls.wants_action(action);
        }
        true
    }

    /// `bfAssignSound`, of a mutant's own sound or none
    unsafe fn is_told_to_say(&self, order: *mut Order) -> bool {
        const NO_SOUND_OF_ITS_OWN: i32 = -1;
        let noise = &(*order).sound;
        if noise.is_done || noise.of_monster == NO_SOUND_OF_ITS_OWN && !self.orders().follow(Part::Sound, order) {
            return false;
        }
        let (sound, settings) = (noise.of_monster as u32, self.settings());
        let usual = match orders::delay_of_sound(sound) {
            Delay::Silent => return true,
            Delay::None => None,
            Delay::Idle => Some(settings.idle_sound_delay),
            Delay::Eat => Some(settings.eat_sound_delay),
            Delay::Attack => Some(settings.attack_sound_delay),
        };
        const AS_USUAL: i32 = -1;
        let delay = usual.map_or(0, |usual| if noise.delay == AS_USUAL { usual } else { noise.delay as u32 });
        self.says(sound, delay);
        true
    }

    /// `bfAssignMonsterAction`
    unsafe fn is_told_what_to_do(&self, order: *mut Order) -> bool {
        let act = &raw mut (*order).act;
        if (*act).is_done {
            return false;
        }
        let whom: Who = (*act).object;
        let life = game().life_of(whom);
        let answer = |what, a: u32, _: u32| {
            match what {
                Ask::HasTarget => return life.is_some().into(),
                Ask::IsTargetGone => return object(whom).goes().into(),
                Ask::IsTargetAlive => return life.is_some_and(|life| life.is_alive()).into(),
                Ask::TakeCorpse => _ = self.learns(Known::ForceCorpse, whom),
                Ask::TakeEnemy => _ = self.learns(Known::ForceEnemy, whom),
                Ask::TakeState => _ = self.thinks(Thought::Force, STATES[a as usize]),
                _ => (),
            }
            0
        };
        orders::do_with_monster((*act).action as u32, Rules(&answer));
        self.common.obeys_script.set(true);
        !(*act).is_done
    }

    pub(super) fn looks_at(&self, place: Vec3) {
        self.controls.turn_to(super::super::control::heading_of(self.place(), place));
    }
}

/// The point of the map where it is
pub(super) fn map_point_of(object: Object) -> u16 {
    // SAFETY: the second member of `CAI_ObjectLocation`
    unsafe { *(*object.life()).ground.cast::<u16>().add(2) }
}

impl Beast {
    /// `bfAssign...`: it follows a part of an order in its own way.
    pub(super) unsafe fn follows_part(&self, part: Part, order: *mut Order) {
        let usual = |part| self.orders().follow(part, order);
        _ = match part {
            Part::Move => self.is_sent(order),
            Part::Look => usual(part) && self.is_turned(order),
            Part::Motion => usual(part) && self.is_moved(order),
            Part::Sound => self.is_told_to_say(order),
            Part::Monster => usual(part) && self.is_told_what_to_do(order),
            _ => usual(part),
        };
    }
}
