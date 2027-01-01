//! What one sees through the sights of a weapon: the zoom, the pictures of scopes and what they show, binoculars.
//! From `Weapon.cpp`, `WeaponMagazined.cpp` and `WeaponBinoculars.cpp`.

use super::{copy, Arm};
use crate::things;
use crate::engine_settings::{g_ironsights_factor, scope_2dtexactive, scope_radius, scope_scrollpower};
use crate::game_settings::{
    self, binoculars_dynamic_zoom_check, g_fov, n_zoom_step_count, psCrosshair_Flags, useNewZoomDeltaAlgorithm, zoomFlags,
};
use crate::graphics::settings::{interpolation_based_scope_zoom, scope_fake_enabled};
use crate::interface::native::face::{xr_rs_window_delete, xr_rs_window_draw, xr_rs_window_from, xr_rs_window_update};
use crate::interface::window_tree::Face;
use crate::interface::vision::{xr_rs_vision_of, xr_rs_vision_zoom};
use crate::items::addons::SCOPE;
use crate::items::in_hands::{place, InHands};
use crate::items::numbers::{Sights, PERMANENT, SECOND_SIGHTS};
use crate::items::states::kind;
use crate::weather_config::Section;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use core::ffi::CStr;
use core::ptr::null;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{PoisonError, RwLock};

/// A number that only the main thread knows
pub struct Shared(AtomicU32);

impl Shared {
    const fn new(at_first: f32) -> Shared {
        Shared(AtomicU32::new(at_first.to_bits()))
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, to: f32) {
        self.0.store(to.to_bits(), Relaxed);
    }
}

/// How much slower the mouse turns the player
pub static MOUSE: Shared = Shared::new(1.0);
/// The zoom of binoculars, which stays from one use to the next
pub static BINOCULARS_ZOOM: Shared = Shared::new(0.0);

/// `updateCurrentScope`: `scope_factor` was set, which changes how far the scope in the hands goes.
static CHANGED: AtomicBool = AtomicBool::new(false);
pub(crate) fn scroll_power_changed() {
    CHANGED.store(true, Relaxed);
}

pub(super) unsafe fn drop_window(window: &mut Face) {
    let window = core::mem::replace(window, Face::NONE);
    if !window.is_none() {
        xr_rs_window_delete(window);
    }
}

unsafe fn vision_of(section: &CStr) -> Face {
    xr_rs_vision_of(section.as_ptr())
}

/// `listScopeRadii`: how large the lenses of scopes are that are drawn in 3D, by their pictures, as scripts say it
static LENSES: RwLock<BTreeMap<CString, f32>> = RwLock::new(BTreeMap::new());

pub fn add_lens(picture: &CStr, radius: f32) {
    LENSES.write().unwrap_or_else(PoisonError::into_inner).insert(picture.to_owned(), radius);
}

/// 0 if no script has said it
fn lens_of(picture: &CStr) -> f32 {
    LENSES.read().unwrap_or_else(PoisonError::into_inner).get(picture).copied().unwrap_or(0.0)
}

impl Arm {
    /// `SightsNow`: what the player has set, and what the weapon has on it
    fn sights_now(self) -> Sights {
        let hands = self.hands();
        let tool = (!hands.0.is_null()).then(|| &hands.seen().tool);
        let flags = zoomFlags.get();
        Sights {
            fov: g_fov.get(),
            ironsights: g_ironsights_factor.get(),
            steps: n_zoom_step_count.get(),
            power: scope_scrollpower.get(),
            lens: scope_radius.get(),
            lens_here: 0.0,
            slower: MOUSE.get(),
            tool: tool.map_or([0.0; 3], |tool| tool.zoom),
            kind: self.addons().now.sights.into(),
            new_zoom: flags & game_settings::flags::NEW_ZOOM != 0,
            by_factor: useNewZoomDeltaAlgorithm.get() != 0,
            zooms_lens: flags & game_settings::flags::SDS_ZOOM != 0,
            slows: flags & game_settings::flags::SDS_SPEED != 0,
            uses_tool: tool.is_some_and(|tool| tool.on),
            has_scope: self.has(SCOPE),
        }
    }

