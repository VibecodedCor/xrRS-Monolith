//! The memory of an object, and how it begins and ends: what the constructors and destructors of `CObject` and of all classes on it did.
//! Every object has [`Made`], whatever it is. What only some have, a thing to carry or somebody with a bag, is made apart and hangs on it.
//!
//! Original code by GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::{Form, Kind as Is, Life, Living, Moment, Object, State, FORM_OF_DRAWN};
use crate::collide_form;
use crate::common_npc::{self, Npc};
use crate::configs::SharedStr;
use crate::game_object::{body, life, questions::THINKS};
use crate::graphics::light_track::xr_rs_track_free;
use crate::items::gun::face::xr_rs_gun_is;
use crate::items::item::{xr_rs_thing_end, xr_rs_thing_start, Item};
use crate::items::states::kind::KNIFE;
use crate::items::owner::{xr_rs_owner_ends, xr_rs_owner_made, Owner};
use crate::level_space;
use crate::math::Matrix;
use crate::numbers::{xr_rs_object_born, xr_rs_object_gone};
use crate::player::face::xr_rs_player_begins;
use crate::reactions::bone_effects::xr_rs_bone_effects_new;
use crate::scheduler::{xr_rs_scheduler_destroyed, Planned};
use crate::scripts::ordered::{xr_rs_ordered_belong, xr_rs_ordered_free, xr_rs_ordered_new, Ordered};
use crate::shader_bus_ffi::{self, xr_rs_sb_forget};
use crate::solids::Solid;
use crate::spatial::{self, Shared};
use crate::things::{self, DRAWN};
use crate::whole::{self, Kind};
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr::null_mut;
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};

/// An object. An [`Object`] is its address.
#[repr(C)]
pub(crate) struct Made {
    /// `CLS_ID`
    pub(super) class: u64,
    pub(super) planned: Planned,
    /// What the renderer gets begins here, and its [`Form`] is [`FORM_OF_DRAWN`] behind that.
    drawn: usize,
    pub(super) thing: Option<Shared>,
    pub(super) form: Form,
    pub(super) shape: *mut collide_form::Form,
    pub(super) state: State,
    pub(super) life: Life,
    /// Only used in what is a [`Is::PhysicsShellHolder`]
    pub(super) solid: Solid,
    /// Only used in what is a [`Is::Entity`]
    pub(super) living: Living,
    /// Only used in what is an [`Is::InventoryItem`]
    pub(super) item: Item,
    /// Only used in what is an [`Is::InventoryOwner`]
    pub(super) owner: Owner,
    /// Of an [`Is::ScriptEntity`], or null
    pub(super) orders: *mut Ordered,
    /// Of an [`Is::CustomMonster`], or null
    pub(super) npc: *const Npc,
}
const _: () = assert!(offset_of!(Made, form) - offset_of!(Made, drawn) == FORM_OF_DRAWN && offset_of!(Made, class) == 0);

/// It is updated between these milliseconds, unless its class says otherwise.
const PACE: [u32; 2] = [20, 1000];
const PACE_OF_ARTEFACTS: [u32; 2] = [20, 50];

/// A new one, which nobody knows yet. `gun`: of a [`Kind::Gun`], which one, [`crate::items::states::kind`]
///
/// # Safety
/// The game has begun, and this is the main thread. That goes for all of this file.
pub(crate) unsafe fn make(class: u64, kind: Kind, gun: u32) -> Object {
    let made = alloc_zeroed(Layout::new::<Made>()).cast::<Made>();
    if made.is_null() {
        handle_alloc_error(Layout::new::<Made>());
    }
    let it = Object::new(made.cast()).expect("it was just made");
    (*made).class = class;
    begins(it, made, kind);
    if kind.is(Is::PhysicsShellHolder) {
        crate::solids::make(&raw mut (*made).solid, xr_rs_bone_effects_new());
    }
    if kind.is(Is::Entity) {
        (*made).living = Living::new();
    }
    has_parts(it, made, kind);

    (whole::xr_rs_whole_class(kind).make)(it, if kind.is(Is::PhysicsShellHolder) { &raw mut (*made).solid } else { null_mut() }, kind);
    knows_its_parts(it, made, kind, gun);
    it
}

/// A script has made it, and only now it is known for which class of the config.
pub(crate) unsafe fn is_of_class(it: Object, class: u64) {
    (*it.address().cast::<Made>()).class = class;
}

/// `CObject` and `CGameObject`
unsafe fn begins(it: Object, made: *mut Made, kind: Kind) {
    let [least, most] = if kind.is(Is::Artefact) { PACE_OF_ARTEFACTS } else { PACE };
    (*made).planned = Planned::new(&THINKS, least, most);
    (*made).form.place = Matrix::IDENTITY;
    (*made).form.may_have_light = 1;
    let thing = spatial::new_thing(DRAWN, level_space::of_things(), made.cast());
    thing.is_of(it.address(), (&raw const (*made).shape).cast(), (&raw mut (*made).drawn).cast());
    (*made).thing = Some(thing);
    (&raw mut (*made).state).write(State {
        bits: u32::from(u16::MAX),
        name: SharedStr::NULL,
        section: SharedStr::NULL,
        visual_name: SharedStr::NULL,
        is_forced: false,
        parent: None,
        moments: [Moment::default(); 4],
        moments_count: 0,
        updated: 0,
        crow_since: u32::MAX,
        number: xr_rs_object_born(it.address() as usize),
        bullets_ask_model: false,
    });
    life::is_made(it);
}

