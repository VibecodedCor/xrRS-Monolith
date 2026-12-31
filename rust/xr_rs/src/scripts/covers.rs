//! Smart covers and doors, for scripts: into which cover and to which loophole a stalker goes, what he does there and whom he can see
//! from it, and the doors that stalkers open. `set_dest_smart_cover`, `in_loophole_fov`, `register_door_for_npc` and their likes of
//! `game_object`.
//!
//! What a stalker is told ([`Moves`]), what he decides in covers ([`CoverPlans`]), covers and doors are Rust's own, so they are read
//! and written right here. The engine finds covers by their names and keeps the scripts' functions.

use super::bind::offer::{offer, overload, Any, ByValue, Constant, LuaFunction, Nothing, Pointer, Text};
use super::lua::State as Lua;
use super::objects::{name_of, object, somebody, there, Name};
use super::owners::{complain, shown, Miss, Object, Try, G};
use super::records::GameObject;
use super::stalkers::Cover as CoverPoint;
use super::listeners::{self, Known};
use crate::doors::{self, Door, State};
use crate::math::Vec3;
use crate::rules::plans::Property;
use crate::stalkers::cover_plans::{IDLE as HIDES, LOOKOUT as LOOKS_OUT};
use crate::stalkers::level_covers::xr_rs_covers_smart;
use crate::stalkers::parts::Parts as Hider;
use crate::stalkers::smart_covers::{Cover, Loophole, Name as CoverName};
use crate::stalkers::walking::chooser;
use crate::configs::SharedStr;
use super::names::Name as Kept;
use core::ptr::null;

/// A loophole in a cover, `xr_rs_script_post`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Post {
    cover: *const Cover,
    loophole: *const Loophole,
}

const NO_LOOPHOLE: &str = "there is no such loophole";
const NO_COVER: &str = "he goes into no smart cover that has loopholes";
const NO_TARGET: &str = "a game object is missing";
const NO_DOOR: &str = "this is nothing that can be a door";
/// `INV_SLOT_3`
const RIFLES: u32 = 3;

unsafe fn hider(o: *mut Object) -> Option<&'static Hider> {
    Hider::of(crate::object::Object::new(o.cast())?)
}

/// Does something with a stalker, or says that it is none.
unsafe fn with<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(&Hider) -> Try<T>) -> Try<T> {
    let o = object(g)?;
    match hider(o) {
        Some(him) => does(him),
        None => {
            Miss::Member("CAI_Stalker", member).tell(o);
            Ok(otherwise)
        }
    }
}

/// The same for what only somebody alive can be told
unsafe fn with_living(g: G, member: &'static str, does: impl FnOnce(&Hider)) -> Try<Nothing> {
    with(g, member, Nothing, |him| {
        if object(g).is_ok_and(|o| somebody(o).is_some_and(|it| (*it.condition).health > 0.0)) {
            does(him);
        } else {
            complain(format!("CAI_Stalker : do not call {member} when stalker is dead!"));
        }
        Ok(Nothing)
    })
}

/// The name of what somebody is not in
const NOWHERE: Text = Text(c"".as_ptr());

/// Null for none
fn text(name: CoverName) -> Text {
    Text(SharedStr::of_entry(name.entry()).c_text())
}

/// The entry of a text, which stays: he remembers it even if there is no such cover.
unsafe fn entry(text: Text) -> CoverName {
    if text.0.is_null() || *text.0 == 0 {
        return CoverName::NONE;
    }
    let kept = Kept::of(text);
    let entry = (*(&raw const kept).cast::<SharedStr>()).value;
    core::mem::forget(kept);
    CoverName::of(entry.cast())
}

unsafe fn named(cover: CoverName, loophole: CoverName) -> Try<Post> {
    let cover = xr_rs_covers_smart(cover).as_ref().ok_or(NO_LOOPHOLE)?;
    cover.description.loophole(loophole).map(|loophole| Post { cover, loophole }).ok_or(NO_LOOPHOLE)
}

unsafe fn at(cover: Text, loophole: Text) -> Try<Post> {
    named(entry(cover), entry(loophole))
}

impl Hider {
    /// Where he is, or goes in just now
    unsafe fn post(&self) -> Try<Post> {
        let now = self.moves.now();
        let Some(cover) = now.cover() else {
            let (cover, loophole) = self.walker.entered.get();
            return named(cover, loophole);
        };
        let loophole = now.told_loophole().unwrap_or(now.chosen_loophole());
        if loophole.is_null() { Err(NO_LOOPHOLE) } else { Ok(Post { cover, loophole }) }
    }

    unsafe fn is_chosen_by(&self, function: Option<LuaFunction>, with: Option<Any>) {
        let l = function.map_or(core::ptr::null_mut(), |function| function.l);
        self.choose_with(chooser(l, function.map_or(0, |function| function.at), with.map_or(0, |with| with.at)));
    }
}

impl Post {
    unsafe fn sees(self, place: Vec3) -> bool {
        (*self.cover).sees(&*self.loophole, false, place)
    }

