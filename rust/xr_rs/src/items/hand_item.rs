//! What a thing that can be in the hands is and does there, whatever kind of thing it is: its states and what comes with them, its motions
//! with their marks, its sounds, the screen that a script gives it, and whether it is drawn there or in the world. From `CHudItem` in
//! `HudItem.cpp`. C++ only has its address: `src/xrGame/HudItem.h`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::holdable::heard;
use crate::graphics::hands as models;
use crate::graphics::skeleton::body::Body;
use crate::attached::owner;
use crate::graphics::settings::psDeviceFlags2;
use crate::engine_settings::flags::rsDBGDrawVisBoxes;
use crate::math::{color, Matrix};
use crate::debug_shapes::xr_rs_debug_shapes_box;
use super::boxes;
use super::bag::Carried;
use super::hand_calls::{At, Hand};
use super::held_item::HeldItem;
use super::hud_item::{Motion, Pick};
use super::in_hands::InHands;
use super::motions::{self, Act, Holding};
use super::on_screen::Hands;
use crate::engine_device::data;
use crate::game_server::events::ev;
use crate::game_settings::g_end_modif;
use crate::game_sound::calls::{Ini, Who};
use crate::game_sound::ffi::{xr_rs_hand_sounds_has, xr_rs_hand_sounds_play, xr_rs_hand_sounds_stop_all, Heard};
use crate::game_sound::weapon::Sounds;
use crate::gear::throws;
use crate::graphics::animation::store::Definition;
use crate::graphics::models_of_hands;
use crate::graphics::picture_list::xr_rs_pictures_world;
use crate::interface::native::face::{xr_rs_window_draw, xr_rs_window_update};
use crate::interface::window_tree;
use crate::math::Vec3;
use crate::gear::wearer::Wearer;
use crate::attached::host::{Face};
use crate::object::{Kind, Object};
use crate::player_hud::NO_PART;
use crate::scripts::{ask, windows};
use crate::scripts::bind::offer::{Answer, Pointer, Text};
use crate::scripts::listeners::Event;
use crate::scripts::lua::{lua, State as Lua, NIL, TABLE};
use crate::weather_config::Section;
use crate::whole;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `CHUDState::EHudStates` that all of them have
mod state {
    pub const IDLE: u32 = 0;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const BORE: u32 = 4;
}

/// `CHudItem`
pub struct HandItem {
    pub state: InHands,
    /// Its model in the hands, null until it is asked for
    held: *mut HeldItem,
    /// Of the motion that it plays, null for none
    motion: *const Definition,
    /// None for a scope, which hangs on a weapon and is nothing in the world
    pub object: Option<Object>,
    /// `m_instance_holder_hud`: the attachment that is drawn in its place
    pub shown_by: *mut Face,
    /// They lie for themselves: whoever plays them may ask for the rest of the item.
    pub sounds: *mut Sounds,
    pub pick: Pick,
    /// Somebody hears when the bones of its model have moved.
    watched: bool,
    own: Own,
}

const _: () = assert!(state::HIDDEN == super::holdable::HIDDEN && state::IDLE == super::holdable::IDLE);

/// What C++ does not see
#[derive(Default)]
struct Own {
    /// `hud_sect`
    section: CString,
    /// `m_current_motion`
    motion: CString,
    /// The function that makes its screen, and the bone that this is on
    screen: Option<(CString, CString)>,
    window: Option<window_tree::Face>,
}

/// How [`Hand::play_motion`] plays
pub struct Play {
    pub mix: bool,
    pub mix_item: bool,
    pub state: u32,
    pub speed: f32,
    pub end: f32,
}

/// `_G.CHudItem__PlayHUDMotion` gets it, and may change all of it.
struct Asked<'a>(&'a CStr, &'a Play);

impl Answer for Asked<'_> {
    unsafe fn give(self, l: *mut Lua) -> c_int {
        let (lua, Asked(name, how)) = (lua(), self);
        (lua.createtable)(l, 0, 6);
        (lua.pushstring)(l, c"anm_name".as_ptr());
        (lua.pushstring)(l, name.as_ptr());
        (lua.rawset)(l, -3);
        for (key, on) in [(c"anm_mixin", how.mix), (c"anm_mixin2", how.mix_item)] {
            (lua.pushstring)(l, key.as_ptr());
            (lua.pushboolean)(l, on.into());
            (lua.rawset)(l, -3);
        }
        for (key, number) in [(c"anm_state", how.state.into()), (c"anm_speed", how.speed.into()), (c"anm_end", f64::from(how.end))] {
            (lua.pushstring)(l, key.as_ptr());
            (lua.pushnumber)(l, number);
            (lua.rawset)(l, -3);
        }
        1
    }
}

