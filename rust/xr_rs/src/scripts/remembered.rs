//! What an NPC remembers, as scripts see it: what it has seen, heard and been hit by, and the dangers it knows. The lists of it are in
//! [`crate::npc_memory`], and characters give them to scripts (`senses.rs`).

use super::bind::offer::{fields, known, overload, New, Pointer, Read};
use super::bind::whole::Whole;
use super::lua::State;
use super::records::GameObject;
use crate::math::Vec3;
use crate::npc_memory::dangers::Danger;
use crate::npc_memory::sight::Glimpse;
use crate::npc_memory::sounds::Heard;
use crate::npc_memory::{Hit, Memory, Object, Place, Seen};
use core::ffi::{c_int, c_void};

/// `SRotation`
#[repr(C)]
pub(super) struct Turned {
    yaw: f32,
    pitch: f32,
}

/// `SMemoryObject`, with which all of them begin
#[repr(C)]
struct Times {
    now: u32,
    before: u32,
}

/// `CMemoryObject<CEntityAlive>`. That of any object is [`Memory`] itself.
#[repr(transparent)]
struct OfSomebody(Memory);

/// `CMemoryInfo`
#[repr(C)]
struct Known {
    seen: Seen,
    is_seen: bool,
    is_heard: bool,
    is_hit: bool,
}
known!(Turned = "SRotation@", Times = "SMemoryObject@", OfSomebody = "CMemoryObjectOfEntity@", Known = "CMemoryInfo@", Place = "SObjectParams@", Memory = "CMemoryObject@");

type Face = Pointer<GameObject>;

/// What scripts have for an object
unsafe fn face(object: Object) -> Face {
    crate::npc_memory::game::face(crate::object::Object::new(object as *mut c_void))
}

/// `CDangerObject::operator==`: the same thing from the same one, whenever and wherever it was
unsafe fn is_same(a: &Danger, b: &Danger) -> bool {
    let id = |object| crate::object::Object::new(object as *mut c_void).map(|it| it.id());
    id(a.object) == id(b.object) && (a.kind, a.perceived) == (b.kind, b.perceived)
}

/// # Safety
/// `l` is the state of the game, and has the class `game_object`.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_remembered(l: *mut State) {
    Whole::<Turned>::new(c"rotation").fields(fields!(Turned; c"yaw" => yaw, c"pitch" => pitch)).register(l, None);
    Whole::<Place>::new(c"object_params")
        .fields(fields!(Place; ; c"level_vertex" => level_vertex_id, c"position" => position))
        .register(l, None);
    Whole::<Times>::new(c"memory_object")
        .fields(fields!(Times; ; c"level_time" => now, c"last_level_time" => before))
        .register(l, None);

    // Of a class that nobody had offered, so asking for them ended the game.
    let places = || fields!(Memory; ; c"object_info" => object_place, c"self_info" => own_place);
    Whole::<OfSomebody>::new(c"entity_memory_object")
        .derived_from::<Times>(0)
        .fields(places())
        .functions(vec![(c"object", vec![overload(|m: *const OfSomebody| face((*m).0.object))])])
        .register(l, None);
    Whole::<Memory>::new(c"game_memory_object")
        .derived_from::<Times>(0)
        .fields(places())
        .functions(vec![(c"object", vec![overload(|m: *const Memory| face((*m).object))])])
        .register(l, None);
    Whole::<Hit>::new(c"hit_memory_object")
        .derived_from::<OfSomebody>(0)
        .fields(fields!(Hit; ; c"direction" => direction, c"bone_index" => bone, c"amount" => amount))
        .register(l, None);
    Whole::<Seen>::new(c"visible_memory_object").derived_from::<Memory>(0).register(l, None);
    Whole::<Known>::new(c"memory_info")
        .derived_from::<Seen>(0)
        .fields(fields!(Known; ; c"visual_info" => is_seen, c"sound_info" => is_heard, c"hit_info" => is_hit))
        .register(l, None);
    Whole::<Heard>::new(c"sound_memory_object")
        .derived_from::<Memory>(0)
        .fields(fields!(Heard; ; c"power" => power))
        .functions(vec![(c"type", vec![overload(|s: *const Heard| f64::from((*s).sound_type as c_int))])])
        .register(l, None);
    Whole::<Glimpse>::new(c"not_yet_visible_object")
        .fields(fields!(Glimpse; ; c"value" => value))
        .functions(vec![(c"object", vec![overload(|g: *const Glimpse| face((*g).object))])])
        .register(l, None);

    Whole::<Danger>::new(c"danger_object")
        .constants(&[
            // `CDangerObject::EDangerType`
            (c"bullet_ricochet", 0), (c"attack_sound", 1), (c"entity_attacked", 2), (c"entity_death", 3), (c"entity_corpse", 4), (c"attacked", 5),
            (c"grenade", 6), (c"enemy_sound", 7),
            // `EDangerPerceiveType`
            (c"visual", 0), (c"sound", 1), (c"hit", 2),
        ])
        .functions(vec![
            (c"__eq", vec![overload(|d: *const Danger, other: Read<Danger>| is_same(&*d, &*other.0))]),
            (c"position", vec![overload(|d: *const Danger| New::<Vec3>((*d).position))]),
            (c"time", vec![overload(|d: *const Danger| f64::from((*d).time))]),
            (c"type", vec![overload(|d: *const Danger| f64::from((*d).kind as c_int))]),
            (c"perceive_type", vec![overload(|d: *const Danger| f64::from((*d).perceived as c_int))]),
            (c"object", vec![overload(|d: *const Danger| face((*d).object))]),
            (c"dependent_object", vec![overload(|d: *const Danger| face((*d).dependent_object))]),
        ])
        .register(l, None);
}
