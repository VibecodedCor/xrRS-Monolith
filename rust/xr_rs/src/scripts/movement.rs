//! How somebody moves, for scripts: how a stalker stands, walks and feels, where he is to go and look, the ways that creatures follow,
//! and the zones that they keep to. `set_movement_type`, `set_sight`, `accessible` and their likes of `game_object`.
//!
//! What they are told is Rust's own ([`Moves`], [`Looks`], [`Journey`]), so it is read and written right here.

use crate::navigation::here;
use super::bind::offer::{fields, known, offer, overload, Choice, New, Nothing, Out, Pointer, Text};
use super::bind::whole::Whole;
use super::level;
use super::lua::State;
use super::objects::{name_of, object, stands, Name};
use super::ordered::xr_rs_ordered_way;
use super::owners::{complain, given, seen, shown, Miss, Object, Try, G};
use super::people;
use super::records::GameObject;
use super::world;
use crate::leftovers::rules::is_turning;
use crate::math::scalar::similar;
use crate::common_npc::Npc;
use crate::math::{Vec3, EPS, EPS_L};
use crate::navigation::journey::Journey;
use crate::navigation::level_graph::LevelGraph;
use crate::navigation::movement::{
    xr_rs_movement_change_named, xr_rs_movement_forget_zones, xr_rs_movement_path_name, xr_rs_movement_set_point, xr_rs_movement_take_path,
    xr_rs_movement_zone_names, Movement,
};
use crate::navigation::paths_ffi::xr_rs_ways_find_mended;
use crate::navigation::smooth_way::Wish;
use crate::rules::sight::Turn;
use crate::stalkers::fighter::Setting;
use crate::stalkers::looks::Look;
use crate::stalkers::parts::Parts;
use core::ptr::{null, null_mut};

/// Where somebody looks, `CSightParams`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sight {
    /// `ESightType`
    sort: i32,
    object: Pointer<GameObject>,
    vector: Vec3,
}
known!(Sight = "CSightParams@");

/// `eSightType...`
const DIRECTION: i32 = 2;
const POSITION: i32 = 3;
const OBJECT: i32 = 4;
const FIRE_OBJECT: i32 = 9;
const FIRE_POSITION: i32 = 10;
const NOWHERE_TO_LOOK: i32 = -1;

/// Which list of zones, as [`xr_rs_movement_zone_names`] knows them
#[repr(u32)]
#[derive(Clone, Copy)]
enum Zones {
    Out,
    In,
    BaseOut,
    BaseIn,
}

#[derive(Clone, Copy)]
enum Change {
    Add,
    Remove,
    RemoveAll,
}

const NOT_A_STALKER: &str = "not a stalker";
const NO_VECTOR: &str = "a vector is missing";
const NOWHERE: u32 = u32::MAX;
/// What a place or direction is that nobody has
const NO_PLACE: Vec3 = Vec3::new(f32::MAX, f32::MAX, f32::MAX);

/// A monster or a stalker, and how it goes
#[derive(Clone, Copy)]
struct Walker {
    npc: &'static Npc,
    way: &'static Movement,
}

impl Walker {
    fn journey(&self) -> &Journey {
        self.way.journey()
    }

    unsafe fn may_stand(&self, place: &Vec3) -> bool {
        self.way.may_stand(*place, EPS_L)
    }

    unsafe fn may_enter(&self, cell: u32) -> bool {
        self.way.may_enter(cell, EPS_L)
    }

    unsafe fn zones(&self, which: Zones) -> Text {
        Text(xr_rs_movement_zone_names(self.way, which as u32))
    }

    unsafe fn change_zones(&self, how: Change, out: Text, within: Text) {
        match how {
            Change::RemoveAll => xr_rs_movement_forget_zones(self.way),
            _ => xr_rs_movement_change_named(self.way, &[out.0, within.0], matches!(how, Change::Add)),
        }
    }