/// What the script made of it. What it left out stays.
unsafe fn answered(l: *mut Lua, name: &mut CString, how: &mut Play) {
    let lua = lua();
    if (lua.kind)(l, -1) != TABLE {
        return;
    }
    let field = |key: &CStr, read: &mut dyn FnMut()| {
        (lua.pushstring)(l, key.as_ptr());
        (lua.gettable)(l, -2);
        if (lua.kind)(l, -1) != NIL {
            read();
        }
        lua.pop(l, 1);
    };
    field(c"anm_name", &mut || {
        let text = (lua.tolstring)(l, -1, null_mut());
        if !text.is_null() {
            *name = CStr::from_ptr(text).to_owned();
        }
    });
    field(c"anm_mixin", &mut || how.mix = (lua.toboolean)(l, -1) != 0);
    field(c"anm_mixin2", &mut || how.mix_item = (lua.toboolean)(l, -1) != 0);
    field(c"anm_state", &mut || how.state = (lua.tonumber)(l, -1) as u32);
    field(c"anm_speed", &mut || how.speed = (lua.tonumber)(l, -1) as f32);
    field(c"anm_end", &mut || how.end = (lua.tonumber)(l, -1) as f32);
}

unsafe fn for_scripts(object: Option<Object>) -> Option<Pointer<crate::scripts::records::GameObject>> {
    object.map(|object| object.for_scripts())
}

fn time_now() -> u32 {
    // SAFETY: the engine has it for good.
    unsafe { (*data()).time.global_ms }
}

// SAFETY of all of these: the item is there, and only the main thread works on it. Whatever is asked of the game, of scripts or of the
// hands can come back to the item, so nothing of it is borrowed meanwhile.
impl Hand {
    pub fn it<'a>(self) -> &'a mut HandItem {
        unsafe { &mut *self.item().cast() }
    }

    /// None: nobody can have it in the hands.
    pub fn of(object: Object) -> Option<Hand> {
        object.held().map(|held| held.hand)
    }

    pub fn state<'a>(self) -> &'a mut InHands {
        &mut self.it().state
    }

    pub(crate) fn object(self) -> Option<Object> {
        self.it().object
    }

    fn owner(self) -> Option<Object> {
        self.object()?.parent()
    }

    /// `ParentIsActor`
    pub fn is_players(self) -> bool {
        self.owner().is_some_and(|owner| owner.is(Kind::Actor))
    }

    /// `HudSection`
    pub fn section(self) -> CString {
        self.it().own.section.clone()
    }

    // ---- in the hands ----

    /// `IsAttachedToHUD`
    pub fn is_on_screen(self) -> bool {
        Hands::now().is_some_and(|hands| hands.place_of(self.item()).is_some())
    }

    /// `GetHUDmode`: the player sees it in the hands.
    pub fn is_in_view(self) -> bool {
        self.is_players() && Hands::now().is_some_and(|hands| hands.game().is_first_person() && hands.place_of(self.item()).is_some())
    }

    /// `HudItemData`: null while there are no hands at all
    pub fn on_screen(self) -> *mut HeldItem {
        if self.it().held.is_null() {
            if let Some(hands) = Hands::now() {
                let section = self.section();
                models_of_hands::begin(&section);
                let held = HeldItem::make(hands, self.item(), &raw mut self.it().state, &section);
                self.it().held = Box::into_raw(held);
            }
        }
        self.it().held
    }

    pub(crate) unsafe fn follows(self, on: bool) {
        let Some(held) = self.on_screen().as_ref().filter(|held| !held.model.is_null()) else { return };
        if core::mem::replace(&mut self.it().watched, on) != on {
            let model = held.bones.cast();
            if on { models::watch(model, bones_moved, self.item()) } else { models::watch_none(model) }
        }
    }