    fn keep_sights(self, with: &Sights) {
        scope_radius.set(with.lens);
        MOUSE.set(with.slower);
    }

    /// `SDS_Radius`: how large the lens of the scope is that is drawn in 3D
    pub(super) fn lens(self, other: bool) -> f32 {
        if zoomFlags.get() & game_settings::flags::SDS == 0 {
            return 0.0;
        }
        let config = self.config();
        let texture = self.addons().lens_texture(&config, self.section(), other);
        texture.map_or(0.0, |texture| lens_of(texture))
    }

    // ---- the zoom ----

    pub(super) fn start_zoom(self) {
        let with = self.sights_now();
        self.numbers().start_zoom(&with);
    }

    pub(super) fn reset_zoom(self) {
        let with = self.sights_now();
        self.numbers().reset_zoom(&with);
    }

    /// `GetEffectiveMinScopeZoomFactor`
    pub(crate) fn widest_zoom(self) -> f32 {
        self.numbers().widest_zoom(&self.sights_now())
    }

    /// `ZoomInc`, `ZoomDec`
    pub(super) fn zoom_by(self, closer: bool) {
        let with = self.sights_now();
        if !self.is(kind::BINOCULARS) {
            return self.numbers().change_zoom(&with, closer);
        }
        if binoculars_dynamic_zoom_check.get() != 0 && self.numbers().zoom.changes == 0 {
            return;
        }
        self.numbers().change_binoculars(&with, closer);
        BINOCULARS_ZOOM.set(self.numbers().zoom.now);
    }

    /// The weapon goes to the eye, or away from it.
    pub(super) fn look_through(self, begins: bool) {
        let mut with = self.sights_now();
        if begins {
            with.lens_here = self.lens(self.addons().now.sights == 1);
            let usual = self.numbers().zoom.scope;
            self.numbers().zoom_in(&mut with, usual);
        } else {
            self.numbers().zoom_out(&with);
        }
        self.keep_sights(&with);
    }

    /// `OnZoomIn`
    pub(super) fn zoom_in(self) {
        let binoculars = self.is(kind::BINOCULARS);
        if binoculars && self.owner().is_some() && !self.numbers().zoom.on {
            self.binoculars_sound(c"sndZoomOut", c"sndZoomIn");
            if self.gun().has_far_vision && self.gun().far_vision.is_none() {
                self.gun().far_vision = unsafe { vision_of(self.section()) };
            }
        }
        self.does().zoom_in();
        if binoculars {
            self.numbers().zoom.now = BINOCULARS_ZOOM.get();
        }
    }

    /// `OnZoomOut`
    pub(crate) fn zoom_out(self) {
        if self.is(kind::BINOCULARS) && self.owner().is_some() && self.numbers().zoom.on && !self.is_turning() {
            self.binoculars_sound(c"sndZoomIn", c"sndZoomOut");
            unsafe { drop_window(&mut self.gun().far_vision) };
        }
        self.does().zoom_out();
    }

    fn binoculars_sound(self, stops: &CStr, begins: &CStr) {
        use crate::game_sound::ffi::xr_rs_hand_sounds_stop;
        let owner = self.owner().expect("somebody looks through them");
        unsafe {
            xr_rs_hand_sounds_stop(&mut *self.hand().it().sounds, stops.as_ptr());
        }
        self.play_at(begins, owner.position(), owner, things::owner() == Some(owner));
    }

    /// `IsRotatingToZoom`: it is not at the eye yet.
    pub(crate) fn is_turning(self) -> bool {
        if interpolation_based_scope_zoom.get() == 0 {
            return self.numbers().zoom.raised < 1.0;
        }
        if self.player().is_none() {
            return false;
        }
        let measures = unsafe { &(*self.on_screen()).measures };
        let at = match self.place_in_hands() {
            0 => place::BASE,
            at => at.into(),
        };
        !measures.hands_offset[0][at].similar(self.state().at[0], 0.02)
    }