    unsafe fn reaches(self, place: Vec3) -> bool {
        (*self.cover).reaches(&*self.loophole, place)
    }
}

/// The cover that this object has brought. Null for all others
unsafe fn smart(o: *mut Object) -> *const Cover {
    crate::object::Object::new(o.cast()).map_or(null(), |o| xr_rs_covers_smart(CoverName::of(o.name().value.cast())))
}

unsafe fn is_suitable(g: G, cover: Pointer<GameObject>) -> Try<bool> {
    object(g)?;
    if cover.0.is_null() {
        complain("CAI_Stalker::suitable_smart_cover null smart cover specified!".into());
        return Ok(false);
    }
    with(g, "suitable_smart_cover", false, |him| {
        let Some(cover) = there(cover.0).and_then(|o| smart(o).as_ref()) else {
            complain("CAI_Stalker : suitable_smart_cover: passed non-smart_cover object!".into());
            return Ok(false);
        };
        Ok(!cover.traits.can_fire || him.slot_ready() == RIFLES)
    })
}

/// Of anybody who is no stalker
unsafe fn elsewhere(o: *mut Object, asked: &str) -> Text {
    complain(format!("CGameObject: [{}] {asked}() called on non-stalker object", shown(name_of(o, Name::Section))));
    NOWHERE
}

/// How long he hides or looks out
unsafe fn time(g: G, member: &'static str, phase: usize, most: bool) -> Try<f32> {
    with(g, member, f32::MAX, |him| Ok(him.walker.plans.time(phase, most)))
}

unsafe fn set_time(g: G, member: &'static str, phase: usize, most: bool, time: f32) -> Try<Nothing> {
    with(g, member, Nothing, |him| {
        him.walker.plans.set_time(phase, most, time);
        Ok(Nothing)
    })
}

/// `register_door`
unsafe fn make_door(g: G) -> Try<Nothing> {
    object(g)?;
    let me = &*g.cast::<Known>();
    if me.door.get().is_null() {
        me.door.set(listeners::there(g).and_then(|o| doors::make(o)).ok_or(NO_DOOR)?);
    }
    Ok(Nothing)
}

/// The door that a script made of an object, if both are still there
unsafe fn door<'a>(g: G) -> Option<&'a Door> {
    listeners::there(g)?.door().map(|door| &*door)
}

unsafe fn no_door(g: G) -> Nothing {
    if door(g).is_some() {
        doors::forget((*g.cast::<Known>()).door.replace(null()));
    }
    Nothing
}

unsafe fn arrived(g: G, state: State) -> Nothing {
    if let Some(door) = door(g) {
        Door::is_there(door, state);
    }
    Nothing
}