    /// What it has in the hands, if it is there
    pub(crate) fn shown(self) -> *mut HeldItem {
        if self.is_on_screen() { self.on_screen() } else { null_mut() }
    }

    /// Who hears from now on that the bones of its model have moved, or nobody
    pub(crate) unsafe fn has_room(self, call: Option<crate::graphics::hands::Calculated>) {
        let it = self.it();
        let Some(held) = self.on_screen().as_ref().filter(|held| !held.bones.is_null()) else { return };
        if it.watched == call.is_some() {
            return;
        }
        it.watched = call.is_some();
        let bones = held.bones.cast();
        match call {
            Some(call) => crate::graphics::hands::watch(bones, call, self.item().cast()),
            None => crate::graphics::hands::watch_no_more(bones),
        }
    }

    /// `DeleteHudItemData`
    pub fn drop_on_screen(self) {
        let held = core::mem::replace(&mut self.it().held, null_mut());
        if held.is_null() {
            return;
        }
        let by = self.it().shown_by;
        if !by.is_null() {
            unsafe { crate::attached::show::stop_standing(by) };
        }
        drop(unsafe { Box::from_raw(held) });
    }

    /// `net_Relcase`
    pub fn forget(self, object: *mut c_void) {
        let found = self.it().pick.found();
        if found.object.cast() == object {
            found.object = null_mut();
        }
    }

    // ---- its states ----

    /// `SetState`: without a word
    fn set_state(self, to: u32) {
        let now = time_now();
        let state = self.state();
        (state.state, state.since, state.step_since) = (to, now, now);
    }

    fn send_state(self, object: Object, to: u32) {
        if !object.goes() {
            unsafe { object.send_event(ev::WPN_STATE_CHANGE, |p| p.w_u8(to as u8).expect("room for a state")) };
        }
    }

    /// `SendHiddenItem`, if its kind has no other one
    pub(super) fn sends_hiding(self) {
        if let Some(object) = self.object() {
            self.send_state(object, state::HIDING);
        }
    }

    /// `OnH_B_Independent`, before it follows whoever had it for the last time
    pub(super) fn is_dropped(self) {
        self.is_quiet();
        self.state().wall = 0.0;
    }

    /// `OnH_A_Independent`
    pub(super) fn is_loose(self) {
        self.let_go();
        self.stop();
    }

    /// `Load`
    pub(super) unsafe fn read(self, section: &CStr) {
        let config = whole::config();
        let from = Section::new(&config, section);
        let it = self.it();
        it.own.section = from.ask_text(c"hud", true).unwrap_or_default().to_owned();
        it.state.read(&from);
        let bone = || from.ask_text(c"custom_ui_bone", false).unwrap_or(c"wpn_body").to_owned();
        it.own.screen = from.ask_text(c"custom_ui_func", false).map(|make| (make.to_owned(), bone()));
        self.add_sound(section, c"snd_bore", c"sndBore", true);
    }

    /// `SwitchState`: it is in this state when the message comes back.
    pub fn asks_for(self, to: u32) {
        self.state().next_state = to;
        if let Some(object) = self.object().filter(|object| object.is_local()) {
            self.send_state(object, to);
        }
    }

    /// `OnStateSwitch`
    pub(super) fn enters(self, to: u32, from: u32) {
        self.state().last_state = from;
        self.set_state(to);
        if self.object().is_some_and(|object| !object.is_local()) {
            self.state().next_state = to;
        }
        match to {
            state::BORE => {
                self.state().set_pending(false);
                if !motions::play(self, Act::Bore) {
                    self.switch_to(state::IDLE);
                } else if let Some(held) = unsafe { self.shown().as_ref() } {
                    self.play_sound(c"sndBore", held.place.c, self.state().variant);
                }
            }
            state::HIDDEN => self.let_go(),
            _ => {}
        }
        if let Some(hands) = Hands::now() {
            hands.look_how_it_moves();
        }
        unsafe { ask::tell(c"_G.CHudItem__OnStateSwitch", (for_scripts(self.object()), f64::from(to), f64::from(from))) };
    }

