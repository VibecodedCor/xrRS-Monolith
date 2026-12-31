//! What scripts do to an object as a thing in the world: they turn, push, hit, light up and blow up things, change their models, put
//! particles on them, and switch torches.

use super::bind::offer::{offer, overload, Any, LuaFunction, New, Nothing, Pointer, Text};
use super::lua::State;
use super::objects::{form, game, id, name_of, object, part, there, Kind, Name};
use super::owners::{complain, given, shown, Miss, Object, Try, G};
use super::records::{GameObject, Hit};
use crate::creatures::phantom::Phantom;
use crate::game_object::wants_to_go;
use crate::game_server::events::ev::CHANGE_VISUAL;
use crate::graphics::light_track::{brightness_of, sky_on};
use crate::graphics::hands as models;
use crate::hit::{Blow, PackedPlace};
use crate::items::device::{lights_up, HandDevice};
use crate::items::explosion;
use crate::items::explosive::Explosion;
use crate::items::lamps::Lamp;
use crate::items::torch::HeadTorch;
use crate::leftovers::calls;
use crate::math::{Matrix, Vec3};
use crate::items::item::Item;
use crate::object::{Kind as Part, Object as Thing};
use crate::physics::{for_scripts as physics, hands as shells};
use crate::player::Player;
use crate::ragdoll::{body::xr_rs_body_put, support};
use crate::reactions::bone_effects::{self, ALL, FOREVER};
use crate::solids::rules::steps_in;
use crate::stalkers::parts::Parts;
use core::ffi::CStr;
use core::ptr::null_mut;

const NO_BODY: &str = "this can have no body in the world of physics";
const NO_BONE: &str = "there is no such bone";
const NO_HIT: &str = "a hit is missing, or who hits";

/// What can have a body in the physics
unsafe fn holder(o: *mut Object) -> Option<Thing> {
    Some(game(o)).filter(|it| it.is(Part::PhysicsShellHolder))
}

/// The body that somebody walks with, if there is one
unsafe fn walker_follows(it: Thing, form: &Matrix) {
    let support = if it.is(Part::EntityAlive) { support::of(it) } else { null_mut() };
    if !support.is_null() {
        xr_rs_body_put(support.cast(), form);
    }
}

/// Puts it somewhere else, or turns it. Its body goes with it.
unsafe fn put(g: G, wakes: bool, to: impl FnOnce(&Matrix) -> Matrix) -> Try<Nothing> {
    if let Some(it) = holder(object(g)?) {
        let form = to(&it.place());
        it.set_place(form);
        if let Some(body) = it.body() {
            shells::put(body, &form);
            if wakes {
                shells::wake(body, true);
            }
        }
        walker_follows(it, &form);
    }
    Ok(Nothing)
}

fn turned(at: &Matrix, angles: Vec3) -> Matrix {
    Matrix { c: at.c, ..Matrix::from_hpb(angles.x, angles.y, angles.z) }
}

/// Turns something that has a body, and only that.
unsafe fn turn_body(g: G, angles: Vec3, wakes: bool) -> Try<Nothing> {
    let o = object(g)?;
    let Some(it) = holder(o) else { return Ok(Nothing) };
    let Some(body) = it.body() else {
        complain(format!("ForceSetAngle: object {} has no physics shell!", shown(name_of(o, Name::Name))));
        return Ok(Nothing);
    };
    if wakes {
        shells::wake(body, true);
    }
    let form = turned(&it.place(), angles);
    it.set_place(form);
    shells::put(body, &form);
    walker_follows(it, &form);
    Ok(Nothing)
}

