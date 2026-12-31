//! What scripts do with things that somebody holds: motions and states of the hands, addons, upgrades and magazines of weapons, and the
//! picture of a scope. `play_hud_motion`, `weapon_addon_attach`, `install_upgrade`, `unload_magazine` and their likes of `game_object`.

use super::added_motions;
use super::bind::offer::{offer, overload, Answer, Any, LuaFunction, New, Nothing, Pointer, Text, With};
use super::lua::{lua, State};
use super::objects::{name_of, object, there, Name};
use super::owners::{complain, given, seen, shown, Miss, Object, Try, G};
use super::records::GameObject;
use super::windows::{window, Picture, Plain, Window};
use crate::creatures;
use crate::helicopter::Heli;
use crate::interface::window_tree::Face;
use crate::items::gun::Arm;
use crate::items::hand_calls::Hand;
use crate::items::hand_item::Play;
use crate::items::holder;
use crate::items::item::Item;
use crate::items::owner::Owner;
use crate::items::stand::scripts::Mounted;
use crate::items::upgrades;
use crate::object::Kind;
use crate::stalkers::fighter::Setting;
use crate::stalkers::parts::Parts;
use crate::whole;
use core::ffi::{c_int, CStr};

const NO_SCOPE: &str = "there is nothing to see through a scope now";
/// What a thing is in that nobody can hold
const NO_STATE: u32 = 65535;

/// What it does in the hands, if somebody can have it there
unsafe fn held(o: *mut Object) -> Option<Hand> {
    let o = seen(o)?;
    if o.is(Kind::InventoryItem) { Hand::of(o) } else { None }
}

/// The same for anything that has something for the hands
unsafe fn in_hands(o: *mut Object) -> Option<Hand> {
    Hand::of(seen(o)?)
}

unsafe fn item(o: *mut Object) -> Option<*mut Item> {
    seen(o)?.part(Kind::InventoryItem).map(|it| it.as_ptr().cast())
}

unsafe fn gun(o: *mut Object) -> Option<Arm> {
    Arm::of(seen(o)?)
}

unsafe fn magazine(o: *mut Object) -> Option<Arm> {
    Arm::with_magazine(seen(o)?)
}

unsafe fn text<'a>(name: Text) -> &'a CStr {
    if name.0.is_null() { c"" } else { CStr::from_ptr(name.0) }
}

/// Does something with a part of an object, or says that it has none.
unsafe fn with<P, T>(
    g: G,
    part: unsafe fn(*mut Object) -> Option<P>,
    miss: Miss,
    otherwise: T,
    does: impl FnOnce(P) -> Try<T>,
) -> Try<T> {
    let o = object(g)?;
    match part(o) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            Ok(otherwise)
        }
    }
}

// ---- tables ----

pub(crate) unsafe fn put(l: *mut State, key: &CStr, value: impl Answer) {
    lua().push(l, key.to_bytes());
    value.give(l);
    (lua().rawset)(l, -3);
}

/// A new table with what `fill` puts into it
pub(crate) struct Table<F>(pub F);

impl<F: FnOnce(*mut State)> Answer for Table<F> {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 0);
        self.0(l);
        1
    }
}

/// It is on the stack already.
struct OnTop;

impl Answer for OnTop {
    unsafe fn give(self, _: *mut State) -> c_int {
        1
    }
}

// ---- in the hands ----

unsafe fn play(g: G, motion: Text, mix: bool, state: u32, speed: f32, end: f32) -> Try<f64> {
    let motion = text(motion);
    let hand = in_hands(object(g)?).filter(|hand| hand.has_motion(motion));
    Ok(hand.map_or(0, |hand| hand.play_motion(motion, Play { mix, mix_item: true, state, speed, end })).into())
}

unsafe fn motion_now(g: G) -> Try<impl Answer> {
    let o = object(g)?;
    Ok(Table(move |l: *mut State| unsafe {
        let Some(hand) = held(o) else { return };
        let state = hand.state();
        put(l, c"name", Text(hand.motion().as_ptr()));
        put(l, c"index", f64::from(state.variant));
        put(l, c"stop_at_end", state.stops);
        put(l, c"state", f64::from(state.motion_state));
        put(l, c"speed", state.clock.speed);
        put(l, c"length", state.clock.length);
        put(l, c"current_time", state.clock.now);
    }))
}

unsafe fn aim(g: G) -> Try<impl Answer> {
    let o = object(g)?;
    let aim = seen(o).filter(|o| o.is(Kind::Actor) || o.is(Kind::Stalker)).map(|shooter| holder::aim(shooter));
    if aim.is_none() {
        complain("g_fireParams: CGameObject : object invalid.".into());
    }
    Ok(Table(move |l: *mut State| unsafe {
        if let Some((from, to)) = aim {
            put(l, c"pos", New(from));
            put(l, c"dir", New(to));
        }
    }))
}

