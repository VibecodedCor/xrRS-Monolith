//! `CPHCharacter`: the body of a character as it is made, kept and freed, and who has hit it. What moves it is in [`super::figure`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::figure::*;
use super::grid::Placed;
use super::numbers;
use super::objects::{class, flag};
use super::owned::Synced;
use super::the_world::person_on_level;
use super::world::world;
use crate::area::{self, target};
use crate::engine_core::memory;
use crate::game_settings::fun_allowed;
use crate::graphics::hands as models;
use crate::math::Vec3;
use crate::object::{Object, State as OfObject};
use crate::materials;
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr::null_mut;

/// What [`below`] answers for an object without bones
const SOLID: i32 = 3;
const NOBODY: u16 = u16::MAX;
/// `ALife::eHitTypeStrike`
const STRIKE: i32 = 7;

/// `CPHCharacter`
#[repr(C)]
pub struct Person {
    placed: Placed,
    sync: Synced,
    pub(crate) figure: Figure,
    /// `ALife::EHitType`, which C++ sets
    pub(crate) hit_type: i32,
}
const _: () = assert!(size_of::<Person>() == 1096 && offset_of!(Person, figure) == 168);

static GAME: Game = Game {
    other_damage: &raw const numbers::DAMAGE_FACTOR,
    fun: fun_allowed.as_ptr(),
    player_climbs: crate::level_input::g_actor_allow_ladder.as_ptr(),
    now,
    number,
    below,
    on_level: person_on_level,
};
// SAFETY: the numbers stay, and the main thread writes them.
unsafe impl Sync for Game {}

unsafe extern "C-unwind" fn now() -> u32 {
    numbers::now()
}
unsafe extern "C-unwind" fn number(holder: *mut c_void) -> i32 {
    // A shape can still tell of somebody who is gone already: the memory may be used again or given back by now.
    let holder = Object::of_holder(holder).filter(|it| memory::is_readable(it.state().cast(), size_of::<OfObject>()) && !it.goes());
    holder.map_or(-1, |it| it.id().into())
}
unsafe extern "C-unwind" fn below(own: *mut c_void, from: &Vec3, range: f32, to: &mut Below) -> i32 {
    let own = Object::of_holder(own).map_or(null_mut(), Object::address);
    let Some(found) = area::pick(*from, Vec3::new(0.0, -1.0, 0.0), range, target::STATIC | target::OBJECT, &[own]) else { return 0 };
    to.how_far = found.range;
    let Some(object) = Object::new(found.object) else {
        to.material = area::triangle(found.element).map_or(NOBODY, |(_, material)| material);
        return LEVEL;
    };
    let model = model_of(object);
    if model.is_null() {
        return SOLID;
    }
    to.material = models::material(model, found.element as u16);
    BONE
}

/// `ObjectKinematics`: null if it has no bones
pub(crate) unsafe fn model_of(object: Object) -> models::Bones {
    let look: models::Look = object.visual().cast();
    if look.is_null() { null_mut() } else { models::bones(look) }
}
/// The same of an `IPhysicsShellHolder`
pub(super) unsafe fn model_of_holder(holder: *mut c_void) -> models::Bones {
    Object::of_holder(holder).map_or(null_mut(), |object| unsafe { model_of(object) })
}

pub(crate) unsafe fn new(is_player: bool) -> *mut Person {
    let me = memory::alloc_raw(size_of::<Person>()).cast::<Person>();
    Placed::begin(&raw mut (*me).placed);
    let figure = &raw mut (*me).figure;
    (&raw mut (*me).sync).write(Synced::figure(figure));
    (&raw mut (*me).hit_type).write(STRIKE);
    let mut limits = numbers::RESTS;
    limits.place = super::rest::Limits::new(0.0001, 0.001);
    xr_rs_ph_figure_init(figure, &raw mut (*me).placed.object, me.cast(), &GAME, is_player, &limits);
    me
}

/// `xr_delete`
pub(crate) unsafe fn free(who: *mut Person) {
    xr_rs_ph_person_end(&mut *who);
    Placed::end(&raw mut (*who).placed);
    memory::free(who.cast());
}

/// Its memory stays.
pub(crate) unsafe fn person_drop(me: *mut Person) {
    xr_rs_ph_person_end(&mut *me);
    Placed::end(&raw mut (*me).placed);
}

/// `Create`. `sizes`: the radius and the height
pub(crate) unsafe fn xr_rs_ph_person_make(me: &mut Person, sizes: &Vec3) {
    if me.figure.exists {
        return;
    }
    xr_rs_ph_figure_make(&mut me.figure, sizes, person_on_level());
    me.placed.enter(true);
    me.placed.object.class |= class::CHARACTER;
    me.hit_type = STRIKE;
    if me.figure.is_player {
        xr_rs_ph_figure_make_outlines(&mut me.figure, sizes.y);
        let slide = materials::index_of(br"materials\earth_slide");
        me.figure.slippery = if materials::at(slide).is_some() { slide } else { NOBODY };
    }
}

/// `Destroy`
pub(crate) unsafe fn xr_rs_ph_person_end(me: &mut Person) {
    if !me.figure.exists {
        return;
    }
    assert!(!(*world()).is_processing, "can not deactivate physics character shell during physics processing!!!");
    assert!(!(*world()).is_frozen, "can not deactivate physics character when ph world is freezed!!!");
    assert!(!me.placed.object.is(flag::FROZEN), "can not deactivate freezed !!!");
    me.placed.enter(false);
    xr_rs_ph_figure_destroy(&mut me.figure);
}
