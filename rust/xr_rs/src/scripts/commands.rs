//! What scripts tell somebody to do, and what of theirs the engine calls: `command`, `set_callback`, `bind_object`,
//! `motivation_action_manager` and their likes of `game_object`.

use super::bind::offer::{offer, overload, Adopted, Any, Choice, Constant, LuaFunction, Maybe, Nothing, Pointer};
use super::bind::whole::Given;
use super::bound::Binder;
use super::calls::{Callback, Theirs};
use super::listeners::there;
use super::lua::State as Lua;
use super::objects::{game, object};
use super::orders::Order;
use super::ordered::{xr_rs_ordered_at, Ordered};
use super::owners::{seen, Miss, Try, G};
use super::people;
use super::records::GameObject;
use crate::common_npc::Npc;
use crate::navigation::movement::xr_rs_movement_ask_on;
use crate::npc_memory::ffi::xr_rs_npc_set_script;
use crate::stalkers::parts::Parts;
use core::ptr::null_mut;

/// Whom the engine asks or tells
#[derive(Clone, Copy)]
enum Listener {
    /// Where to go on after the end of a way
    Patrol,
    /// Whether an enemy counts
    Enemy,
}

const NO_ORDER: &str = "an entity_action is missing";

/// Does something with the orders of somebody, or says that it has none.
unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(crate::object::Object, &Ordered) -> Try<T>) -> Try<T> {
    let o = object(g)?;
    match seen(o).and_then(|it| Some((it, people::orders(it)?))) {
        Some((it, orders)) => does(it, orders),
        None => {
            miss.tell(o);
            Ok(otherwise)
        }
    }
}

unsafe fn listen(g: G, which: Listener, function: Option<LuaFunction>, with: Option<Any>) -> Try<Nothing> {
    let o = object(g)?;
    let Some(npc) = seen(o).and_then(Npc::of) else {
        let member = match which {
            Listener::Patrol => "set_patrol_extrapolate_callback",
            Listener::Enemy => "set_enemy_callback",
        };
        Miss::Member("CCustomMonster", member).tell(o);
        return Ok(Nothing);
    };
    let l = function.as_ref().map_or(null_mut(), |function| function.l);
    let (function, with) = (function.map_or(0, |function| function.at), with.map_or(0, |with| with.at));
    match which {
        Listener::Patrol => xr_rs_movement_ask_on(&*npc.movement, l, function, with),
        Listener::Enemy => xr_rs_npc_set_script(npc.mind, l, function, with),
    }
    Ok(Nothing)
}

/// `set_callback`: about what happens to an object, `Event`
unsafe fn hear(g: G, event: i32, function: Option<LuaFunction>, with: Option<Any>) -> Try<Nothing> {
    object(g)?;
    let callback = function.map_or_else(Callback::default, |function| Callback::at(function.l, function.at, with.map_or(0, |with| with.at)));
    if let Some(o) = there(g) {
        o.listeners().set(event as u32, callback);
    }
    Ok(Nothing)
}

unsafe fn bind(g: G, binder: *mut Binder) -> Try<Nothing> {
    object(g)?;
    if let Some(o) = there(g) {
        o.listeners().bind(binder);
    }
    Ok(Nothing)
}

/// # Safety
/// `l` is a state in which the class `game_object` is registered.
pub(crate) unsafe fn offer_commands(l: *mut Lua) {
    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    let functions = functions! {
        // Orders
        c"command" => |g, order: Maybe<Order>, first: bool|
            with(g, Miss::Member("CSciptEntity", "AddAction"), Nothing, |who, orders| {
                if order.0.is_null() {
                    return Err(NO_ORDER);
                }
                people::command(orders, &*order.0, first);
                Ok(Nothing)
            });
        // A copy, which belongs to the script
        c"action" => |g| with(g, Miss::Member("CSciptEntity", "GetCurrentAction"), None, |_, orders| {
            Ok(xr_rs_ordered_at(orders, 0).as_ref().map(|now| Given(Box::into_raw(Box::new(now.clone())))))
        });
        c"action_by_index" => |g, at: u32| with(g, Miss::Member("CScriptEntity", "GetActionByIndex"), None, |_, orders| {
            let order = xr_rs_ordered_at(orders, at);
            Ok((!order.is_null()).then_some(Constant(order.cast_const())))
        });
        c"motivation_action_manager" => |g| {
            let o = object(g)?;
            let him = crate::object::Object::new(o.cast()).and_then(Parts::of);
            if him.is_none() {
                Miss::Member("CAI_Stalker", "action_planner").tell(o);
            }
            Try::Ok(Pointer(him.map_or(null_mut(), |him| (&raw const *him.brain).cast_mut())))
        };

        // What the engine calls
        c"set_callback" =>
            |g, event: Choice, tells: LuaFunction| hear(g, event.0, Some(tells), None),
            |g, event: Choice, tells: LuaFunction, with: Any| hear(g, event.0, Some(tells), Some(with)),
            |g, event: Choice| hear(g, event.0, None, None);
        c"set_patrol_extrapolate_callback" =>
            |g| listen(g, Listener::Patrol, None, None),
            |g, asks: LuaFunction| listen(g, Listener::Patrol, Some(asks), None),
            |g, asks: LuaFunction, with: Any| listen(g, Listener::Patrol, Some(asks), Some(with));
        c"set_enemy_callback" =>
            |g| listen(g, Listener::Enemy, None, None),
            |g, asks: LuaFunction| listen(g, Listener::Enemy, Some(asks), None),
            |g, asks: LuaFunction, with: Any| listen(g, Listener::Enemy, Some(asks), Some(with));
        c"bind_object" => |g, binder: Adopted<Binder>| bind(g, binder.0);
        c"binded_object" => |g| object(g).map(|_| Theirs(there(g).map_or(null_mut(), |o| o.listeners().binder())));

        c"GetBulletCheckVisual" => |g| object(g).map(|o| (&raw const (*game(o).state()).bullets_ask_model).read_unaligned());
        c"SetBulletCheckVisual" => |g, on: bool| object(g).map(|o| {
            (&raw mut (*game(o).state()).bullets_ask_model).write_unaligned(on);
            Nothing
        });
    };
    offer::<GameObject>(l, functions);
}