unsafe fn push(g: G, direction: Vec3, force: f32, time: u32) -> Try<Nothing> {
    let o = object(g)?;
    let it = holder(o).ok_or(NO_BODY)?;
    if physics::world().is_null() {
        complain("set_const_force : ph_world do not exist!".into());
    } else if let Some(body) = it.body() {
        let until = physics::steps_so_far().wrapping_add(steps_in(time as f32 / 1000.0, physics::step()));
        calls::push(body, direction * force, until, true);
    } else {
        complain(format!("set_const_force : object {} has no physics shell!", shown(name_of(o, Name::Name))));
    }
    Ok(Nothing)
}

unsafe fn particles(g: G, name: Text, bone: Text, says: &str) -> Try<Nothing> {
    /// Whose they are, though no object has this number
    const OF_SCRIPTS: u16 = 9999;
    let Some(o) = there(g).and_then(|o| Thing::new(o.cast())).filter(|o| o.is(Part::PhysicsShellHolder)) else { return Ok(Nothing) };
    let look = o.visual();
    let model = if look.is_null() { null_mut() } else { models::bones(look.cast()) };
    if model.is_null() {
        return Ok(Nothing);
    }
    let number = models::find(model, bone.0);
    if number == ALL {
        return Err(NO_BONE);
    }
    if !models::is_seen(model, number) {
        complain(format!("{says} particles, bone [{}] is not visible now", shown(bone)));
    } else if name.0.is_null() {
        bone_effects::hide_of(o, OF_SCRIPTS, number);
    } else {
        bone_effects::show(o, CStr::from_ptr(name.0), number, OF_SCRIPTS, FOREVER);
    }
    Ok(Nothing)
}

/// `CExplosive`, of which this is what Rust has. None for all others
unsafe fn explosive(o: *mut Object) -> Option<*mut Explosion> {
    crate::items::explosive::of(crate::object::Object::new(o.cast())?)
}

unsafe fn explode(g: G) -> Try<Nothing> {
    let o = object(g)?;
    let explosive = explosive(o);
    if game(o).parent().is_some() {
        complain("CExplosive : cannot explode object wiht parent!".into());
    } else if let Some(explosive) = explosive {
        let thing = Thing::new(o.cast()).expect("it is there");
        (*explosive).blast.by = id(o);
        explosion::announce(explosive, thing, thing.position(), explosion::ground(thing));
    } else {
        Miss::Member("CExplosive", "explode").tell(o);
    }
    Ok(Nothing)
}

unsafe fn hit(g: G, hit: Pointer<Hit>) -> Try<Nothing> {
    let o = object(g)?;
    let hit = hit.0.as_ref().ok_or(NO_HIT)?;
    if hit.draftsman.0.is_null() {
        return Err(NO_HIT);
    }
    given(hit.draftsman)?;
    let whom = crate::object::Object::new(o.cast()).ok_or(NO_HIT)?;
    let mut blow = Blow { place: PackedPlace(Vec3::ZERO), ..Blow::NONE };
    hit.apply(&mut blow);
    let (bone, look) = (hit.bone().text(), whom.visual());
    let model = if look.is_null() { null_mut() } else { models::bones(look.cast()) };
    if !model.is_null() && !bone.0.is_null() && *bone.0 != 0 {
        blow.bone = models::find(model, bone.0);
    }
    crate::whole::send_hit(whom.id(), &blow);
    Ok(Nothing)
}

unsafe fn change_model(g: G, name: Text) -> Try<Nothing> {
    let o = object(g)?;
    let bytes = |text: Text| if text.0.is_null() { &b""[..] } else { CStr::from_ptr(text.0).to_bytes() };
    if bytes(name) != bytes(name_of(o, Name::Visual)) {
        let it = game(o);
        it.send_event(CHANGE_VISUAL, |packet| packet.w_string_z(bytes(name)).expect("a name fits"));
        let name = if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) };
        if let Some(player) = Player::of(it) {
            player.changes_look(Some(name));
        } else if let Some(him) = Parts::of(it) {
            him.whole().looks_like(name);
        } else {
            crate::things::change_model(it, crate::configs::shared(name.to_bytes()));
            let bones = models::bones(it.visual().cast());
            models::forget(bones);
            models::calculate(bones, true);
        }
    }
    Ok(Nothing)
}