    unsafe fn put(&self, place: &Vec3) {
        let him = self.npc.it;
        let mut to = him.place();
        to.c = *place;
        self.way.smooth().outdate();
        if him.is_led() {
            him.is_led_no_more();
        }
        crate::ragdoll::body::xr_rs_body_put(self.npc.support().cast(), &to);
    }
}

unsafe fn walker(o: *mut Object) -> Option<Walker> {
    seen(o).and_then(Npc::of).map(|npc| Walker { npc, way: &*npc.movement })
}

unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Walker, *mut Object) -> Try<T>) -> Try<T> {
    let o = object(g)?;
    match walker(o) {
        Some(it) => does(it, o),
        None => {
            miss.tell(o);
            Ok(otherwise)
        }
    }
}

unsafe fn stalker_of(o: *mut Object) -> Option<&'static Parts> {
    Parts::of(crate::object::Object::new(o.cast())?)
}

unsafe fn with_stalker<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Walker, &'static Parts, *mut Object) -> Try<T>) -> Try<T> {
    let o = object(g)?;
    match walker(o).and_then(|it| Some((it, stalker_of(o)?))) {
        Some((it, parts)) => does(it, parts, o),
        None => {
            miss.tell(o);
            Ok(otherwise)
        }
    }
}

const fn stalker(member: &'static str) -> Miss {
    Miss::Member("CAI_Stalker", member)
}

fn on_level<R>(ask: impl FnOnce(&LevelGraph) -> R) -> Option<R> {
    here::level(|graph, _| ask(graph))
}

/// `set_dest_level_vertex_id`. A cell that is none changes nothing.
unsafe fn go_to_cell(g: G, cell: u32) -> Try<Nothing> {
    with_stalker(g, stalker("set_dest_level_vertex_id"), Nothing, |it, parts, o| {
        if !on_level(|graph| graph.valid(cell)).unwrap_or(false) {
            return Ok(Nothing);
        }
        if !it.may_enter(cell) {
            let zones = |which| shown(it.zones(which));
            complain(format!(
                "set_dest_level_vertex_id: ! you are trying to setup destination for the stalker {}, which is not accessible by its restrictors in[{}] out[{}]",
                shown(name_of(o, Name::Name)), zones(Zones::In), zones(Zones::Out)
            ));
            return Ok(Nothing);
        }
        it.journey().go_to_cell(cell);
        parts.moves.wanted().leave_cover();
        Ok(Nothing)
    })
}

unsafe fn look_along(g: G, way: Pointer<Vec3>) -> Try<Nothing> {
    with_stalker(g, stalker("set_desired_direction"), Nothing, |_, parts, o| {
        let way = *way.0.as_ref().ok_or(NO_VECTOR)?;
        let blame =
            |what| complain(format!("CAI_Stalker : [{}] set_desired_direction - you passed {what} direction!", shown(name_of(o, Name::Name))));
        if similar(way.magnitude(), 0.0, EPS) {
            blame("zero");
        } else if !similar(way.magnitude(), 1.0, EPS) {
            blame("non-normalized");
        }
        parts.moves.wanted().set_direction(Some(way.normalize_safe()));
        Ok(Nothing)
    })
}

unsafe fn look(g: G, at: impl FnOnce() -> Try<Look>) -> Try<Nothing> {
    with_stalker(g, Miss::Member("CSightManager", "set_sight"), Nothing, |_, parts, _| {
        parts.looks.set(at()?);
        Ok(Nothing)
    })
}

/// Makes a direction 1 long, also that of the script.
unsafe fn vector_of(sort: Choice, vector: *mut Vec3) -> Vec3 {
    match vector.as_mut() {
        Some(vector) => {
            if sort.0 == DIRECTION {
                *vector = world::unit(*vector);
            }
            *vector
        }
        None => Vec3::ZERO,
    }
}

unsafe fn look_there(g: G, sort: Choice, vector: Pointer<Vec3>) -> Try<Nothing> {
    look(g, || {
        let fires = sort.0 == FIRE_POSITION;
        Ok(Look::new(if fires { POSITION } else { sort.0 } as u32, vector_of(sort, vector.0), 0, fires, false))
    })
}