// ---- weapons ----

/// Whether a stalker holds it who has his finger on the trigger
unsafe fn is_shot(gun: *mut Object) -> bool {
    let holder = seen(gun).and_then(|gun| gun.parent()).filter(|holder| holder.is(Kind::Stalker));
    holder.and_then(Parts::of).is_some_and(|him| him.fighter.get(Setting::HoldsTrigger) != 0)
}

/// `careful`: not while a stalker shoots with it
unsafe fn unload(g: G, keep: bool, careful: bool, line: &str) -> Nothing {
    let Some(o) = there(g) else {
        complain(line.into());
        return Nothing;
    };
    if let Some(gun) = seen(o).and_then(Mounted::of) {
        gun.empty(keep);
        return Nothing;
    }
    match magazine(o) {
        Some(_) if careful && is_shot(o) => (),
        Some(gun) => gun.empty(keep),
        None => complain(line.into()),
    }
    Nothing
}

/// The player's weapon, if any
unsafe fn reload() {
    let Some(player) = creatures::player() else { return };
    let thing = Owner::of(player).map(|own| Owner::bag(own).in_hands());
    if let Some(gun) = thing.filter(|it| it.is_there()).and_then(|it| Arm::of(it.object())) {
        gun.presses_reload();
    }
}

/// 0 of what launches no rockets
unsafe fn launch_speed(o: *mut Object) -> f32 {
    match seen(o).and_then(|o| o.whole::<Heli>()) {
        Some(heli) => (*heli).rocket_speed(),
        None => gun(o).map_or(0.0, Arm::launch_speed),
    }
}

unsafe fn attach(g: G, addon: Pointer<GameObject>) -> Try<Nothing> {
    with(
        g,
        magazine,
        Miss::Member("CWeaponMagazined", "Weapon_AddonAttach"),
        Nothing,
        |gun| {
            match seen(given(addon)?).filter(|addon| addon.is(Kind::InventoryItem)) {
                Some(addon) => gun.attach(addon),
                None => complain("Weapon_AddonAttach: CWeaponMagazined : trying to attach non-CInventoryItem!".into()),
            }
            Ok(Nothing)
        },
    )
}

/// Whether an upgrade can be put into a thing, or is there
unsafe fn upgrade(g: G, member: &'static str, name: Text, does: impl FnOnce(*mut Item, &CStr) -> bool) -> Try<bool> {
    with(g, item, Miss::Member("CInventoryItem", member), false, |it| Ok(!name.0.is_null() && whole::game().has_section(text(name)) && does(it, text(name))))
}

/// Shows a script the upgrades, until it says that it is enough. It may put in more of them meanwhile, which it is not shown.
unsafe fn each_upgrade(g: G, ask: LuaFunction) -> Nothing {
    let Some(it) = there(g).and_then(|o| item(o)) else { return Nothing };
    let names: Vec<Text> = Item::upgrades(it).iter().map(|name| Text(name.c_text())).collect();
    for name in names {
        if ask.ask::<bool>((name, Pointer(g))) {
            break;
        }
    }
    Nothing
}

// ---- scopes ----

/// A weapon whose scope a script asks for, or it says that it is none.
unsafe fn scoped(g: G, line: &str) -> Option<(*mut Object, Arm)> {
    let it = there(g).and_then(|o| Some((o, gun(o)?)));
    if it.is_none() {
        complain(line.into());
    }
    it
}

