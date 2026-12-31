//! One mutant as a whole: what it knows, its home, its controls and its mind, and what these ask of each other. From `CBaseMonster` and
//! the classes around it in `src/xrGame/ai/monsters`: `CMutantKnows`, `CMutantMind`, `CMonsterHome`, `CControlCall`, `CMonsterSquadManager`.
//!
//! The rules of mutants ask by a `Host` with functions, so that the rigs can answer. Here a [`Beast`] answers, from what it has, what an
//! [`Object`] says of itself, and what the level knows. What it has the world do is in [`world`], and about the player in [`person`]. The
//! game knows a mutant by the classes of `mutant.h`; [`face`] is what those call.
//!
//! Only the thread of the game comes here, and it may come back while something is asked: nothing is borrowed then.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, and the game keeps it as long as it is used.

mod birth;
mod deeds;
pub(crate) mod face;
pub(crate) mod harm;
pub(crate) mod kin;
pub(crate) use kin::drops_grenade;
mod known;
mod life;
pub(crate) mod living;
pub(crate) use face::tells;
mod mind;
mod neck;
mod orders;
pub(crate) mod person;
mod player;
pub(crate) mod senses;
mod steer;
mod way;
pub(crate) mod told;
mod world;
pub(in crate::mutants) use world::game;

use super::common::Mutant;
use super::controls::tracks::Blend;
use super::controls::{Controls, Motion};
use super::fight::{Eyes, Melee};
use super::home::Home;
use super::kind::{Hits, Kind};
use super::knows::Knows;
use super::powers::telekinesis::Telekinesis;
use super::controls::{part, Order};
use super::settings::{Changeable, Mutant as Nature, Rush};
use super::squads::Squad;
use super::zones::Zones;
use super::states::tree::Tree;
use crate::alive::Being;
use crate::condition::Condition;
use crate::graphics::hands::{self as models, Bones, Moves};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use crate::navigation::here;
use crate::navigation::level_graph::{v2d, LevelGraph};
use crate::navigation::steering::Spot;
use crate::navigation::steering_ffi::CNpc;
use crate::npc_memory::mind::Mind;
use crate::object::Object;
use crate::reactions::walking::Walker;
use crate::senses::Touching;
use crate::rules::ffi::exports;
use crate::camera::Effect as Look;
use crate::hit::Blow as Harmed;
use crate::rules::living::Present;
use crate::scripts::records::GameObject;
use crate::stalkers::cover_search::CoverSearch;
use crate::view_effects::PictureEffect;
use crate::weather_config::Section;
use crate::whole::{config_of, has_section_in, Me};
use core::cell::{Cell, OnceCell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};
use harm::Harm;
use neck::Neck;
use player::{effect_id, Guard, Hold};
use std::ffi::CString;

/// `CObject*`, which may be null
pub(super) type Who = *const c_void;

/// `EKindAsk` of the states: no node, nobody's number
const NONE: u32 = u32::MAX;

/// `CBaseMonster`, and what its kind adds
pub struct Beast {
    /// In the game, with the C++ class of it
    thing: Me,
    pub object: Object,
    pub common: Box<Mutant>,
    pub knows: Box<Knows>,
    pub controls: Box<Controls>,
    pub home: Box<Home>,
    settings: Box<Cell<Changeable>>,
    pub mind: Cell<*mut Tree>,
    links: OnceCell<world::Links>,
    zones: Cell<*const CNpc>,
    memory: Cell<*const Mind>,
    being: Cell<*mut Being>,
    /// Its footsteps, and what it touches
    walker: Box<Walker>,
    touched: Touching,
    condition: Cell<*const Condition>,
    melee: Box<Melee>,
    on_move: Box<Cell<Rush>>,
    /// What every mutant of its kind is like
    nature: Box<Cell<Nature>>,
    /// The section that says what its blows do
    blows: Cell<*const c_char>,
    /// How it stands now, and how long its last frame took
    present: Cell<*const Present>,
    /// What only its kind has
    kind: Cell<*mut Kind>,
    /// What its smart terrain has it do: `CALifeSmartTerrainTask`
    task: Cell<*const crate::scripts::journeys::Task>,
    /// What a burer and a poltergeist hold in the air
    lifts: Cell<Option<&'static Telekinesis>>,
    /// The things around it that it has looked at last
    near: RefCell<Vec<Object>>,
    /// Its settings without what its spawn changes
    usual: Cell<Changeable>,
    /// How it harms the player who is near
    harms: [Harm; 4],
    guard: Guard,
    /// Those that it keeps away from
    anomalies: Zones,
    /// Only a controller moves it
    neck: Neck,
    /// The squad whose members it keeps away from, once a team was given to it
    pushed_by: Cell<*const Squad>,
    /// While it is hit
    blow: Cell<*const Harmed>,
    hold: Hold,
    /// How the player sees the world who feels a psy dog, and the effect while they do
    aura_look: Cell<Look>,
    aura: Cell<*mut PictureEffect>,
    /// Against an enemy, and near to one
    covers: [CoverSearch; 2],
    panic: Cell<*mut [f32; 2]>,
    /// The model of a bloodsucker when it is no predator
    usual_look: RefCell<CString>,
}

/// Where to look for a cover
struct CoverWish {
    /// Who looks for it is there.
    from: Vec3,
    /// Where the enemy is, or what it is to be near to
    place: Vec3,
    least: f32,
    most: f32,
    deviation: f32,
    radius: f32,
    /// As near as possible
    is_close: bool,
}