    /// `OnAnimationEnd`, if its kind has no other one
    pub(super) fn motion_ends(self, state: u32) {
        if let (Some(player), Some(object)) = (self.owner().filter(|owner| owner.is(Kind::Actor)), self.object()) {
            let (section, motion) = (self.section(), self.it().own.motion.clone());
            let (state, slot) = (f64::from(state), f64::from(self.state().animation_slot));
            unsafe { player.tell(Event::HudMotionEnds, (object.for_scripts(), Text(section.as_ptr()), Text(motion.as_ptr()), state, slot)) };
        }
        if state == state::BORE {
            self.switch_to(state::IDLE);
        }
    }

    /// `GetsBored`: the player stands still with it for so long that they play with it. `plays`: there is something to do so with.
    pub fn gets_bored(self, plays: bool) {
        let (Some(owner), Some(object), Some(hands)) = (self.owner().filter(|owner| owner.is(Kind::Actor)), self.object(), Hands::now()) else { return };
        if !throws::is_bored(self.state().state, time_now(), self.state().step_since) || u32::from(hands.seen().script_part) != NO_PART {
            return;
        }
        let Some(player) = hands.game().player().filter(|player| !player.moves) else { return };
        if unsafe { boxes::bag_of(owner) }.is_none_or(|bag| bag.in_hands() != unsafe { Carried::of(object) }) {
            return;
        }
        if plays && !player.safe {
            self.switch_to(state::BORE);
        }
        self.state().step_since = time_now();
    }

    /// `Holding`
    pub(super) fn tell_holding(self, now: &mut Holding) {
        now.state = self.state().state;
        now.is_players = self.is_players();
        if let Some(player) = Hands::now().and_then(|hands| hands.game().player()) {
            (now.moves, now.lowered, now.sprints) = (player.moves, player.safe, player.sprints);
            (now.crouches, now.hurries) = (player.crouches, player.runs);
        }
    }

    // ---- its motions ----

    /// What it plays now, good until it plays another
    pub fn motion<'a>(self) -> &'a CStr {
        &self.it().own.motion
    }

    /// `PlayHUDMotion`: how many milliseconds it takes
    pub fn play_motion(self, name: &CStr, mut how: Play) -> u32 {
        let mut name = name.to_owned();
        if self.is_on_screen() {
            unsafe {
                let given = (Asked(&name.clone(), &how), for_scripts(self.object()), for_scripts(self.owner()));
                // The table is written before the answer is read.
                let mut answer = None;
                ask::with_answer(c"_G.CHudItem__PlayHUDMotion", given, |l| {
                    let mut to = (name.clone(), Play { ..how });
                    answered(l, &mut to.0, &mut to.1);
                    answer = Some(to);
                });
                if let Some(to) = answer {
                    (name, how) = to;
                }
            }
            if name.as_c_str() == c"$cancel" {
                self.is_quiet();
                let state = self.state();
                if state.state != state.last_state {
                    self.switch_to(state.last_state);
                }
                return 0;
            }
            if !self.has_motion(&name) {
                if let Some(hands) = Hands::now() {
                    hands.game().log(&[b"!Missing hud animation ", name.to_bytes()]);
                }
                return 0;
            }
        }
        let ends = [how.end, g_end_modif.get()];
        self.begin(name, &Motion { state: how.state, speed: how.speed, ends, mix: how.mix, mix_item: how.mix_item, whole: true })
    }

    fn begin(self, name: CString, how: &Motion) -> u32 {
        let Some(hands) = Hands::now() else { return 0 };
        self.it().own.motion = name.clone();
        let (section, held) = (self.section(), self.shown());
        let mut motion = self.it().motion.cast();
        let millis = unsafe { hands.item_plays(&raw mut self.it().state, held, &section, &name, how, &mut motion) };
        self.it().motion = motion.cast();
        millis
    }

    /// `on_outfit_changed`: the new hands play it, too.
    pub fn play_again(self) {
        if self.plays() {
            let motion = self.it().own.motion.clone();
            self.begin(motion, &Motion { state: 0, speed: 1.0, ends: [0.0; 2], mix: false, mix_item: true, whole: false });
        }
    }

    /// Whether it plays a motion
    pub fn plays(self) -> bool {
        !self.it().motion.is_null()
    }