unsafe fn look_at(g: G, what: Pointer<GameObject>, uses_torso: bool, fires: bool, stays_level: bool) -> Try<Nothing> {
    look(g, || {
        let sort = if fires { FIRE_OBJECT } else { OBJECT };
        Ok(Look::new(sort as u32, Vec3::ZERO, given(what)? as usize, uses_torso, false).level(stays_level))
    })
}

unsafe fn sight(g: G) -> Try<New<Sight>> {
    let nothing = Sight { sort: NOWHERE_TO_LOOK, object: Pointer(null_mut()), vector: NO_PLACE };
    with_stalker(g, stalker("sight_params"), nothing, |_, parts, _| {
        let look = parts.looks.current().unwrap_or(Look::new(0, Vec3::ZERO, 0, false, false));
        let object = seen(look.object() as *mut Object).map_or(Pointer(null_mut()), |it| it.for_scripts());
        Ok(Sight { sort: look.sort() as i32, object, vector: look.vector() })
    })
    .map(New)
}

unsafe fn place_after(g: G, distance: f32, place: Pointer<Vec3>) -> Try<f64> {
    let o = object(g)?;
    let Some(place) = place.0.as_mut() else {
        complain("CAI_Stalker : location_on_path -> specify destination location!".into());
        return Ok(NOWHERE.into());
    };
    let Some(it) = walker(o) else {
        stalker("location_on_path").tell(o);
        return Ok(NOWHERE.into());
    };
    let (at, cell) = it.journey().smooth().place_after(distance).map_or_else(|| stands(o), |point| (point.position, point.vertex_id));
    *place = at;
    Ok(cell.into())
}

/// `vertex_in_direction`: how far it could go on that way without leaving its zones
unsafe fn end_of_way(g: G, cell: u32, way: Vec3, distance: f32) -> Try<f64> {
    with(g, Miss::Member("CCustomMonster", "vertex_in_direction"), NOWHERE, |it, _| {
        if !it.may_enter(cell) {
            complain("CCustomMonster::vertex_in_direction - start vertex id is not accessible!".into());
            return Ok(NOWHERE);
        }
        it.way.close(cell, cell, false);
        let end = on_level(|graph| graph.valid(cell).then(|| level::end_on(graph, cell, way, distance, true))).flatten();
        it.way.open(false);
        Ok(end.unwrap_or(NOWHERE))
    })
    .map(f64::from)
}

/// The script gives a vector too, and gets it back if there is no answer.
unsafe fn nearest_allowed(g: G, place: Vec3, otherwise: Out<Vec3>) -> Try<(f64, New<Vec3>)> {
    let otherwise = otherwise.0.read();
    with(g, zones_of("accessible_nearest"), (NOWHERE, otherwise), |it, _| {
        if it.may_stand(&place) {
            complain("CRestrictedObject : you use accessible_nearest when position is already accessible!".into());
            return Ok((NOWHERE, otherwise));
        }
        let mut result = otherwise;
        Ok((it.way.nearest(&place, &mut result), result))
    })
    .map(|(cell, place)| (cell.into(), New(place)))
}

const fn zones_of(member: &'static str) -> Miss {
    Miss::Member("CRestrictedObject", member)
}

unsafe fn zones(g: G, member: &'static str, which: Zones) -> Try<Text> {
    with(g, zones_of(member), Text(c"".as_ptr()), |it, _| Ok(it.zones(which)))
}

unsafe fn change_zones(g: G, member: &'static str, how: Change, out: Text, within: Text) -> Try<Nothing> {
    with(g, zones_of(member), Nothing, |it, _| {
        it.change_zones(how, out, within);
        Ok(Nothing)
    })
}