unsafe fn lock(g: G, locked: bool) -> Nothing {
    if let Some(door) = door(g) {
        door.lock(locked);
    }
    Nothing
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_covers(l: *mut Lua) {
    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Tells a stalker something.
    macro_rules! told {
        ($g:ident, $member:literal, |$him:ident| $does:expr) => {
            with($g, $member, Nothing, |$him| {
                $does;
                Ok(Nothing)
            })
        };
    }
    let functions = functions! {
        // Where he is and goes
        c"get_current_smart_cover_name" => |g| {
            let o = object(g)?;
            Try::Ok(match hider(o) {
                Some(him) => him.cover_here().map_or(NOWHERE, |cover| text(cover.name)),
                None => elsewhere(o, "get_current_smart_cover_name"),
            })
        };
        c"get_current_loophole_id" => |g| {
            let o = object(g)?;
            Try::Ok(match hider(o) {
                Some(him) => him.loophole_here().map_or(NOWHERE, |loophole| text(loophole.name)),
                None => elsewhere(o, "get_current_loophole_id"),
            })
        };
        // C++ said that everybody else is in one.
        c"in_smart_cover" => |g| with(g, "in_smart_cover", true, |him| Ok(him.moves.is_in_cover()));
        c"set_dest_smart_cover" =>
            |g, cover: Text| told!(g, "set_dest_smart_cover", |him| him.moves.wanted().go_into(entry(cover))),
            |g| told!(g, "set_dest_smart_cover", |him| him.moves.wanted().leave_cover());
        c"get_dest_smart_cover" => |g| with(g, "get_dest_smart_cover", None, |him| {
            let cover = him.moves.wanted().cover();
            Ok(cover.map(|cover| Constant((&raw const *cover).cast::<CoverPoint>())))
        });
        c"get_dest_smart_cover_name" => |g| with(g, "get_dest_smart_cover_name", Text(null()), |him| {
            let name = him.moves.wanted().cover_name();
            Ok(if name == CoverName::NONE { NOWHERE } else { text(name) })
        });
        c"set_dest_loophole" =>
            |g, loophole: Text| with(g, "set_dest_loophole", Nothing, |him| {
                let (wanted, loophole) = (him.moves.wanted(), entry(loophole));
                if wanted.cover().is_none() && loophole != CoverName::NONE {
                    return Err(NO_COVER);
                }
                wanted.go_to(loophole);
                Ok(Nothing)
            }),
            |g| told!(g, "set_dest_loophole", |him| him.moves.wanted().leave_loophole());
        c"get_smart_cover_description" => |g| {
            let Some(cover) = there(g).and_then(|o| smart(o).as_ref()) else {
                complain("smart_cover::object : cannot access class member get_smart_cover_description!".into());
                return Text(null());
            };
            Text(cover.description.name().text())
        };
        c"suitable_smart_cover" => |g, cover: Pointer<GameObject>| is_suitable(g, cover);

        // What he does there
        c"set_smart_cover_target" =>
            |g, place: ByValue<Vec3>| told!(g, "set_smart_cover_target", |him| him.moves.wanted().set_fire_place(Some(place.0))),
            |g, whom: Pointer<GameObject>| with(g, "set_smart_cover_target", Nothing, |him| {
                if whom.0.is_null() {
                    return Err(NO_TARGET);
                }
                him.moves.wanted().set_fire_object(there(whom.0).map_or(null(), |o| o.cast_const().cast()));
                Ok(Nothing)
            }),
            |g| told!(g, "set_smart_cover_target", |him| him.moves.wanted().set_fire_place(None));
        c"set_smart_cover_target_selector" =>
            |g, chooses: LuaFunction| told!(g, "set_smart_cover_target_selector", |him| him.is_chosen_by(Some(chooses), None)),
            |g, chooses: LuaFunction, with_it: Any|
                told!(g, "set_smart_cover_target_selector", |him| him.is_chosen_by(Some(chooses), Some(with_it))),
            |g| told!(g, "set_smart_cover_target_selector", |him| him.is_chosen_by(None, None));
        c"set_smart_cover_target_idle" => |g| with_living(g, "set_smart_cover_target_idle", |him| him.walker.plans.want(Property::LoopholeIdle));
        c"set_smart_cover_target_lookout" => |g| with_living(g, "set_smart_cover_target_lookout", |him| him.walker.plans.want(Property::LookedOut));
        c"set_smart_cover_target_fire" => |g| with_living(g, "set_smart_cover_target_fire", |him| him.walker.plans.want(Property::LoopholeFire));
        c"set_smart_cover_target_fire_no_lookout" =>
            |g| with_living(g, "set_smart_cover_target_fire_no_lookout", |him| him.walker.plans.want(Property::LoopholeFireNoLookout));
        c"set_smart_cover_target_default" =>
            |g, on: bool| with_living(g, "set_smart_cover_target_default", |him| him.moves.visit().wants_default.set(on));
        c"idle_min_time" => |g, time: f32| set_time(g, "idle_min_time", HIDES, false, time), |g| time(g, "idle_min_time", HIDES, false);
        c"idle_max_time" => |g, time: f32| set_time(g, "idle_max_time", HIDES, true, time), |g| time(g, "idle_max_time", HIDES, true);
        c"lookout_min_time" =>
            |g, time: f32| set_time(g, "lookout_min_time", LOOKS_OUT, false, time), |g| time(g, "lookout_min_time", LOOKS_OUT, false);
        c"lookout_max_time" =>
            |g, time: f32| set_time(g, "lookout_max_time", LOOKS_OUT, true, time), |g| time(g, "lookout_max_time", LOOKS_OUT, true);

        // Whom he can see from it
        c"in_loophole_fov" => |g, cover: Text, loophole: Text, place: Vec3|
            with(g, "in_loophole_fov", false, |_| Ok(at(cover, loophole)?.sees(place)));
        c"in_current_loophole_fov" => |g, place: Vec3| with(g, "in_current_loophole_fov", false, |him| Ok(him.post()?.sees(place)));
        c"in_loophole_range" => |g, cover: Text, loophole: Text, place: Vec3|
            with(g, "in_loophole_range", false, |_| Ok(at(cover, loophole)?.reaches(place)));
        c"in_current_loophole_range" => |g, place: Vec3| with(g, "in_current_loophole_range", false, |him| Ok(him.post()?.reaches(place)));
        c"apply_loophole_direction_distance" =>
            |g, distance: f32| told!(g, "apply_loophole_direction_distance", |him| him.moves.visit().near.set(distance)),
            |g| with(g, "apply_loophole_direction_distance", f32::MAX, |him| Ok(him.moves.visit().near.get()));

        // Doors
        c"register_door_for_npc" => |g| make_door(g);
        c"unregister_door_for_npc" => |g| no_door(g);
        c"on_door_is_open" => |g| arrived(g, State::Open);
        c"on_door_is_closed" => |g| arrived(g, State::Closed);
        c"lock_door_for_npc" => |g| lock(g, true);
        c"unlock_door_for_npc" => |g| lock(g, false);
        c"is_door_locked_for_npc" => |g| door(g).is_some_and(|door| door.is_locked());
        c"is_door_blocked_by_npc" => |g| door(g).is_some_and(|door| door.is_blocked());
    };
    offer::<GameObject>(l, functions);
}