    /// `GetCurrentHudOffsetIdx`: which of the places for the hands
    pub(super) fn place_in_hands(self) -> u8 {
        if self.player().is_none() {
            return 0;
        }
        let lowered = (self.numbers().can_be_lowered || self.is(kind::LAUNCHER)) && self.is_lowered();
        let (aims, sights) = (self.numbers().zoom.on, self.addons().now.sights.into());
        crate::gunplay::offsets(self.gun().head.own_offset, lowered, aims, self.states().launcher, sights) as u8
    }

    // ---- the picture of the scope ----

    /// `ZoomTexture`: none while the launcher is in use
    pub(crate) fn picture(self) -> Face {
        if self.is(kind::LAUNCHER) && self.has_launcher() && self.states().launcher {
            scope_2dtexactive.set(0);
            return Face::NONE;
        }
        self.gun().window
    }

    /// `IsTextureZoomActive`
    pub(super) fn looks_through_picture(self) -> bool {
        self.numbers().zoom.on && !self.is_turning() && !self.picture().is_none()
    }

    /// `ZoomHideCrosshair`
    fn hides_crosshair(self) -> bool {
        !self.adjusts() && (self.numbers().zoom.hides_crosshair || !self.picture().is_none())
    }

    /// `show_crosshair`
    pub(crate) fn shows_crosshair(self) -> bool {
        if psCrosshair_Flags.get() & game_settings::flags::CROSSHAIR_SHOW_ALWAYS != 0 {
            return true;
        }
        !self.state().is_pending() && (!self.numbers().zoom.on || !self.hides_crosshair())
    }

    /// `ShowUIScope`
    fn show_picture(self, texture: &CStr) {
        self.gun().window = unsafe { xr_rs_window_from(c"scopes.xml".as_ptr(), texture.as_ptr()) };
    }

    /// `ResetUIScope`
    pub(super) fn drop_picture(self) {
        unsafe { drop_window(&mut self.gun().window) };
        scope_2dtexactive.set(0);
    }

    /// `SetUIScope`
    pub(super) fn set_picture(self, texture: &CStr) {
        self.drop_picture();
        self.gun().scope_texture = texture.to_owned();
        self.show_picture(texture);
    }

    /// The picture that the config names, if it names one and nobody is placing the hands
    pub(super) fn show_named_picture(self, texture: Option<CString>) {
        if let Some(texture) = texture.filter(|texture| names_picture(texture) && !self.adjusts()) {
            self.show_picture(&texture);
            self.gun().scope_texture = texture;
        }
    }

    /// `UpdateUIScope`
    pub(super) fn choose_picture(self) {
        if !self.numbers().engine_zoom {
            return;
        }
        let config = self.config();
        let texture = self.addons().texture(&self.fit(), &config, self.section()).map(CStr::to_owned);
        self.drop_picture();
        self.show_named_picture(texture);
        self.choose_sights();
    }

    /// In the hands of the player: the next frame after [`scroll_power_changed`]
    pub(super) fn scroll_power_counts(self) {
        if CHANGED.load(Relaxed) && self.owner().and_then(|owner| self.active(owner)) == Some(self.object()) {
            CHANGED.store(false, Relaxed);
            self.choose_sights();
        }
    }

    /// `UpdateZoomParams`
    pub(crate) fn choose_sights(self) {
        if !self.numbers().engine_zoom {
            return;
        }
        let now = self.addons().now;
        let scope_on = now.sights == 0
            && !self.adjusts()
            && self.numbers().scope_status != PERMANENT
            && now.on & SCOPE != 0
            && self.addons().scope_count() != 0;
        let scope = if scope_on { self.scope_item() } else { None };
        let mut with = self.sights_now();
        with.lens_here = self.lens(with.kind == SECOND_SIGHTS);
        let config = self.config();
        let scope = scope.as_deref().map(|scope| Section::new(&config, scope));
        self.numbers().choose_sights(&Section::new(&config, self.section()), scope.as_ref(), &mut with);
        self.keep_sights(&with);
    }