/// What is alive, or was: `CEntityAlive`
#[derive(Clone, Copy)]
pub(super) struct Life {
    pub being: *mut Being,
    pub condition: *const Condition,
}

impl Life {
    /// `g_Alive`
    pub unsafe fn is_alive(self) -> bool {
        (*self.condition).health > 0.0
    }
}

/// `need_shotmark`: a burer behind his shield gets no marks of bullets. All other objects do.
///
/// # Safety
/// It is there.
pub(crate) unsafe fn gets_marks(who: Object) -> bool {
    let beast = game().beast(who.address()).as_ref();
    beast.and_then(|beast| beast.kind()).and_then(Kind::burer).is_none_or(|burer| !burer.is_shielded.get())
}

/// Who is there
pub(super) unsafe fn object(who: Who) -> Object {
    Object::new(who.cast_mut()).unwrap_unchecked()
}

/// The cell that it is in: `ai_location().level_vertex_id()`
pub(super) fn cell_of(object: Object) -> u32 {
    // SAFETY: the first member of `CAI_ObjectLocation`, which every object of the game has.
    unsafe { *(*object.life()).ground.cast::<u32>() }
}

/// The middle of what is seen of it: `CObject::Center`
pub(super) unsafe fn center(object: Object) -> Vec3 {
    let look = object.visual();
    if look.is_null() { object.position() } else { object.place().transform_tiny((*models::ball(look.cast())).p) }
}

/// Null if it has no bones
pub(super) unsafe fn bones(object: Object) -> Bones {
    let look = object.visual();
    if look.is_null() { null_mut() } else { models::bones(look.cast()) }
}

unsafe fn bone_place(object: Object, bones: Bones, bone: u16) -> Matrix {
    object.place().mul(&*models::bone_now(bones, bone))
}

/// `get_head_position`
unsafe fn head_of(object: Object) -> Vec3 {
    let beast = game().beast(object.address());
    let name = if beast.is_null() { c"bip01_head".as_ptr() } else { (*beast).nature.get().head_bone };
    let bones = bones(object);
    bone_place(object, bones, models::find(bones, name)).c
}

/// A mutant that aims at its enemy in a jump: how much of that is over, and whom
pub(crate) unsafe fn aims(object: Object) -> Option<(f32, Object)> {
    let beast = object.part(crate::object::Kind::BaseMonster).and_then(|_| game().beast(object.address()).as_ref())?;
    let share = beast.controls.aimed_jump(game().now())?;
    Some((share, Object::new(beast.knows.shown.enemy.get().cast_mut())?))
}

/// The level that is played. There is one as long as there are mutants.
fn level<R>(act: impl FnOnce(&LevelGraph) -> R) -> R {
    here::level(|graph, _| act(graph)).expect("mutants need a level")
}

/// `check_position_in_direction` from the middle of a cell or from a place in it
fn straight(cell: u32, from: Vec3, to: Vec3) -> u32 {
    level(|graph| graph.check_position(cell, v2d(from), v2d(to)))
}

impl Beast {
    /// For the hosts of the rules
    fn ctx(&self) -> *mut c_void {
        (&raw const *self).cast_mut().cast()
    }

    unsafe fn of<'a>(ctx: *mut c_void) -> &'a Beast {
        &*ctx.cast_const().cast()
    }

    fn me(&self) -> Who {
        self.object.address()
    }

    fn life(&self) -> Life {
        Life { being: self.being.get(), condition: self.condition.get() }
    }

    fn settings(&self) -> &Changeable {
        // SAFETY: they change only when it comes into the world, and nobody looks at them then.
        unsafe { &*self.settings.as_ptr() }
    }

    /// Where it may go
    pub(super) fn zones(&self) -> &CNpc {
        // SAFETY: C++ sets them when it loads the mutant.
        unsafe { &*self.zones.get() }
    }

    fn cell(&self) -> u32 {
        cell_of(self.object)
    }

    fn place(&self) -> Vec3 {
        self.object.position()
    }

    /// Null if its model does not move
    unsafe fn moves(&self) -> Moves {
        let bones = bones(self.object);
        if bones.is_null() { null_mut() } else { models::moves(bones) }
    }

    unsafe fn cover(&self, wish: &CoverWish) -> Option<Spot> {
        let keeps = |cell| self.squad().is_some_and(|squad| squad.is_locked_cover(cell));
        let search = if wish.is_close { &self.covers[1] } else { &self.covers[0] };
        let deviation = if wish.is_close { wish.deviation } else { 0.0 };
        let (cell, place) = search.find_for_beast(wish.from, wish.place, [wish.least, wish.most, deviation, wish.radius], crate::navigation::zones_ffi::xr_rs_zones_here(), self.object.id(), game().now(), &keeps)?;
        Some(Spot { cell, place })
    }

    /// `get_node_in_radius`: one so far away, or the last that was tried, and whether it is one
    fn cell_around(&self, cell: u32, from: f32, to: f32, tries: u32) -> (u32, bool) {
        crate::navigation::steering_ffi::cell_around(self.zones(), cell, from, to, tries)
    }
}

/// A text of C++, which stays
pub(in crate::mutants) unsafe fn text<'a>(name: *const c_char) -> &'a CStr {
    CStr::from_ptr(name)
}