    /// `CurrentMotion`
    pub fn last_motion(self) -> &'static CStr {
        // SAFETY: nobody keeps it over a call.
        unsafe { &*core::ptr::from_ref(self.it().own.motion.as_c_str()) }
    }

    pub fn has_motion(self, name: &CStr) -> bool {
        let Some(hands) = Hands::now() else { return false };
        let held = unsafe { self.shown().as_ref() };
        let mut motion = self.it().motion.cast();
        let has = hands.item_has(held, &self.section(), name, &mut motion);
        self.it().motion = motion.cast();
        has
    }

    /// `StopCurrentAnimWithoutCallback`
    pub fn stop(self) {
        self.state().stop();
        self.it().motion = null();
    }

    /// `UpdateCL`
    pub(super) fn frame(self) {
        if let Some(motion) = unsafe { self.it().motion.as_ref() } {
            let is_now = |begins: f32| {
                let clock = &self.state().clock;
                begins >= clock.before && begins < clock.now
            };
            // A script may put others in their place, or begin another motion.
            let marks: Vec<_> = motion.named_marks().filter(|(_, [begins, _])| is_now(*begins)).map(|(name, times)| (name.to_owned(), times)).collect();
            for (name, [begins, ends]) in marks {
                if is_now(begins) {
                    self.reaches(&name, begins, ends);
                }
            }
            if !self.plays() {
                return self.screen_goes_on();
            }
            let dt = unsafe { (*data()).time.delta };
            if self.state().tick(dt) {
                self.stop();
                let state = self.state().motion_state;
                return self.motion_over(state);
            }
        }
        self.screen_goes_on();
    }

    /// `OnMotionMark`
    fn reaches(self, mark: &CStr, begins: f32, ends: f32) {
        let state = self.state().motion_state;
        unsafe {
            let (object, owner) = (for_scripts(self.object()), for_scripts(self.owner()));
            ask::tell(c"_G.CHudItem__OnMotionMark", (f64::from(state), Text(mark.as_ptr()), object, owner, begins, ends));
        }
        self.ways().reaches(self, state, mark);
    }

    // ---- its sounds ----

    fn sounds<'a>(self) -> &'a mut Sounds {
        unsafe { &mut *self.it().sounds }
    }

    pub fn has_sound(self, alias: &CStr) -> bool {
        unsafe { xr_rs_hand_sounds_has(self.sounds(), alias.as_ptr()) }
    }

    /// `index`: which one of them, 255 for any
    fn play_sound(self, alias: &CStr, place: Vec3, index: u8) {
        self.heard(alias, place, self.object().map(Object::root), self.is_in_view(), index);
    }

    fn heard(self, alias: &CStr, place: Vec3, who: Option<Object>, in_hand: bool, index: u8) {
        let who = Who(who.map_or(null(), |who| who.address().cast_const()));
        let heard = Heard { place, who, in_hand, looped: false, index, volume: 1.0, pitch: 1.0, delay: 1.0 };
        unsafe { xr_rs_hand_sounds_play(self.sounds(), alias.as_ptr(), &heard) };
    }

    /// If it has this one, but see [`At`]
    pub fn sound(self, alias: &CStr, at: At) {
        let Some(object) = self.object() else { return };
        let place = match at {
            At::Screen => return self.heard(alias, Vec3::ZERO, Some(object), true, u8::MAX),
            At::Barrel | At::Launcher => self.ways().barrel(self, matches!(at, At::Launcher)),
            At::Item => object.position(),
            _ if !self.has_sound(alias) => return,
            At::Owner => object.root().position(),
            At::Middle => object.center().unwrap_or_else(|| object.position()),
        };
        self.play_sound(alias, place, u8::MAX);
    }

    /// If it has this one: in this place
    pub fn sound_at(self, alias: &CStr, place: Vec3) {
        self.play_sound(alias, place, u8::MAX);
    }

    /// All that play come from there now.
    pub fn move_sounds(self, place: Vec3) {
        self.sounds().move_all(place);
    }

    /// This one does, if it has it.
    pub fn move_sound(self, alias: &CStr, place: Vec3) {
        if self.has_sound(alias) {
            self.sounds().move_to(alias, place);
        }
    }

    /// A line of a section names one of its sounds, that it knows by an alias then. An exclusive one ends the one before.
    pub unsafe fn add_sound(self, section: &CStr, line: &CStr, alias: &CStr, is_exclusive: bool) {
        self.add_sound_as(section, line, alias, is_exclusive, heard::AS_IT_SAYS);
    }
    /// `heard_as`: of [`heard`](super::holdable::heard)
    pub(super) unsafe fn add_sound_as(self, section: &CStr, line: &CStr, alias: &CStr, is_exclusive: bool, heard_as: u32) {
        (*self.sounds()).load(Ini::SETTINGS, section, line, alias, is_exclusive, heard_as as i32);
    }

    pub(super) fn is_quiet(self) {
        xr_rs_hand_sounds_stop_all(self.sounds());
    }

    // ---- what a script draws on it ----

    /// `on_a_hud_attach`
    pub(super) fn gets_screen(self) {
        let own = &self.it().own;
        if let (Some((make, _)), None) = (own.screen.clone(), own.window) {
            let name = if self.object().is_some() { self.section() } else { CString::default() };
            self.it().own.window = unsafe { windows::made_by(&make, name.to_bytes()) };
        }
    }

    fn screen_goes_on(self) {
        if let Some(window) = self.it().own.window {
            unsafe { xr_rs_window_update(window) };
        }
    }

    /// `render_item_3d_ui`
    pub(super) fn draws_screen(self) {
        let own = &self.it().own;
        let (Some(window), Some((_, bone)), Some(hands)) = (own.window, own.screen.clone(), Hands::now()) else { return };
        if let Some(held) = unsafe { self.on_screen().as_ref() } {
            xr_rs_pictures_world(&hands.screen_of(held, &bone));
            unsafe { xr_rs_window_draw(window) };
        }
    }

    // ---- in the world ----

    /// `renderable_Render`: whether it is drawn there. `of_hands`: only what is in the hands is drawn now.
    pub(super) fn is_drawn(self, of_hands: bool) -> bool {
        let is_hidden = self.state().state == state::HIDDEN;
        if of_hands && !is_hidden && self.is_in_view() {
            return false;
        }
        let Some(object) = self.object() else { return false };
        match object.parent() {
            Some(owner) => !is_hidden || owner.is(Kind::InventoryOwner) && unsafe { Wearer::has(owner, object.id()) },
            None => true,
        }
    }
}

