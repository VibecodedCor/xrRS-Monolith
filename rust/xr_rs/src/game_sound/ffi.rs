//! [`weapon`](super::weapon) for those who name sounds and sections by the texts of the game.
#![allow(clippy::missing_safety_doc)] // all: what is handed over was made here and is not freed yet, texts end with a zero

use super::calls::{Ini, Who};
use super::weapon::{Item, Request, Sounds, Wish};
use crate::interface::page::Settings;
use crate::math::Vec3;
use crate::scripts::bind::offer::Text;
use core::ffi::{c_char, CStr};
use std::sync::OnceLock;

unsafe fn text<'a>(text: *const c_char) -> Option<&'a CStr> {
    (!text.is_null()).then(|| CStr::from_ptr(text))
}

unsafe fn name<'a>(name: *const c_char) -> &'a CStr {
    text(name).unwrap_or(c"")
}

/// How loud what the player holds is, and how loud the player's steps are
pub fn xr_rs_hand_sounds_volume(is_of_steps: bool) -> f32 {
    static VOLUMES: OnceLock<[f32; 2]> = OnceLock::new();
    let read = || [c"hud_sound_vol_k", c"hud_step_sound_vol_k"].map(|line| Settings(c"hud_sound").number(line));
    VOLUMES.get_or_init(read)[usize::from(is_of_steps)]
}

/// `XrRsHandSound`: how a sound is to be heard
#[repr(C)]
pub struct Heard {
    pub place: Vec3,
    pub who: Who,
    pub in_hand: bool,
    pub looped: bool,
    /// 255: a random one
    pub index: u8,
    pub volume: f32,
    pub pitch: f32,
    pub delay: f32,
}

impl Heard {
    /// `PlaySound`
    pub(crate) unsafe fn play(&self, sounds: *mut Sounds, alias: &CStr) {
        let wish = Wish::ask(Text(alias.as_ptr()), self.who);
        (*sounds).play(alias, &self.request(), &wish);
    }

    fn request(&self) -> Request {
        Request {
            place: self.place,
            who: self.who,
            in_hand: self.in_hand.into(),
            looped: self.looped.into(),
            index: self.index.into(),
            hand_volume: xr_rs_hand_sounds_volume(false),
            volume: self.volume,
            pitch: self.pitch,
            delay: self.delay,
        }
    }
}

// ---- a sound with its samples: HUD_SOUND_ITEM ----

pub fn xr_rs_hand_sound_free(mut item: Box<Item>) {
    item.free();
}
pub unsafe fn xr_rs_hand_sound_load(item: &mut Item, section: *const c_char, line: *const c_char, game_type: i32) {
    item.load(name(section), name(line), game_type);
}
pub fn xr_rs_hand_sound_play(item: &mut Item, heard: &Heard) {
    item.play(&heard.request());
}

// ---- sounds by name: HUD_SOUND_COLLECTION_LAYERED ----

pub fn xr_rs_hand_sounds_new() -> Box<Sounds> {
    Box::default()
}
pub fn xr_rs_hand_sounds_free(mut sounds: Box<Sounds>) {
    sounds.destroy();
}
/// `ini`: null for the settings of the game
pub unsafe fn xr_rs_hand_sounds_load(
    sounds: &mut Sounds, ini: Ini, section: *const c_char, line: *const c_char, alias: *const c_char, is_exclusive: bool, game_type: i32,
) {
    sounds.load(ini, name(section), name(line), name(alias), is_exclusive, game_type);
}
pub unsafe fn xr_rs_hand_sounds_unload(sounds: &mut Sounds, alias: *const c_char) {
    sounds.unload(name(alias));
}
pub unsafe fn xr_rs_hand_sounds_has(sounds: &Sounds, alias: *const c_char) -> bool {
    sounds.has(name(alias))
}
pub unsafe fn xr_rs_hand_sounds_play(sounds: &mut Sounds, alias: *const c_char, heard: &Heard) {
    heard.play(sounds, name(alias));
}
pub unsafe fn xr_rs_hand_sounds_stop(sounds: &mut Sounds, alias: *const c_char) {
    sounds.stop(name(alias));
}
pub fn xr_rs_hand_sounds_stop_all(sounds: &mut Sounds) {
    sounds.stop_all();
}
pub unsafe fn xr_rs_hand_sounds_move(sounds: &mut Sounds, alias: *const c_char, place: &Vec3) {
    sounds.move_to(name(alias), *place);
}
pub fn xr_rs_hand_sounds_move_all(sounds: &mut Sounds, place: &Vec3) {
    sounds.move_all(*place);
}