unsafe fn picture(l: *mut State, g: G) -> Try<OnTop> {
    (lua().createtable)(l, 0, 0);
    let Some((o, gun)) = scoped(g, "CScriptGameObject : get_scope_ui works only with CWeapon object!") else { return Ok(OnTop) };
    let picture = Some(gun.scope_picture()).filter(|picture| !picture.is_none()).ok_or(NO_SCOPE)?;
    let statics: Vec<Face> = picture.children().to_vec();
    if statics.is_empty() {
        complain(format!("CScriptGameObject : get_scope_ui, no scope texture found for {}!", shown(name_of(o, Name::Section))));
        return Ok(OnTop);
    }
    put(l, c"name", Text(gun.scope_picture_name().as_ptr()));
    put(l, c"uiWindow", window::<Plain>(picture));
    put(
        l,
        c"statics",
        Table(|l: *mut State| unsafe {
            for (at, inner) in statics.into_iter().enumerate() {
                if Picture::is(inner) {
                    (lua().pushnumber)(l, (at + 1) as f64);
                    window::<Picture>(inner).give(l);
                    (lua().rawset)(l, -3);
                } else {
                    let gun = shown(name_of(o, Name::Section));
                    complain(format!("CScriptGameObject : get_scope_ui, can't cast scope texture {at} to CUIStatic for {gun}!"));
                }
            }
        }),
    );
    Ok(OnTop)
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`, after [`people`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_gear(l: *mut State) {

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    let functions = functions! {
        // In the hands
        c"play_hud_motion" => |g, motion: Text, mix: bool, state: u32, speed: f32, end: f32| play(g, motion, mix, state, speed, end);
        c"play_hud_motion_add" => |g, motion: Text, mix: bool, speed: f32, mode: u16|
            object(g).map(|o| added_motions::play(in_hands(o), motion, mix, speed, mode));
        c"clear_add_blends" => |g| object(g).map(|o| added_motions::stop_all(in_hands(o)));
        c"clear_specific_add_blends" => |g, table: Any| object(g).map(|o| added_motions::stop(in_hands(o), table));
        c"load_motion" => |g, alias: Text, of_hands: Text, of_item: Text|
            object(g).map(|o| added_motions::load(in_hands(o), alias, of_hands, of_item));
        c"get_motion_flags" => |g, motion: Text| object(g).map(|o| added_motions::flags(added_motions::model_of(in_hands(o)), motion));
        c"set_motion_flags" => |g, motion: Text, flags: u16, instead: bool|
            object(g).map(|o| added_motions::set_flags(added_motions::model_of(in_hands(o)), motion, flags, instead));
        c"list_motions" => |g| object(g).map(|o| added_motions::list(added_motions::model_of(in_hands(o))));
        c"switch_state" => |g, state: u32| object(g).map(|o| {
            if let Some(hand) = held(o) {
                hand.asks_for(state);
            }
            Nothing
        });
        c"get_state" => |g| object(g).map(|o| f64::from(held(o).map_or(NO_STATE, |hand| hand.state().state)));
        c"get_current_motion" => |g| motion_now(g);
        c"is_pending" => |g| there(g).and_then(|o| held(o)).is_some_and(|hand| hand.state().is_pending());
        c"set_pending" => |g, on: bool| {
            if let Some(hand) = there(g).and_then(|o| held(o)) {
                hand.state().set_pending(on);
            }
            Nothing
        };
        c"g_fireParams" => |g| aim(g);

        // Weapons
        c"unload_magazine" => |g, keep: bool| unload(g, keep, true, "CScriptGameObject::UnloadMagazine non-CWeaponMagazined object !!!");
        c"force_unload_magazine" =>
            |g, keep: bool| unload(g, keep, false, "CScriptGameObject::ForceUnloadMagazine non-CWeaponMagazined object !!!");
        c"reload_weapon" => |g| {
            if there(g).and_then(|o| seen(o)).is_some_and(|o| o.is(Kind::Actor)) {
                reload();
            }
            Nothing
        };
        c"weapon_addon_attach" => |g, addon: Pointer<GameObject>| attach(g, addon);
        c"weapon_addon_detach" => |g, section: Text, spawn: bool|
            with(g, magazine, Miss::Member("CWeaponMagazined", "Weapon_AddonDetach"), Nothing, |gun| {
                gun.detach(text(section), spawn);
                Ok(Nothing)
            });
        c"get_launch_speed" => |g| object(g).map(|o| launch_speed(o));

        // Upgrades
        c"install_upgrade" => |g, name: Text| upgrade(g, "InstallUpgrade", name, |it, name| upgrades::current().is_some_and(|all| all.install(it.cast(), name, false)));
        c"has_upgrade" => |g, name: Text| upgrade(g, "HasUpgrade", name, |it, name| Item::has_upgrade(it, name));
        c"iterate_installed_upgrades" => |g, ask: LuaFunction| each_upgrade(g, ask);

        // Scopes
        c"get_scope_ui" => |g| With(move |l| picture(l, g));
        c"set_scope_ui" => |g, name: Text| {
            if let Some((_, gun)) = scoped(g, "CScriptGameObject : set_scope_ui works only with CWeapon object!") {
                gun.set_scope_picture(text(name));
            }
            Nothing
        };
        c"reset_scope_ui" => |g| {
            if let Some((_, gun)) = scoped(g, "CScriptGameObject : reset_scope_ui works only with CWeapon object!") {
                gun.drop_scope_picture();
            }
            Nothing
        };
    };
    offer::<GameObject>(l, functions);
}