unsafe fn each_touched(g: G, tells: LuaFunction) {
    // First all of them: what the script does may change what it touches.
    let mut all = Vec::<u16>::new();
    if let Some(o) = there(g) {
        let object = crate::object::Object::new(o.cast()).expect("it is there");
        let of_zone = match object.part(crate::object::Kind::ScriptZone) {
            Some(zone) => Some(zone.cast::<crate::zones::restrictor::ScriptZone>().as_ref().inside()),
            None => match crate::zones::anomaly_of(object) {
                Some(zone) => Some((*zone).touched()),
                None => crate::anomalies::artefact::felt(object).or_else(|| Some(crate::items::pda::of_thing(object)?.near())),
            },
        };
        match of_zone {
            Some(inside) => all.extend(inside.iter().map(|thing| thing.id())),
            None => all.extend(crate::common_npc::touched_by(object).iter().map(|thing| thing.id())),
        }
    }
    for id in all {
        tells.call((f64::from(id),));
    }
}

unsafe fn light(g: G, sky: bool) -> f32 {
    there(g).map_or(0.0, |o| if sky { sky_on(game(o)) } else { brightness_of(game(o)) })
}

unsafe fn lamp(g: G, does: impl FnOnce(&mut Lamp, bool)) {
    let Some(thing) = there(g).and_then(|o| Thing::new(o.cast())) else { return };
    let lamp = HeadTorch::of(thing).map(HeadTorch::lamp).or_else(|| HandDevice::of(thing)?.lamp());
    if let Some(lamp) = lamp {
        does(lamp, lights_up(thing.parent()));
    }
}

/// Does something with a torch.
unsafe fn torch<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(HeadTorch, Thing) -> T) -> Try<T> {
    let o = object(g)?;
    let thing = Thing::new(o.cast()).expect("it is there");
    let Some(torch) = HeadTorch::of(thing) else {
        Miss::Member("CTorch", member).tell(o);
        return Ok(otherwise);
    };
    Ok(does(torch, thing))
}

/// Does something with what one can wear.
unsafe fn attachable<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(*mut Item) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match game(o).part(Part::InventoryItem) {
        Some(it) => does(it.as_ptr().cast()),
        None => {
            Miss::Member("CAttachableItem", member).tell(o);
            otherwise
        }
    })
}

