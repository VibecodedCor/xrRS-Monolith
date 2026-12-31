//! What monsters, people and squads do while nobody sees them: from `alife_monster_brain`, `alife_human_brain` and
//! `alife_online_offline_group_brain`. Where they go is a terrain of the scripts, and how they get there is in [`crate::alife::travel`].
//!
//! Original code by Dmitriy Iassenev (GSC Game World), used under the terms in `License.txt` (keep the notice, no commercial use).

use super::deeds;
use super::fields::*;
use super::kinds::Kind;
use crate::alife::game::{self, life, life_of};
use crate::alife::life::List as Of;
use crate::alife::tasks::{select_terrain, Search};
use crate::alife::travel::{self, Movement};
use crate::scripts::journeys::Task;
use core::ptr::null;
use std::collections::BTreeMap;

const NO_TERRAIN: u16 = u16::MAX;

/// Scripts know that of monsters and people as `CALifeMonsterBrain` and `CALifeHumanBrain`.
pub struct Brain {
    pub movement: Movement,
    pub owner: *mut AbstractFields,
    last_search: u64,
    interval: u64,
    pub can_choose: bool,
    /// Drawn when a human is made, and saved
    pub preferences: Option<HumanPreferences>,
    /// Of a squad, by their numbers. Null for one that was read from a save, until all are there
    pub members: BTreeMap<u16, *mut AbstractFields>,
}

impl Brain {
    /// # Safety
    /// `e` can move, and knows where it is.
    pub unsafe fn give(e: Entity) {
        let is_monster = e.is(Kind::ALifeMonsterAbstract);
        let interval = if is_monster {
            let time = game::text_of(e, b"smart_terrain_choose_interval");
            deeds::interval(time).into()
        } else {
            0
        };
        let (all, object) = (e.of::<AbstractFields>(), e.of::<ALifeObjectFields>());
        let brain = Self {
            movement: Movement::new(&raw const object.graph_id, &raw const object.node_id, all.position),
            owner: e.address(),
            last_search: 0,
            interval,
            can_choose: true,
            preferences: e.is(Kind::ALifeHumanAbstract).then(|| crate::engine_core::program::random().draw(deeds::draw_preferences)),
            members: BTreeMap::new(),
        };
        let way = e.of::<MovementFields>();
        let old = core::mem::replace(&mut way.brain, Box::into_raw(Box::new(brain)));
        if !old.is_null() {
            // Who belongs to a squad stays when a script calls `init` again.
            (*way.brain).members = Box::from_raw(old).members;
        }
    }

    /// One whose script does not call `init` of its class gets a brain when it is needed.
    ///
    /// # Safety
    /// `e` can move. Nobody holds the brain while scripts run.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn of<'a>(e: Entity) -> &'a mut Self {
        if e.of::<MovementFields>().brain.is_null() {
            Self::give(e);
        }
        &mut *e.of::<MovementFields>().brain
    }

    /// `prepared`: the movement knows the time and how fast he is now.
    unsafe fn prepare(e: Entity) -> *mut Movement {
        let way = e.of::<MovementFields>();
        let movement = &raw mut Self::of(e).movement;
        (*movement).prepare(game::time(), (*life()).world.clock.normal_factor, way.current_level_going_speed, way.going_speed, &way.terrains);
        movement
    }

    unsafe fn follow(e: Entity, task: *const Task) {
        let movement = &mut Self::of(e).movement;
        movement.path = travel::path::GAME;
        if let Some(task) = task.as_ref() {
            movement.way.target_place = task.place().into();
            movement.way.target_vertex = task.vertex();
            movement.way.target_position = task.position();
        }
    }

    /// Looks for a terrain if he has none.
    ///
    /// # Safety
    /// Scripts run. That goes for all below.
    pub unsafe fn select_task(e: Entity) {
        let brain = &raw mut *Self::of(e);
        let search = Search {
            terrain: &raw mut e.of::<ALifeMonsterAbstractFields>().smart_terrain_id,
            last: &raw mut (*brain).last_search,
            interval: (*brain).interval,
            now: game::time(),
            can_choose: (*brain).can_choose,
        };
        game::with(|host| select_terrain(life(), e.face(), &search, host));
    }

    /// What the terrain that he has chosen tells him to do
    pub unsafe fn task(e: Entity) -> *const Task {
        life_of(Of::Terrains, e.of::<ALifeMonsterAbstractFields>().smart_terrain_id).map_or(null(), |terrain| terrain.task(e.address()))
    }

    pub unsafe fn update(e: Entity) {
        Self::select_task(e);
        if e.of::<ALifeMonsterAbstractFields>().smart_terrain_id == NO_TERRAIN {
            Self::of(e).movement.path = travel::path::NONE;
        } else {
            let task = Self::task(e);
            if !task.is_null() {
                Self::follow(e, task);
            }
        }
        let movement = Self::prepare(e);
        game::with(|host| travel::update(life(), e.face(), movement, host));
    }

    /// Of a squad: where its script sends it
    pub unsafe fn take_task(e: Entity) {
        let task = e.current_task();
        Self::follow(e, task);
        Self::prepare(e);
    }
}