unsafe fn has_parts(it: Object, made: *mut Made, kind: Kind) {
    if kind.is(Is::InventoryItem) {
        let item = &raw mut (*made).item;
        xr_rs_thing_start(item);
        (*item).object = it;
    }
    if kind.is(Is::InventoryOwner) {
        xr_rs_owner_made(&raw mut (*made).owner);
    }
    if kind.is(Is::ScriptEntity) {
        (*made).orders = xr_rs_ordered_new();
    }
}

/// What it is as a whole hears of what else it has.
unsafe fn knows_its_parts(it: Object, made: *mut Made, kind: Kind, gun: u32) {
    let own = (*made).life.whole;
    match kind {
        Kind::Gun => {
            const SOUND: u32 = 0x8000_0000; // `SOUND_TYPE_WEAPON`, whichever it is
            xr_rs_gun_is(own.cast(), gun, if gun & KNIFE != 0 { 0 } else { SOUND });
        },
        Kind::Car => crate::cars::life::xr_rs_car_has(own.cast(), (*made).orders),
        Kind::Rocket => crate::items::rocket::xr_rs_rocket_is_made(own.cast()),
        _ => {}
    }
    if !(*made).orders.is_null() {
        xr_rs_ordered_belong(&*(*made).orders, it);
    }
    if kind.is(Is::CustomMonster) {
        let Living { being, condition } = (*made).living;
        common_npc::xr_rs_common_npc_is_made(it, being, condition, &raw mut (*made).npc);
    }
    if kind == Kind::Player {
        xr_rs_player_begins(own.cast());
    }
}

/// Its end. Nobody knows it any more.
///
/// # Safety
/// It is from [`make`], and it has left the level.
pub(crate) unsafe fn end(it: Object) {
    let made = it.address().cast::<Made>();
    let kind = it.whole_kind().expect("it was made");
    let own = (*made).life.whole;
    whole::xr_rs_whole_ends(it);
    (whole::xr_rs_whole_class(kind).drop)(own);
    if kind.is(Is::CustomMonster) {
        common_npc::xr_rs_common_npc_ends((*made).npc.cast_mut(), it, it.id());
        (*made).npc = null_mut();
    }
    if !(*made).orders.is_null() {
        xr_rs_ordered_free((*made).orders);
    }
    if kind.is(Is::InventoryOwner) {
        xr_rs_owner_ends(&raw mut (*made).owner);
    }
    if kind.is(Is::InventoryItem) {
        xr_rs_thing_end(&raw mut (*made).item);
    }

    if kind.is(Is::Entity) {
        (*made).living.free();
    }
    if kind.is(Is::PhysicsShellHolder) {
        body::ends(it);
    }
    life::is_deleted(it);
    is_no_object(it, made);
    dealloc(made.cast(), Layout::new::<Made>());
}

/// Before what it is as a whole goes
/// `~CObject` and what it is made of
unsafe fn is_no_object(it: Object, made: *mut Made) {
    let thing = (*made).thing.take().expect("it has its place until now");
    let drawn: *mut c_void = (&raw mut (*made).drawn).cast();
    thing.is_of(null_mut(), core::ptr::null(), drawn);
    xr_rs_object_gone(it.number());
    things::change_model(it, SharedStr::NULL);
    collide_form::xr_rs_form_free(core::mem::replace(&mut (*made).shape, null_mut()));
    xr_rs_track_free((*made).form.light.cast());
    xr_rs_sb_forget(shader_bus_ffi::game(), drawn as _);
    thing.is_of(null_mut(), core::ptr::null(), null_mut());
    drop(thing);

    Planned::plan(&raw mut (*made).planned, false, false);
    xr_rs_scheduler_destroyed((&raw mut (*made).planned) as usize as _);
}

const _: () = assert!(size_of::<Made>() < 1024);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::kinds::KINDS;
    use crate::scripts::class_list::CLIENT_NAMES;

    #[test]
    fn every_object_begins_and_ends() {
        unsafe {
            crate::engine_core::configs::set_settings(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/src/object/test.ltx")).unwrap());
            level_space::begin();
            crate::object_lists::ObjectLists::open();
            for (i, &(kind, gun)) in KINDS.iter().enumerate() {
                if std::env::var("MADE").is_ok_and(|one| one != i.to_string()) {
                    continue;
                }
                eprintln!("MADE {:?}", CLIENT_NAMES[i]);
                let it = make(i as u64, kind, gun);
                assert_eq!((it.class(), it.whole_kind()), (i as u64, Some(kind)));
                end(it);
            }
            level_space::end();
        }
    }
}