/// # Safety
/// `l` is a state in which the class `game_object` is registered.
pub(crate) unsafe fn offer_movement(l: *mut State) {
    Whole::<Sight>::new(c"CSightParams")
        .made_by(|| Sight { sort: 0, object: Pointer(null_mut()), vector: Vec3::ZERO })
        .constants(&[
            (c"eSightTypeCurrentDirection", 0),
            (c"eSightTypePathDirection", 1),
            (c"eSightTypeDirection", DIRECTION),
            (c"eSightTypePosition", POSITION),
            (c"eSightTypeObject", OBJECT),
            (c"eSightTypeCover", 5),
            (c"eSightTypeSearch", 6),
            (c"eSightTypeLookOver", 7),
            (c"eSightTypeCoverLookOver", 8),
            (c"eSightTypeFireObject", FIRE_OBJECT),
            (c"eSightTypeFirePosition", FIRE_POSITION),
            (c"eSightTypeAnimationDirection", 11),
            (c"eSightTypeDummy", NOWHERE_TO_LOOK),
        ])
        .fields(fields!(Sight; ; c"m_object" => object, c"m_vector" => vector, c"m_sight_type" => sort))
        .register(l, None);
    use Miss::{Line, Member};

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Tells a stalker what is wanted of him.
    macro_rules! want {
        ($g:ident, $member:literal, |$wanted:ident| $does:expr) => {
            with_stalker($g, stalker($member), Nothing, |_, parts, _| {
                let $wanted = parts.moves.wanted();
                $does;
                Ok(Nothing)
            })
        };
    }
    /// How he moves (`now`), or is to (`wanted`)
    macro_rules! tells {
        ($g:ident, $member:literal, $which:ident $what:ident, $otherwise:literal) => {
            with_stalker($g, stalker($member), $otherwise, |_, parts, _| Ok(parts.moves.$which().$what.get() as i32)).map(f64::from)
        };
    }
    /// Does something with whoever can walk.
    macro_rules! tell_walker {
        ($g:ident, $miss:expr, |$it:ident, $o:pat_param| $does:expr) => {
            with($g, $miss, Nothing, |$it, $o| {
                $does;
                Ok(Nothing)
            })
        };
    }
    const HERE: &str = "CScriptGameObject";

    let functions = functions! {
        c"set_body_state" => |g, to: Choice| want!(g, "set_body_state", |wanted| wanted.body.set(to.0 as u32));
        c"set_movement_type" => |g, to: Choice| want!(g, "set_movement_type", |wanted| wanted.movement.set(to.0 as u32));
        c"set_mental_state" => |g, to: Choice| want!(g, "set_mental_state", |wanted| wanted.mental.set(to.0 as u32));
        c"set_path_type" => |g, to: Choice| want!(g, "set_path_type", |wanted| wanted.path.set(to.0 as u32));
        c"set_detail_path_type" => |g, to: Choice| want!(g, "set_detail_path_type", |wanted| wanted.smooth.set(to.0 as u32));
        c"body_state" => |g| tells!(g, "body_state", now body, 1);
        c"target_body_state" => |g| tells!(g, "target_body_state", wanted body, 1);
        c"movement_type" => |g| tells!(g, "movement_type", now movement, 2);
        c"target_movement_type" => |g| tells!(g, "target_movement_type", wanted movement, 2);
        c"mental_state" => |g| tells!(g, "mental_state", now mental, 0);
        c"target_mental_state" => |g| tells!(g, "target_mental_state", wanted mental, 0);
        c"path_type" => |g| tells!(g, "path_type", now path, 3);
        // Always a smooth one, as before
        c"detail_path_type" => |g| with_stalker(g, stalker("detail_path_type"), 0.0, |_, _, _| Ok(0.0));

        c"set_desired_position" =>
            |g| want!(g, "set_desired_position", |wanted| wanted.set_place(None)),
            |g, place: Pointer<Vec3>| want!(g, "set_desired_position", |wanted| wanted.set_place(place.0.as_ref().copied()));
        c"set_desired_direction" =>
            |g| want!(g, "set_desired_direction", |wanted| wanted.set_direction(None)),
            |g, way: Pointer<Vec3>| look_along(g, way);
        c"set_dest_level_vertex_id" => |g, cell: u32| go_to_cell(g, cell);
        c"set_dest_game_vertex_id" => |g, point: u16| with_stalker(g, stalker("set_dest_game_vertex_id"), Nothing, |it, _, _| {
            if here::map().is_some_and(|map| usize::from(point) < map.graph().vertices().len()) {
                it.journey().go_to_point(point.into());
            }
            Ok(Nothing)
        });
        c"set_movement_selection_type" => |g, kind: Choice| {
            let o = object(g)?;
            match walker(o).filter(|_| stalker_of(o).is_some()) {
                Some(it) => {
                    it.journey().choose_by(kind.0 as u32);
                    Ok(Nothing)
                }
                None => {
                    stalker("set_movement_selection_type").tell(o);
                    Err(NOT_A_STALKER)
                }
            }
        };
        c"movement_target_reached" => |g|
            with_stalker(g, stalker("movement_target_reached"), false, |_, parts, _| Ok(parts.moves.now().is_as(parts.moves.wanted())));
        c"set_movement_hold" => |g, held: bool|
            with_stalker(g, Line("CAI_Stalker : cannot access class member set_movement_hold!"), Nothing, |_, parts, _| {
                parts.fighter.set(Setting::IsHeld, held.into());
                Ok(Nothing)
            });
        c"movement_enabled" =>
            |g, on: bool| tell_walker!(g, Member("CCustomMonster", "movement_enabled"), |it, o| it.journey().enable(on, stands(o).0)),
            |g| with(g, Member("CCustomMonster", "movement_enabled"), false, |it, _| Ok(it.journey().is_enabled()));
        c"set_npc_position" => |g, place: Vec3| tell_walker!(
            g, Line("ScriptGameObject : attempt to call SetNpcPosition method for non-CCustomMonster object"),
            |it, _| it.put(&place)
        );

        // Where he looks
        c"set_sight" =>
            |g, sort: Choice, vector: Pointer<Vec3>, _lasts: u32| look_there(g, sort, vector),
            |g, sort: Choice, uses_torso: bool, minds_path: bool| look(g, || Ok(Look::new(sort.0 as u32, Vec3::ZERO, 0, uses_torso, minds_path))),
            |g, sort: Choice, vector: Out<Vec3>, uses_torso: bool|
                look(g, || Ok(Look::new(sort.0 as u32, vector_of(sort, vector.0), 0, uses_torso, false))),
            |g, sort: Choice, vector: Pointer<Vec3>| look_there(g, sort, vector),
            |g, what: Pointer<GameObject>| look_at(g, what, false, false, false),
            |g, what: Pointer<GameObject>, uses_torso: bool| look_at(g, what, uses_torso, false, false),
            |g, what: Pointer<GameObject>, uses_torso: bool, fires: bool| look_at(g, what, uses_torso, fires, false),
            |g, what: Pointer<GameObject>, uses_torso: bool, fires: bool, stays_level: bool| look_at(g, what, uses_torso, fires, stays_level);
        c"sight_params" => |g| sight(g);
        c"head_orientation" => |g| with_stalker(g, Member(HERE, "head_orientation"), NO_PLACE, |_, parts, _| {
            let head = (*parts.head).current;
            Ok(Vec3::from_hp(-head.yaw, -head.pitch))
        }).map(New);
        c"is_body_turning" => |g| with(g, Member("CGameObject", "is_body_turning"), false, |it, o| {
            let turns = |part: *const Turn| is_turning((*part).target.yaw, (*part).current.yaw);
            Ok(stalker_of(o).is_some_and(|parts| turns(parts.head)) || turns(it.way.body()))
        });

        // Ways
        c"patrol" => |g| {
            let o = object(g)?;
            let name = match (stalker_of(o).and(walker(o)), seen(o).and_then(|it| people::orders(it))) {
                (Some(it), _) => xr_rs_movement_path_name(it.way),
                (_, Some(orders)) => xr_rs_ordered_way(orders),
                _ => {
                    Member("CGameObject", "GetPatrolPathName").tell(o);
                    null()
                }
            };
            Try::Ok(Text(if name.is_null() { c"".as_ptr() } else { name }))
        };
        c"set_patrol_path" => |g, name: Text, start: Choice, route: Choice, is_random: bool|
            with_stalker(g, stalker("set_patrol_path"), Nothing, |it, _, _| {
                xr_rs_movement_take_path(it.way, xr_rs_ways_find_mended(name.0, true), name.0);
                let patrol = it.journey().patrol();
                patrol.set_start(start.0 as u32);
                patrol.set_route(route.0 as u32);
                patrol.set_random(is_random);
                Ok(Nothing)
            });
        c"inactualize_patrol_path" => |g| with_stalker(g, stalker("inactualize_patrol_path"), Nothing, |it, _, _| {
            it.journey().patrol().outdate();
            Ok(Nothing)
        });
        c"patrol_path_make_inactual" => |g| tell_walker!(g, Member(HERE, "patrol_path_make_inactual"), |it, _| it.journey().patrol().outdate());
        c"path_completed" => |g| with(g, Member(HERE, "path_completed"), false, |it, _| Ok(it.journey().is_completed()));
        c"set_previous_point" => |g, point: i32|
            tell_walker!(g, Member("CGameObject", "set_previous_point"), |it, _| xr_rs_movement_set_point(it.way, point as u32, false));
        c"set_start_point" => |g, point: i32|
            tell_walker!(g, Member("CGameObject", "set_start_point"), |it, _| xr_rs_movement_set_point(it.way, point as u32, true));
        c"get_current_point_index" => |g|
            with(g, Line("CGameObject : cannot call [get_current_patrol_point_index()]!"), NOWHERE, |it, _| Ok(it.journey().patrol().at())).map(f64::from);
        c"extrapolate_length" =>
            |g| with(g, Member("CCustomMonster", "extrapolate_length"), 0.0, |it, _| Ok(it.journey().smooth().extrapolate_length())),
            |g, length: f32| tell_walker!(
                g, Member("CCustomMonster", "extrapolate_length"),
                |it, _| it.journey().smooth().wish(Wish::ExtrapolateLength, length.to_bits())
            );
        c"location_on_path" => |g, distance: f32, place: Pointer<Vec3>| place_after(g, distance, place);
        c"vertex_in_direction" => |g, cell: u32, way: Vec3, distance: f32| end_of_way(g, cell, way, distance);

        // Zones
        c"add_restrictions" => |g, out: Text, within: Text| change_zones(g, "add_restrictions", Change::Add, out, within);
        c"remove_restrictions" => |g, out: Text, within: Text| change_zones(g, "remove_restrictions", Change::Remove, out, within);
        c"remove_all_restrictions" => |g|
            change_zones(g, "remove_all_restrictions", Change::RemoveAll, Text(null()), Text(null()));
        c"in_restrictions" => |g| zones(g, "in_restrictions", Zones::In);
        c"out_restrictions" => |g| zones(g, "out_restrictions", Zones::Out);
        c"base_in_restrictions" => |g| zones(g, "base_in_restrictions", Zones::BaseIn);
        c"base_out_restrictions" => |g| zones(g, "base_out_restrictions", Zones::BaseOut);
        c"accessible" =>
            |g, place: Vec3| with(g, zones_of("accessible"), false, |it, _| Ok(it.may_stand(&place))),
            |g, cell: u32| with(g, zones_of("accessible"), false, |it, _| {
                Ok(on_level(|graph| graph.valid(cell)).unwrap_or(false) && it.may_enter(cell))
            });
        c"accessible_nearest" => |g, place: Vec3, otherwise: Out<Vec3>| nearest_allowed(g, place, otherwise);
    };
    offer::<GameObject>(l, functions);
}
