//! What scripts have to do with the player and those he talks and trades with: news and quests, talk and what traders buy and sell, where
//! he stands and looks and what he rides, night vision, the device in his other hand, and what a script attaches to an object.
//!
//! What a trader pays, quests and most of what the player is lie in Rust. Windows of the interface, cameras and bodies are the engine's.

use crate::stalkers::parts::Parts;
use super::bind::offer::{free, known, offer, offer_to_all, overload, Adopted, Choice, LuaFunction, New, Nothing, Pointer, Text};
use super::configs::Config;
use super::lua::State;
use super::objects::{form, object, part, there, Kind};
use super::owners::{complain, given, Miss, Object as ScriptObject, Try, G};
use super::listeners::xr_rs_object_is_used;
use super::records::GameObject;
use crate::attached::{family, life, owner::{self, of as attachments}};
use crate::items::device::{HandDevice, Wanted};
use crate::conversations::{xr_rs_speaker_as_usual, xr_rs_speaker_set_begins, Talker};
use crate::creatures::trader::{self, Trader};
use crate::engine_device::data;
use crate::conversations::talks_of;
use crate::items::prices_ffi::{xr_rs_trader_read, xr_rs_trader_supply, xr_rs_traders_all};
use crate::object::{Kind as Is, Object};
use crate::physics::mover::Mover;
use crate::engine_core::configs::config_of;
use crate::player::Player;
use crate::ragdoll::support;
use crate::view_effects::ffi::xr_rs_view_sway_factor;
use crate::items::owner::Owner;
use crate::items::prices::TraderKept;
use crate::math::{Matrix, Vec3};
use crate::player_news::{self, News};
use crate::interface::page::said;
use crate::interface::player_menu::Mode;
use crate::interface::{game_windows, talk_page};
use crate::quests::{self, Quest};
use core::ffi::CStr;
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `script_attachment`
pub struct Attachment([u8; 0]);
known!(Attachment = "script_attachment@");

/// `XrRsTraderList`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Goods {
    Bought,
    Sold,
    Shown,
}

/// Which window opens for two, `XrRsScriptWindow`
#[repr(u32)]
#[derive(Clone, Copy)]
enum Window {
    Trade,
    Upgrade,
    /// Things of somebody, or in a box
    Search,
}

/// What a trader is told to play, `XrRsScriptAct`
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum Act {
    Animation,
    HeadAnimation,
    /// With an animation of the head
    Sound,
    StartSound,
    StopSound,
}

/// `inventory_space.h`: the slot of what is in the other hand
const DETECTOR_SLOT: u16 = 9;

/// `ETaskState::eTaskStateDummy`
/// `INV_STATE_BLOCK_ALL`
const ALL_SLOTS: u16 = u16::MAX;
const NO_QUEST: u32 = u16::MAX as u32;

unsafe fn attach(to: *mut crate::attached::host::Object, name: Text, model: Text) -> *mut Attachment {
    let it = life::new(name, model);
    family::set_parent_object(it, to);
    it.cast()
}

const NO_PLAYER: &str = "there is no player";
const NO_QUEST_GIVEN: &str = "there is no quest";
const NO_TALK: &str = "nobody can talk with this";
const NO_CONFIG: &str = "a config is missing";
const NO_SECTION: &str = "the config has no such section";
const NO_TEXT: Text = Text(null());

unsafe fn the_player() -> Try<Player> {
    Player::current().ok_or(NO_PLAYER)
}

/// The same thing as the rest of Rust knows it
unsafe fn thing(o: *mut ScriptObject) -> Object {
    Object::new(o.cast()).expect("a script means an object that is there")
}
/// The player, if it is they
unsafe fn player_of(o: *mut ScriptObject) -> Option<Player> {
    Player::of(thing(o))
}

