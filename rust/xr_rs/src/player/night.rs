//! Night vision: what a helmet or an outfit has for it, the picture and its sounds. Port of `CActor::SwitchNightVision` and
//! `CNightVisionEffector` (`src/xrGame/ActorNightVision.cpp`).

use super::Player;
use crate::game_sound::{ffi::{self as sounds, Heard}, calls::{Ini, Who}, weapon::Sounds};
use crate::math::Vec3;
use crate::object::Kind;
use crate::player_update::night;
use core::ffi::CStr;
use std::ffi::CString;

pub(super) struct NightVision(*mut Sounds);

const ON: usize = 0;
const OFF: usize = 1;
const IDLE: usize = 2;
const BROKEN: usize = 3;
const SOUNDS: [(&CStr, &CStr); 4] = [
    (c"snd_night_vision_on", c"NightVisionOnSnd"),
    (c"snd_night_vision_off", c"NightVisionOffSnd"),
    (c"snd_night_vision_idle", c"NightVisionIdleSnd"),
    (c"snd_night_vision_broken", c"NightVisionBrokenSnd"),
];
/// `SOUND_TYPE_ITEM_USING`
const ITEM_USING: i32 = 0x4040_0000;

const HELMET: u16 = 12;
const EFFECT: i32 = super::kinds::NIGHT_VISION;
/// `GE_TRADER_FLAGS`
const FLAGS_CHANGED: u16 = super::TRADER_FLAGS;

impl NightVision {
    fn new(section: &CStr) -> NightVision {
        let all = Box::into_raw(sounds::xr_rs_hand_sounds_new());
        for (line, name) in SOUNDS {
            // SAFETY: texts that stay
            unsafe { sounds::xr_rs_hand_sounds_load(&mut *all, Ini::SETTINGS, section.as_ptr(), line.as_ptr(), name.as_ptr(), false, ITEM_USING) };
        }
        NightVision(all)
    }
    fn play(&mut self, which: usize, at: Vec3, own_view: bool) {
        let heard = Heard { place: at, who: Who(core::ptr::null()), in_hand: own_view, looped: which == IDLE, index: u8::MAX, volume: 1.0, pitch: 1.0, delay: 0.0 };
        // SAFETY: a text that stays
        unsafe { sounds::xr_rs_hand_sounds_play(&mut *self.0, SOUNDS[which].1.as_ptr(), &heard) };
    }
}

impl Drop for NightVision {
    fn drop(&mut self) {
        // SAFETY: from `new`, and only here
        unsafe {
            sounds::xr_rs_hand_sounds_stop_all(&mut *self.0);
            sounds::xr_rs_hand_sounds_free(Box::from_raw(self.0));
        }
    }
}

impl Player {
    fn hears_night_vision(self, which: usize) {
        if !unsafe { self.is_controlled() } {
            return;
        }
        let (at, own_view) = (self.me().position(), self.looks_out());
        if let Some(night) = &mut self.all().night {
            night.play(which, at, own_view);
        }
    }

    pub(crate) fn night_picture<'a>(self) -> Option<&'a mut crate::camera_lists::PictureWork> {
        // SAFETY: the effects stay with the player.
        unsafe { (*self.0).effects.as_ref() }?.picture(EFFECT)
    }
    /// They wear something else. It goes off, or if it is on, `again` turns it off and on.
    pub(crate) unsafe fn night_vision_fits(self, again: bool) {
        if !again {
            self.night_vision(false, true, true);
        } else if self.update().night_vision {
            self.night_vision(true, false, true);
        }
    }
    /// The scope no longer does it for them.
    pub(crate) unsafe fn sees_at_night_again(self) {
        self.night_vision(true, false, false);
        self.hears_night_vision(IDLE);
    }

    /// The section of the effect of what they wear, empty for none
    fn night_effect(self) -> CString {
        let effect = |slot: u16, kind| {
            let worn = self.bag().in_slot(slot);
            (worn.is_there() && worn.is_a(kind)).then(|| unsafe { crate::items::small::night_vision_of(worn.object()) })
        };
        let helmet = effect(HELMET, Kind::Helmet).filter(|effect| !effect.is_empty());
        helmet.or_else(|| effect(super::OUTFIT, Kind::Outfit)).unwrap_or_default()
    }

    /// The server hears of it if `tells`.
    pub(crate) unsafe fn night_vision(self, on: bool, with_sounds: bool, tells: bool) {
        if self.all().night.is_none() {
            let section = self.me().section();
            self.all().night = Some(NightVision::new(section.c_str().unwrap_or_default()));
        }
        let effect = self.night_effect();
        let is_active = self.is_controlled() && self.effects().picture(EFFECT).is_some();
        let does = self.update().switch_night_vision(on, is_active, !effect.is_empty());
        if does & night::START != 0 {
            self.effects().add_named(EFFECT, &effect, &Default::default());
            if with_sounds {
                self.hears_night_vision(ON);
                self.hears_night_vision(IDLE);
            }
        }
        if does & night::FAIL != 0 && with_sounds {
            self.hears_night_vision(BROKEN);
        }
        if does & night::STOP != 0 && self.is_controlled() {
            if let Some(picture) = self.effects().picture(EFFECT) {
                picture.stop(100_000.0);
                if with_sounds {
                    self.hears_night_vision(OFF);
                }
                if let Some(night) = &mut self.all().night {
                    sounds::xr_rs_hand_sounds_stop(&mut *night.0, SOUNDS[IDLE].1.as_ptr());
                }
            }
        }
        if tells {
            let flags = (*self.owner()).flags_mut();
            *flags = if self.update().night_vision { *flags | super::SEES_AT_NIGHT } else { *flags & !super::SEES_AT_NIGHT };
            let flags = *flags;
            self.me().send_event(FLAGS_CHANGED, |packet| packet.w_u32(flags).expect("room for a number"));
        }
    }
}