/// # Safety
/// `l` is a state in which the class `game_object` is registered.
pub(crate) unsafe fn offer_bodies(l: *mut State) {
    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    let functions = functions! {
        // Where it is
        c"force_set_position" => |g, place: Vec3, wakes: bool| put(g, wakes, |form| Matrix { c: place, ..*form });
        c"force_set_rotation" => |g, angles: Vec3, wakes: bool| put(g, wakes, |form| turned(form, angles));
        c"force_set_angle" => |g, angles: Vec3, wakes: bool| turn_body(g, angles, wakes);
        c"angle" => |g| object(g).map(|o| {
            let (heading, pitch, bank) = (*form(o)).hpb();
            New(Vec3::new(heading, pitch, bank))
        });
        c"get_spatial_type" => |g| object(g).map(|o| f64::from(*(*game(o).in_tree()).kind_mut()));
        c"set_spatial_type" => |g, kinds: u32| object(g).map(|o| {
            *(*game(o).in_tree()).kind_mut() = kinds;
            Nothing
        });
        c"destroy_object" => |g| object(g).map(|o| {
            wants_to_go(game(o));
            Nothing
        });

        // The world of physics
        c"set_const_force" => |g, direction: Vec3, force: f32, time: u32| push(g, direction, force, time);
        c"set_fastcall" => |g, asks: LuaFunction, value: Any| object(g).map(|o| {
            calls::each_frame(asks.l, id(o), asks.at, value.at);
            Nothing
        });

        // What happens to it
        c"hit" => |g, how: Pointer<Hit>| hit(g, how);
        c"explode" => |g, _time: u32| explode(g);
        c"set_initiator" => |g, id: u16| {
            match explosive(object(g)?) {
                Some(it) => (*it).blast.by = id,
                None => complain("CExplosive : cannot access class member set_initiator!".into()),
            }
            Try::Ok(Nothing)
        };
        c"reset_bone_protections" => |g, immunities: Text, bones: Text| {
            if let Some(him) = there(g).and_then(|o| Parts::of(crate::object::Object::new(o.cast())?)) {
                him.wears(immunities.0, bones.0);
            }
            Nothing
        };
        c"jump" => |g, place: Vec3, factor: f32| {
            match there(g).and_then(|o| crate::object::Object::new(o.cast())?.whole::<crate::mutants::beast::Beast>()) {
                Some(beast) => (*beast).jumps(place, factor),
                None => complain("CScriptGameObject : cannot process jump for not a monster!".into()),
            }
            Nothing
        };
        c"phantom_set_enemy" => |g, whom: Pointer<GameObject>| {
            if let Some(phantom) = there(g).and_then(|o| game(o).whole::<Phantom>()) {
                (*phantom).haunts(game(given(whom)?));
            }
            Try::Ok(Nothing)
        };
        c"iterate_feel_touch" => |g, tells: LuaFunction| {
            each_touched(g, tells);
            Nothing
        };

        // How it looks
        c"set_visual_name" => |g, name: Text, _force: bool| change_model(g, name);
        c"start_particles" => |g, name: Text, bone: Text| particles(g, name, bone, "start_particles: Cant start");
        c"stop_particles" => |g, _name: Text, bone: Text| particles(g, Text(core::ptr::null()), bone, "stop_particles: Cant stop");
        c"get_luminocity" => |g| light(g, false);
        c"get_luminocity_hemi" => |g| light(g, true);
        // They have done nothing for long.
        c"info_add" => |g, _text: Text| object(g).map(|_| Nothing);
        c"info_clear" => |g| object(g).map(|_| Nothing);

        // Lamps
        // A search light only says that it looks nowhere.
        c"get_current_direction" => |g| {
            if there(g).and_then(|o| part(o, Kind::Projector)).is_none() {
                complain("Script Object : cannot access class member GetCurrentDirection!".into());
            }
            New(Vec3::ZERO)
        };
        c"set_color_animator" => |g, name: Text, flickers: bool, chance: i32, delay: f32, rate: i32| {
            lamp(g, |lamp, _| {
                lamp.animate(if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) }, rate as f32);
                lamp.flicker(flickers, chance, delay);
            });
            Nothing
        };
        c"reset_color_animator" => |g| {
            lamp(g, |lamp, in_world| lamp.calm(in_world));
            Nothing
        };
        c"enable_torch" => |g, on: bool| torch(g, "enable_torch", Nothing, |it, _| {
            it.switch(on);
            Nothing
        });
        c"torch_enabled" => |g| torch(g, "torch_enabled", false, |it, _| it.lamp().on);
        c"update_torch" => |g| torch(g, "update_torch", Nothing, |_, thing| {
            crate::things::frame_of(thing);
            Nothing
        });

        // What one can wear
        c"enable_attachable_item" => |g, on: bool| attachable(g, "enable_attachable_item", Nothing, |it| {
            match HeadTorch::of((*it).object) {
                Some(torch) => torch.turn(on),
                None => Item::turn(it, on),
            }
            Nothing
        });
        c"attachable_item_enabled" => |g| attachable(g, "attachable_item_enabled", false, |it| (*it).is_on);
        c"attachable_item_load_attach" => |g, section: Text| attachable(g, "attachable_item_load_attach", Nothing, |it| {
            Item::hangs_as(it, section.0);
            Nothing
        });
    };
    offer::<GameObject>(l, functions);
}