/// `eSA_HUD`
const ON_SCREEN: u16 = 0;

unsafe extern "C-unwind" fn bones_moved(bones: *const Body) {
    let bones = bones.cast_mut();
    let hand = Hand::new(models::watcher(bones));
    let (Some(object), Some(held)) = (hand.object(), hand.it().held.as_ref()) else { return };
    owner::grow(crate::attached::host::object_things(object.address().cast()), bones, ON_SCREEN);
    if psDeviceFlags2.get() & rsDBGDrawVisBoxes != 0 {
        let look = models::look(bones);
        let at = held.place.mul_43(&Matrix { c: (*models::ball(look)).p, ..Matrix::IDENTITY });
        let range = *models::range(look);
        xr_rs_debug_shapes_box(&at, &range.max.sub(range.min).mul(0.5), color::argb(255, 100, 100, 0), true);
    }
}

impl HandItem {
    fn new(object: Option<Object>) -> HandItem {
        HandItem {
            state: InHands::new(time_now()),
            held: null_mut(),
            motion: null(),
            object,
            shown_by: null_mut(),
            sounds: Box::into_raw(Box::default()),
            pick: Pick::new(Pick::CULLS),
            watched: false,
            own: Own::default(),
        }
    }
}

impl Hand {
    pub(super) fn made(object: Option<Object>) -> Hand {
        Hand::new(Box::into_raw(Box::new(HandItem::new(object))).cast())
    }

    /// Something of this section in the hands that is nothing in the world: a scope, which hangs on a weapon. [`Hand::goes`] ends it.
    pub(super) fn hanging(section: &CStr) -> Hand {
        let hand = Hand::made(None);
        // SAFETY: nobody else knows it yet.
        unsafe { hand.read(section) };
        hand
    }
    /// # Safety
    /// Nobody uses it any more.
    pub(super) unsafe fn goes(self) {
        self.drop_on_screen();
        let it = Box::from_raw(self.item().cast::<HandItem>());
        Box::from_raw(it.sounds).destroy();
    }
}

unsafe fn name<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { CStr::from_ptr(text) }
}