    /// The picture of the scope that is on it, or none, and its numbers
    pub(super) fn scope_window(self, there: bool) {
        if !there {
            if !self.gun().window.is_none() {
                self.drop_picture();
            }
            return;
        }
        let config = self.config();
        let scope = self.scope_item().unwrap_or_default();
        let from = Section::new(&config, &scope);
        let texture = from.ask_text(c"scope_texture", false).map(CStr::to_owned);
        self.numbers().read_scope(&from, &mut super::acts::Reads(self));
        if !self.gun().window.is_none() {
            self.drop_picture();
        }
        if let Some(texture) = texture.filter(|texture| !texture.is_empty()) {
            self.show_picture(&texture);
        }
    }

    /// `render_item_ui_query`
    pub(crate) fn draws_picture(self) -> bool {
        if !self.is_active() || !self.numbers().zoom.on || self.is_turning() || self.picture().is_none() {
            return false;
        }
        if self.is(kind::BINOCULARS) {
            return self.owner().is_some() && !self.gun().far_vision.is_none();
        }
        self.hides_crosshair()
    }

    /// `render_item_ui`
    pub(crate) fn draw_picture(self) {
        unsafe {
            for vision in [self.gun().far_vision, self.gun().vision] {
                if !vision.is_none() {
                    xr_rs_window_draw(vision);
                }
            }
            let picture = self.picture();
            xr_rs_window_update(picture);
            xr_rs_window_draw(picture);
            scope_2dtexactive.set(picture.is_shown().into());
        }
    }

    // ---- what a scope shows of the living, and at night ----

    /// `SetVisionScreenZoom`, and it goes on. A scope that is only drawn makes the camera see more by `scope_scrollpower`, and its shader
    /// magnifies that again.
    pub(super) unsafe fn update_vision(self, vision: Face) {
        if vision.is_none() {
            return;
        }
        let (zoom, radius) =
            if scope_fake_enabled.get() != 0 && scope_radius.get() > 0.0 { (1.0 / scope_scrollpower.get(), scope_radius.get()) } else { (1.0, 0.0) };
        xr_rs_vision_zoom(vision, zoom, radius);
        xr_rs_window_update(vision);
    }

    /// `SetScopeAliveDetector`
    pub(super) fn set_alive_detector(self, name: &CStr) {
        self.gun().names.alive_detector = super::named(name);
        unsafe {
            drop_window(&mut self.gun().vision);
            if !name.is_empty() {
                self.gun().vision = vision_of(name);
            }
        }
    }

    /// `SetZoomPostprocess`
    pub(super) fn set_night_effect(self, name: &CStr) {
        self.gun().names.zoom_effect = super::named(name);
        self.scope_sees_no_longer();
        if !name.is_empty() {
            self.scope_sees_at_night();
        }
    }

    /// While it is looked through
    pub(super) fn scope_effects(self, on: bool) {
        if !on {
            unsafe { drop_window(&mut self.gun().vision) };
            return self.scope_sees_no_longer();
        }
        let name = copy(&self.gun().names.alive_detector);
        if !name.is_empty() && self.gun().vision.is_none() {
            self.gun().vision = unsafe { vision_of(&name) };
        }
        if self.gun().names.zoom_effect.is_some() && self.player().is_some() {
            self.scope_sees_at_night();
        }
    }

    /// In a frame: the night vision of the scope, instead of that of the player
    pub(super) fn sees_in_the_dark(self) {
        if self.gun().night && !self.is_drawn() {
            if self.scope_night_begins() {
                self.gun().head.remembers_night = true;
            }
        } else if self.gun().head.remembers_night {
            self.gun().head.remembers_night = false;
            self.night_vision_goes_on();
        }
    }

}

/// Does this `scope_texture` name a picture? A line without a text names nothing, like "none": the original reads it as no text at all.
fn names_picture(texture: &CStr) -> bool {
    !texture.is_empty() && texture != c"none"
}

/// What the player has in the hands, if that is a weapon at the eye, or null
pub fn at_the_eye() -> *const InHands {
    super::doors::in_hands().filter(|gun| gun.numbers().zoom.on).map_or(null(), |gun| gun.state())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_without_a_text_names_no_picture() {
        assert!(names_picture(c"wpn_crosshair_pso"));
        assert!(!names_picture(c"none"));
        assert!(!names_picture(c""));
    }
}