/// Does something with the player, or says that it is somebody else.
unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Player) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match player_of(o) {
        Some(player) => does(player),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

/// The same for functions that also answer for what is gone
unsafe fn quietly<T>(g: G, line: &str, otherwise: T, does: impl FnOnce(Player) -> T) -> T {
    match there(g).and_then(|o| player_of(o)) {
        Some(player) => does(player),
        None => {
            complain(line.into());
            otherwise
        }
    }
}

/// How well he is seen
unsafe fn seen(player: Player) -> f32 {
    player.update().visible((*data()).time.delta)
}

unsafe fn looked_at(player: Player, counts: impl FnOnce(&Object) -> bool) -> *mut GameObject {
    player.looks_at().filter(counts).map_or(null_mut(), |it| it.for_scripts().0)
}
unsafe fn sways(player: Player, factor: f32) {
    const AIMING: i32 = 5;
    if let Some(sway) = player.effects().camera(AIMING) {
        xr_rs_view_sway_factor(sway.does(), factor);
    }
}

const fn of_player(member: &'static str) -> Miss {
    Miss::Member("CActor", member)
}

unsafe fn news(caption: Text, text: Text, icon: Text, delay: i32, time: i32, kind: i32) -> Try<Nothing> {
    let player = the_player()?;
    let [caption, text, picture] = [caption, text, icon].map(|text| CString::new(text.bytes()).expect("a text of Lua"));
    let mut news = News::new(kind as u32, caption, text, picture);
    if time != 0 {
        news.show_time = time;
    }
    if delay == 0 {
        player_news::add(news);
    } else {
        player_news::add_later(player.update(), news, delay);
    }
    Ok(Nothing)
}

unsafe fn message(caption: Text, text: Text, icon: Text, form: Text) -> Nothing {
    let form = if form.0.is_null() { c"iconed_answer_item" } else { said(form.0) };
    talk_page::answer_with_picture(said(caption.0), said(text.0), said(icon.0), form);
    Nothing
}

unsafe fn quest(quest: *mut Quest) -> Try<*mut Quest> {
    if quest.is_null() { Err(NO_QUEST_GIVEN) } else { Ok(quest) }
}

unsafe fn talk(g: G, whom: Pointer<GameObject>, _disable_break: bool) -> Try<Nothing> {
    match there(g).and_then(|o| player_of(o)) {
        None => complain("RunTalkDialog applicable only for actor".into()),
        Some(player) => {
            let whom = Object::new(given(whom)?.cast()).filter(|whom| whom.is(Is::InventoryOwner)).ok_or(NO_TALK)?;
            player.talks_to(whom);
        }
    }
    Ok(Nothing)
}

unsafe fn turn_to(g: G, window: Window) -> Nothing {
    if there(g).and_then(|o| player_of(o)).is_some() {
        talk_page::turn_to(matches!(window, Window::Trade));
    }
    Nothing
}

/// False without the interface of the game. `with`: null for nobody
unsafe fn open_for(window: Window, player: *mut ScriptObject, with: *mut ScriptObject) -> bool {
    let Some(windows) = game_windows::now() else { return false };
    if !with.is_null() {
        let [owner, chest] = [Kind::InventoryOwner, Kind::InventoryBox].map(|kind| part(with, kind).unwrap_or(null_mut()));
        let player = part(player, Kind::InventoryOwner).unwrap_or(null_mut());
        match window {
            Window::Trade => windows.start_with(Mode::Trade, player, owner, null_mut()),
            Window::Upgrade => windows.start_with(Mode::Upgrade, player, owner, null_mut()),
            Window::Search => windows.start_with(Mode::Search, player, if chest.is_null() { owner } else { null_mut() }, chest),
        }
    }
    true
}

/// The player trades with somebody, or has him improve things.
unsafe fn open(g: G, player: Pointer<GameObject>, window: Window) -> Try<Nothing> {
    let player = given(player)?;
    if part(player, Kind::Actor).is_some() {
        if let Some(o) = there(g).filter(|&o| part(o, Kind::InventoryOwner).is_some()) {
            open_for(window, player, o);
        }
    }
    Ok(Nothing)
}

/// As if somebody used it. The player then looks into it, and that is all that counts.
unsafe fn use_it(g: G, who: Pointer<GameObject>) -> Try<bool> {
    let (o, who) = (object(g)?, given(who)?);
    let is_used = part(o, Kind::Restrictor).is_none() && xr_rs_object_is_used(thing(o), thing(who));
    if part(who, Kind::Actor).is_none() {
        return Ok(is_used);
    }
    let has_things = part(o, Kind::InventoryBox).is_some() || part(o, Kind::InventoryOwner).is_some();
    // Without something to look into this only asks whether there is an interface.
    let is_open = open_for(Window::Search, who, if has_things { o } else { null_mut() });
    Ok(if is_open { has_things } else { is_used })
}

/// What somebody else than the player can talk about
unsafe fn speaker<'a>(g: G) -> Option<&'a Talker> {
    let who = there(g).filter(|&o| part(o, Kind::InventoryOwner).is_some() && player_of(o).is_none())?;
    talks_of(thing(who)).map(|talks| &***talks)
}

unsafe fn talks_with(g: G) -> Pointer<GameObject> {
    let Some(owner) = there(g).and_then(|o| Owner::of(thing(o))) else {
        complain("CScriptGameObject : get_talking_npc works only with CInventoryOwner!".into());
        return Pointer(null_mut());
    };
    Pointer(Owner::partner(owner).map_or(null_mut(), |whom| whom.for_scripts().0))
}

/// What somebody buys and sells. Null: that one does not trade.
pub(crate) unsafe fn trader_of(who: Object) -> *mut TraderKept {
    Owner::of(who).map_or(null_mut(), |owner| (*owner).trader())
}

unsafe fn trader(g: G, member: &'static str, does: impl FnOnce(&mut TraderKept) -> Try<()>) -> Try<Nothing> {
    let o = object(g)?;
    match trader_of(thing(o)).as_mut() {
        Some(trader) => does(trader)?,
        None => Miss::Member("CInventoryOwner", member).tell(o),
    }
    Ok(Nothing)
}

unsafe fn read_goods(g: G, member: &'static str, which: Goods, config: Pointer<Config>, section: Text) -> Try<Nothing> {
    trader(g, member, |trader| read(trader, which, config, section).map(drop))
}

unsafe fn read(trader: *mut TraderKept, which: Goods, config: Pointer<Config>, section: Text) -> Try<Nothing> {
    if config.0.is_null() {
        Err(NO_CONFIG)
    } else if xr_rs_trader_read(&mut *trader, which as u32, &*config_of(config.0.cast()), section.0) {
        Ok(Nothing)
    } else {
        Err(NO_SECTION)
    }
}

/// What counts where a trader does not say otherwise
unsafe fn all_traders() -> *mut TraderKept {
    xr_rs_traders_all(&crate::whole::config())
}

unsafe fn usual_price_of_all(which: Goods, friend: f32, enemy: f32) -> Nothing {
    (*all_traders()).set_usual(which as usize, [friend, enemy]);
    Nothing
}

/// What it asks for things that its lists do not have
unsafe fn usual_price(g: G, member: &'static str, which: Goods, friend: f32, enemy: f32) -> Try<Nothing> {
    trader(g, member, |trader| {
        trader.set_usual(which as usize, [friend, enemy]);
        Ok(())
    })
}

unsafe fn act(g: G, member: &str, what: Act, name: Text, head: Text) -> Nothing {
    match there(g).and_then(|o| thing(o).whole::<Trader>()) {
        Some(trader) => trader::act(trader.cast(), what as u32, name.0, head.0),
        None => complain(format!("{member}: Cannot cast sctipt game object to trader!")),
    }
    Nothing
}

/// Tells a trader to speak, as scripts do. False: this one is none.
pub(crate) unsafe fn tell_trader(who: Object, what: Act, line: &CStr) -> bool {
    let Some(trader) = who.whole::<Trader>() else { return false };
    trader::act(trader.cast(), what as u32, line.as_ptr(), null());
    true
}

fn not_the_player(member: &str) -> String {
    format!("ScriptGameObject : attempt to call {member} method for non-actor object")
}

unsafe fn turn(g: G, heading: f32, pitch: f32, bank: f32) -> Nothing {
    quietly(g, &not_the_player("SetActorDirection"), Nothing, |player| {
        player.camera().is_set(heading, pitch, bank);
        Nothing
    })
}

unsafe fn stand_at(g: G, place: Vec3, only_there: bool, keeps_speed: bool) -> Nothing {
    let Some((o, player)) = there(g).and_then(|o| player_of(o).map(|player| (o, player))) else {
        complain(not_the_player("SetActorPosition"));
        return Nothing;
    };
    let to = Matrix { c: place, ..*form(o) };
    if only_there {
        *form(o) = to;
        let mover = player.mover();
        if Mover::is_there(mover) {
            Mover::put(mover, place);
            if !keeps_speed {
                Mover::set_speed(mover, Vec3::ZERO);
            }
        }
    } else {
        player.is_put_as(&to);
    }
    Nothing
}

unsafe fn walker(g: G, member: &str) -> Option<*mut Mover> {
    let walks = |&o: &*mut ScriptObject| part(o, Kind::Stalker).is_some() || player_of(o).is_some();
    let walker = there(g).filter(walks).map(|o| (*support::of(thing(o))).mover);
    if walker.is_none() {
        complain(format!("ScriptGameObject : attempt to call {member} method for non-stalker object"));
    }
    walker
}

/// The player or a stalker gets on something, or off (None). `on` can be ridden.
unsafe fn mounts(who: *mut ScriptObject, on: Option<*mut ScriptObject>, by_force: bool) {
    if let Some(player) = player_of(who) {
        match on {
            Some(on) => drop(player.boards(thing(on), by_force)),
            None => player.gets_out(by_force),
        }
    } else if part(who, Kind::Stalker).is_some() {
        if let Some(him) = Parts::of(thing(who)) {
            him.uses_gun(on.map(|on| thing(on)));
        }
    }
}
unsafe fn ride(g: G, what: Pointer<GameObject>, by_force: bool) -> Try<Nothing> {
    let Some(o) = there(g) else { return Ok(Nothing) };
    if part(o, Kind::Actor).or(part(o, Kind::Stalker)).is_some() {
        let what = given(what)?;
        if part(what, Kind::Holder).is_some() {
            mounts(o, Some(what), by_force);
        } else {
            complain("AttachVehicle: CGameObject : cannot be cast to CHolderCustom!".into());
        }
    }
    Ok(Nothing)
}
unsafe fn ridden(g: G) -> Option<Object> {
    let o = there(g)?;
    match player_of(o) {
        Some(player) => player.vehicle(),
        None => part(o, Kind::Stalker).and_then(|_| Object::new((*Parts::of(thing(o))?.vehicle).cast_mut())),
    }
}

/// Does something with the device that somebody has for his other hand.
unsafe fn device<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(HandDevice) -> T) -> Try<T> {
    let o = object(g)?;
    let Some(owner) = Object::new(o.cast()).and_then(|who| Owner::of(who)) else {
        Miss::Member("CInventoryOwner", member).tell(o);
        return Ok(otherwise);
    };
    let thing = Owner::bag(owner).in_slot(DETECTOR_SLOT);
    let device = if thing.is_there() { HandDevice::of(thing.object()) } else { None };
    Ok(device.map_or(otherwise, does))
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`.
#[no_mangle]
#[allow(unused_unsafe)] // some functions do nothing
pub unsafe extern "C" fn xr_rs_scripts_offer_player(l: *mut State) {
    use Miss::Quiet;

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Does something, and answers nothing.
    macro_rules! done {
        ($does:expr) => {{
            $does;
            Nothing
        }};
    }
    let functions = functions! {
        // News and quests. It does not matter of whom a script asks this.
        c"give_game_news" => |_g, caption: Text, text: Text, icon: Text, delay: i32, time: i32| news(caption, text, icon, delay, time, 0),
            |_g, caption: Text, text: Text, icon: Text, delay: i32, time: i32, kind: i32| news(caption, text, icon, delay, time, kind);
        // The first of them has done nothing for long.
        c"give_talk_message" => |_g, _text: Text, _icon: Text, _form: Text| Nothing;
        c"give_talk_message2" => |_g, caption: Text, text: Text, icon: Text, form: Text| message(caption, text, icon, form);
        c"get_task_state" => |_g, id: Text| f64::from(quests::find(said(id.0), true).map_or(NO_QUEST, |quest| (*quest).state.get()));
        c"set_task_state" => |_g, state: Choice, id: Text| done!(quests::change_state_of(said(id.0), state.0 as u32));
        c"give_task" => |_g, task: Adopted<Quest>, time: u32, _checks: bool, timer: u32|
            quest(task.0).map(|task| done!(quests::give(task, time, timer)));
        c"set_active_task" => |_g, task: Pointer<Quest>| quest(task.0).map(|task| done!(quests::activate(task)));
        c"is_active_task" => |_g, task: Pointer<Quest>| quests::active().unwrap_or(null()) == task.0.cast_const();
        c"get_task" => |_g, id: Text, only_running: bool| Pointer(quests::find(said(id.0), only_running).unwrap_or(null()).cast_mut());

        // Talk
        c"run_talk_dialog" => |g, whom: Pointer<GameObject>, disable_break: bool| talk(g, whom, disable_break);
        c"switch_to_trade" => |g| turn_to(g, Window::Trade);
        c"switch_to_upgrade" => |g| turn_to(g, Window::Upgrade);
        c"start_trade" => |g, player: Pointer<GameObject>| open(g, player, Window::Trade);
        c"start_upgrade" => |g, player: Pointer<GameObject>| open(g, player, Window::Upgrade);
        c"use" => |g, who: Pointer<GameObject>| use_it(g, who);
        c"get_talking_npc" => |g| talks_with(g);
        c"set_start_dialog" => |g, dialog: Text| done!(speaker(g).into_iter().for_each(|it| xr_rs_speaker_set_begins(it, dialog.0)));
        c"restore_default_start_dialog" => |g| done!(speaker(g).into_iter().for_each(|it| xr_rs_speaker_as_usual(it)));
        // It never told.
        c"get_start_dialog" => |_g| Nothing;
        // It has done nothing for long.
        c"switch_to_talk" => |_g| Nothing;

        // Trade
        c"buy_condition" => |g, config: Pointer<Config>, section: Text| read_goods(g, "buy_condition", Goods::Bought, config, section),
            |g, friend: f32, enemy: f32| usual_price(g, "buy_condition", Goods::Bought, friend, enemy);
        c"sell_condition" => |g, config: Pointer<Config>, section: Text| read_goods(g, "sell_condition", Goods::Sold, config, section),
            |g, friend: f32, enemy: f32| usual_price(g, "sell_condition", Goods::Sold, friend, enemy);
        c"show_condition" => |g, config: Pointer<Config>, section: Text| read_goods(g, "show_condition", Goods::Shown, config, section);
        c"buy_supplies" => |g, config: Pointer<Config>, section: Text| trader(g, "buy_supplies", |_| {
            if config.0.is_null() {
                return Err(NO_CONFIG);
            }
            xr_rs_trader_supply(thing(object(g)?), &*config_of(config.0.cast()), section.0);
            Ok(())
        });
        c"buy_item_condition_factor" => |g, least: f32| trader(g, "buy_item_condition_factor", |it| Ok(it.trader.least_condition = least));
        c"buy_item_exponent" => |g, to: f32| trader(g, "buy_item_exponent", |it| Ok(it.trader.buy_exponent = to));
        c"sell_item_exponent" => |g, to: f32| trader(g, "sell_item_exponent", |it| Ok(it.trader.sell_exponent = to));
        c"set_trader_global_anim" => |g, name: Text| act(g, "set_trader_global_anim", Act::Animation, name, NO_TEXT);
        c"set_trader_head_anim" => |g, name: Text| act(g, "set_trader_head_anim", Act::HeadAnimation, name, NO_TEXT);
        c"set_trader_sound" => |g, name: Text, head: Text| act(g, "set_trader_sound", Act::Sound, name, head);
        c"external_sound_start" => |g, name: Text| act(g, "external_sound_start", Act::StartSound, name, NO_TEXT);
        c"external_sound_stop" => |g| act(g, "external_sound_stop", Act::StopSound, NO_TEXT, NO_TEXT);

        // What the player may do, whoever is asked
        c"hide_weapon" => |_g| the_player().map(|it| done!(it.hides_weapons(ALL_SLOTS, true)));
        c"restore_weapon" => |_g| the_player().map(|it| done!(it.hides_weapons(ALL_SLOTS, false)));
        c"allow_sprint" => |_g, on: bool| the_player().map(|it| done!(it.cannot_run(!on)));
        c"actor_look_at_point" => |_g, place: Vec3| the_player().map(|it| done!(it.eye().stares(Some(place))));
        c"actor_stop_look_at_point" => |_g| the_player().map(|it| done!(it.eye().stares(None)));

        // Where he stands and looks
        c"set_actor_position" => |g, place: Vec3, only_there: bool, keeps_speed: bool| stand_at(g, place, only_there, keeps_speed);
        c"set_actor_direction" => |g, heading: f32| turn(g, heading, 0.0, 0.0),
            |g, heading: f32, pitch: f32| turn(g, heading, pitch, 0.0),
            |g, heading: f32, pitch: f32, bank: f32| turn(g, heading, pitch, bank),
            |g, to: Vec3| turn(g, to.x, to.y, to.z);
        c"get_actor_direction" => |g| {
            let mut angles = Vec3::ZERO;
            quietly(g, &not_the_player("GetActorDirection"), (), |player| {
                let eyes = player.camera().numbers();
                angles = Vec3::new(eyes.yaw, eyes.pitch, eyes.roll);
            });
            New(angles)
        };
        c"get_movement_speed" => |g| {
            let mut speed = Vec3::ZERO;
            if let Some(walker) = walker(g, "GetMovementSpeed") {
                speed = (*walker).velocity();
            }
            New(speed)
        };
        c"set_movement_speed" => |g, speed: Vec3| {
            if let Some(walker) = walker(g, "SetMovementSpeed") {
                Mover::set_speed(walker, speed);
            }
            Nothing
        };
        c"set_actor_box_y_offset" => |g, which: u32, up: f32|
            with(g, of_player("SetActorCamBoxYOffset"), Nothing, |it| done!(it.moves_box(which, up)));
        c"attach_vehicle" => |g, what: Pointer<GameObject>, by_force: bool| ride(g, what, by_force);
        c"detach_vehicle" => |g, by_force: bool| {
            if let Some(o) = there(g).filter(|&o| part(o, Kind::Actor).or(part(o, Kind::Stalker)).is_some()) {
                mounts(o, None, by_force);
            }
            Nothing
        };
        c"get_attached_vehicle" => |g| Pointer(ridden(g).map_or(null_mut(), |it| it.for_scripts().0));

        // What he sees, and how he is seen
        c"get_actor_visibility" => |g| quietly(g, VISIBILITY, 0.0, |it| seen(it));
        c"get_actor_ui_luminosity" => |g| quietly(g, VISIBILITY, 0.0, |it| seen(it));
        c"get_actor_object_looking_at" => |g|
            with(g, of_player("GetActorObjectLookingAt"), null_mut(), |it| looked_at(it, |_| true)).map(Pointer);
        c"get_actor_person_looking_at" => |g|
            with(g, of_player("GetActorPersonLookingAt"), null_mut(), |it| looked_at(it, |o| o.is(Is::InventoryOwner))).map(Pointer);
        c"get_actor_default_action_for_object" => |g|
            with(g, of_player("GetActorDefaultActionForObject"), NO_TEXT, |it| Text(it.update().prompt().map_or(null(), CStr::as_ptr)));
        c"disable_hit_marks" => |g, on: bool|
                quietly(g, &not_the_player("DisableHitMarks"), Nothing, |it| done!(it.update().no_hit_marks = on)),
            |g| quietly(g, &not_the_player("DisableHitMarks"), false, |it| it.update().no_hit_marks);
        c"set_zoom_inertion_factor" => |g, factor: f32| with(g, Quiet, Nothing, |it| done!(sways(it, clamped(factor, 0.0, 2.0))));
        c"night_vision_allowed" => |g, on: bool|
            with(g, of_player("night_vision_allowed"), Nothing, |it| done!(it.update().night_vision_allowed = on));
        c"enable_night_vision" => |g, on: bool|
            with(g, of_player("enable_night_vision"), Nothing, |it| done!(it.night_vision(on, true, true)));
        c"night_vision_enabled" => |g| with(g, of_player("night_vision_enabled"), false, |it| it.update().night_vision);

        // The device in the other hand
        c"active_detector" => |g| device(g, "active_detector", null_mut(), |it|
            if it.is_hidden() { null_mut() } else { it.object().for_scripts().0 }).map(Pointer);
        c"hide_detector" => |g, fast: bool| device(g, "hide_device", Nothing, |it| {
            it.toggle(fast, Wanted::Away);
            Nothing
        });
        c"show_detector" => |g, fast: bool| device(g, "show_device", Nothing, |it| {
            it.toggle(fast, Wanted::Out);
            Nothing
        });
        c"force_hide_detector" => |g| device(g, "force_hide_device", Nothing, |it| done!(it.let_go()));

        // What scripts attach to it
        c"add_attachment" => |g, name: Text, model: Text| object(g).map(|o| Pointer(attach(o.cast(), name, model)));
        c"get_attachment" => |g, name: Text| object(g).map(|o| Pointer(owner::named(attachments(o.cast()), name).cast::<Attachment>()));
        c"remove_attachment" => |g, name: Text| object(g).map(|o| done!(owner::remove_named(o.cast(), name))),
            |g, it: Pointer<Attachment>| object(g).map(|o| done!(owner::remove_this(o.cast(), it.0.cast())));
        c"iterate_attachments" => |g, asks: LuaFunction| object(g).map(|o| done!(owner::ask_script(attachments(o.cast()), asks.l, asks.at)));
    };
    offer::<GameObject>(l, functions);
    type Ini = Pointer<Config>;
    // The same for all traders
    let functions = unsafe {
        [
            (c"buy_condition", free(|config: Ini, section: Text| read(all_traders(), Goods::Bought, config, section))),
            (c"buy_condition", free(|friend: f32, enemy: f32| usual_price_of_all(Goods::Bought, friend, enemy))),
            (c"sell_condition", free(|config: Ini, section: Text| read(all_traders(), Goods::Sold, config, section))),
            (c"sell_condition", free(|friend: f32, enemy: f32| usual_price_of_all(Goods::Sold, friend, enemy))),
            (c"show_condition", free(|config: Ini, section: Text| read(all_traders(), Goods::Shown, config, section))),
        ]
    };
    offer_to_all(l, &functions);
}

const VISIBILITY: &str = "CScriptGameObject::GetActorVisibility, object is not actor";

/// `clampr`: what is no number stays so.
fn clamped(x: f32, least: f32, most: f32) -> f32 {
    if x < least {
        least
    } else if x > most {
        most
    } else {
        x
    }
}
