//! What the hands on the screen need from the game: the player, the items that they hold, scripts and models.

use super::hand_calls::Hand;
use crate::creatures;
use super::hand_calls::Item;
use super::hand_models::{Model, NO_BONE};
use super::held;
use super::hud_item::{ItemNow, Pick, View};
use super::in_hands::InHands;
use super::numbers::Numbers;
use crate::camera_lists;
use crate::engine_core;
use crate::engine_device::{data, device::device};
use crate::engine_settings::{g_freelook_z_offset, psHUD_FOV};
use crate::game_settings::*;
use crate::file_system::game::files;
use crate::graphics::settings::{hud_fov_aim_factor, psDeviceFlags2};
use crate::graphics::{hands as models, models_of_hands};
use crate::interface::{overlay, screen};
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use crate::player_hud::SwayParams;
use crate::scripts::ask;
use crate::scripts::bind::offer::Text;
use crate::view_effects::ffi::CameraMotion;
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::sync::atomic::{AtomicI32, Ordering};

/// The frame, and what the player has set on the console
pub struct Now {
    pub view: *const Matrix,
    pub dt: f32,
    pub time: u32,
    pub frame: u32,
    pub fov: f32,
    /// In place of what the items say, unless 0
    pub look_offset: f32,
    /// `g_nearwall`
    pub wall: i32,
    /// Of arms that reach
    pub tolerance: f32,
    pub tolerance_offset: f32,
    /// The shoulders stay with the body.
    pub holds_shoulders: bool,
    pub wide: bool,
    /// Layers move the hands while the player walks.
    pub layers: bool,
    /// `g_use_non_linear_inertia`: guns sway slower at the end.
    pub eased: bool,
}

/// What a script says instead of the console about layers that move the hands: -1 for nothing, or 0 or 1
static LAYERS: AtomicI32 = AtomicI32::new(-1);
/// `blend_move_anims_enabled`
pub fn has_layers() -> bool {
    match LAYERS.load(Ordering::Relaxed) {
        how if how >= 0 => how > 0,
        _ => psDeviceFlags2.get() & flags::rsBlendMoveAnims != 0,
    }
}
pub fn let_layers(how: i32) {
    LAYERS.store(how, Ordering::Relaxed);
}

/// The player as the hands see them
pub struct Player {
    /// How much the player looks around freely, 0 to 1
    pub look_share: *mut f32,
    pub yaw_speed: f32,
    pub pitch_speed: f32,
    pub torso_yaw: f32,
    /// Of the first person's camera
    pub camera_yaw: f32,
    pub place: Vec3,
    /// 1 to the left, 2 to the right
    pub walks: u32,
    /// `EFreelookStates`
    pub free_look: u8,
    /// Weapons are lowered.
    pub safe: bool,
    pub moves: bool,
    pub crouches: bool,
    pub sprints: bool,
    pub runs: bool,
    /// The game sees with the eyes of this one.
    pub is_seen_through: bool,
    /// `IsZoomAimingMode`
    pub aims: bool,
    /// `HUDview`
    pub first_person: bool,
}

/// How [`Game::model`] makes one
pub mod make {
    /// Both arms, each with the parts of its own
    pub const HANDS: u32 = 1;
    /// `MarkIgnoreOptimization`: it is drawn however small it is.
    pub const ALWAYS_SEEN: u32 = 2;
}

/// What is asked of the game
pub struct Game;
pub static GAME: Game = Game;

fn text<'a>(text: *const c_char) -> &'a CStr {
    // SAFETY: texts of the settings, which stay
    if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } }
}

// SAFETY of all of these: what they call may come back to the hands, so nobody may hold a reference to them meanwhile.
impl Game {
    pub fn random(&self) -> &'static Shared {
        engine_core::program::random()
    }

    pub fn read<T>(&self, section: &CStr, read: impl FnOnce(&Section) -> T) -> T {
        let config = engine_core::configs::settings().lines();
        read(&Section::new(&config, section))
    }

    /// How hands sway that a section names
    pub fn sway_of(&self, section: &CStr, wide: bool) -> SwayParams {
        if section.is_empty() || !self.has_section(section) {
            return held::USUAL_SWAY;
        }
        self.read(section, |from| held::sway(from, wide))
    }

    pub fn has_section(&self, section: &CStr) -> bool {
        engine_core::configs::settings().section_any_case(section.to_bytes()).is_some()
    }

    /// Each line of a section that is there
    pub fn lines(&self, section: &CStr, mut each: impl FnMut(&CStr, &CStr)) {
        let lines = engine_core::configs::settings().section_any_case(section.to_bytes());
        for line in lines.unwrap_or_else(|| panic!("there is no section {section:?}")).lines() {
            each(text(line.first.c_text()), text(line.second.c_text()));
        }
    }

    pub fn now(&self) -> Now {
        // SAFETY: only the main thread asks, which changes all of it.
        let data = unsafe { &*data() };
        Now {
            view: &data.numbers.view,
            dt: data.time.delta,
            time: data.time.global_ms,
            frame: data.frame,
            fov: psHUD_FOV.get(),
            look_offset: g_freelook_z_offset.get(),
            wall: g_nearwall.get(),
            tolerance: ps_hud_ik_tolerance.get(),
            tolerance_offset: ps_hud_ik_tolerance_offset.get(),
            holds_shoulders: ps_hud_ik_compensation.get() != 0,
            wide: screen::xr_rs_screen_is_wide(),
            layers: has_layers(),
            eased: g_use_non_linear_inertia.get() != 0,
        }
    }

    pub fn player(&self) -> Option<Player> {
        crate::player::Player::current().map(|player| unsafe { player.for_hands() })
    }

    /// `HUDview` of the player: the game sees with their own eyes.
    pub fn is_first_person(&self) -> bool {
        crate::player::Player::current().is_some_and(|player| player.looks_out())
    }

    /// Where the camera of the player is
    pub fn camera(&self) -> Matrix {
        camera_lists::of_player().map_or(Matrix::IDENTITY, |cameras| cameras.place())
    }

    /// What the player has in the hands, if it is a weapon at the eye
    pub fn zoomed_gun(&self) -> *const InHands {
        super::gun::at_the_eye()
    }

    pub fn log(&self, line: &[&[u8]]) {
        crate::text_and_console::settings::say(line.concat());
    }

    /// Into the log, with the place in the script
    pub fn blame(&self, line: String) {
        if print_bone_warnings.get() != 0 {
            crate::text_and_console::settings::say(line);
            unsafe { crate::scripts::engine::engine().print_stack() };
        }
    }

    /// Null, and nothing stays, if there are no motions for it
    pub fn model(&self, file: &CStr, how: u32) -> Model {
        unsafe {
            let look = models_of_hands::make(file, how & make::HANDS != 0);
            let model = if look.is_null() { return core::ptr::null_mut() } else { models_of_hands::moves(look) };
            if model.is_null() {
                models_of_hands::drop(look);
            } else if how & make::ALWAYS_SEEN != 0 {
                models::keep_near(look, true);
            }
            model.cast()
        }
    }

    pub fn drop_model(&self, model: Model) {
        if !model.is_null() {
            unsafe { models_of_hands::drop(models_of_hands::look(model.cast())) }
        }
    }

    pub fn has_model(&self, file: &CStr) -> bool {
        let mut name = file.to_bytes().to_vec();
        if !name.contains(&b'.') {
            name.extend(b".ogf");
        }
        files().exists(None, file.to_bytes()) || files().exists(Some(c"$level$"), &name) || files().exists(Some(c"$game_meshes$"), &name)
    }

    /// `MarkAsHot`
    pub fn is_warm(&self, model: Model) {
        unsafe { models_of_hands::is_hot(models_of_hands::look(model.cast())) }
    }

    /// Of a motion: the camera goes with it.
    pub fn camera_goes(&self, item: Item, motion: &CStr) {
        if !Hand::new(item).is_players() {
            return;
        }
        let name = [b"camera_effects\\weapon\\", motion.to_bytes(), b".anm"].concat();
        let Some(cameras) = camera_lists::of_player().filter(|_| files().exists(Some(c"$game_anims$"), &name)) else { return };
        let kind = self.random().rand_i_range(5000, 10000);
        let name = std::ffi::CString::new(name).expect("names of motions end once");
        unsafe { cameras.go_along(kind, &CameraMotion::of_hands(&name), false) };
    }

    // ---- scripts: whether they are there or not

    pub fn hands_changed(&self, now: &CStr, before: &CStr) {
        unsafe { ask::tell(c"_G.CActorHudOnHandsChanged", (Text(now.as_ptr()), Text(before.as_ptr()))) };
    }

    pub fn made_item(&self, section: &CStr) {
        unsafe { ask::tell(c"_G.player_hud__OnCreateHudMotionItem", (Text(section.as_ptr()),)) };
    }

    pub fn aim_arms(&self) {
        unsafe { ask::tell(c"_G.COnHudIKTarget", ()) };
    }

    pub fn script_over(&self, part: u32, section: &CStr, motion: &CStr, stopped: bool) {
        let (section, motion) = (Text(section.as_ptr()), Text(motion.as_ptr()));
        unsafe { ask::tell(c"_G.CActorHudOnScriptAnimEnd", (f64::from(part as i32), section, motion, f64::from(u8::from(stopped)))) };
    }

    pub fn player_moved(&self, command: u32) {
        unsafe { ask::tell(c"_g.player_hud__OnMovementChanged", (f64::from(command as i32),)) };
    }

    pub fn item(&self, item: Item) -> ItemNow {
        ItemNow::of(Hand::new(item))
    }

    pub fn looks_away(&self, item: Item) {
        let hand = Hand::new(item);
        hand.ways().looks_away(hand);
    }

    pub fn view(&self) -> View {
        // SAFETY: only the main thread asks, which changes all of it.
        let (numbers, back) = unsafe { (&(*data()).numbers, &(*device()).back) };
        let player = self.player();
        View {
            camera: overlay::xr_rs_overlay_ahead(),
            view: &numbers.view,
            view_inverse: &back.view,
            project_inverse: &back.project,
            eye: numbers.position,
            top: numbers.top,
            right: numbers.right,
            dir: numbers.direction,
            body: player.as_ref().map_or(Vec3::ZERO, |player| player.place),
            torso_yaw: player.as_ref().map_or(0.0, |player| player.torso_yaw),
            fov: psHUD_FOV_def.get(),
            aimed_fov: hud_fov_aim_factor.get(),
            aspect: numbers.aspect,
            near: 0.005,
            far: crate::environment::seen_from_afar().map_or(0.0, |(far, ..)| far),
            trace: g_nearwall_trace.get(),
            has_player: player.is_some(),
            from_barrel: unsafe { overlay::xr_rs_overlay_fires_from_barrel() },
            along_barrel: unsafe { overlay::xr_rs_overlay_aims_along_barrel() },
            first_person: player.as_ref().is_some_and(|player| player.first_person),
            free_look: player.as_ref().is_some_and(|player| player.free_look != 0),
            turns_others: psActorFlags.get() & flags::AF_FIREDIR_THIRD_PERSON != 0,
        }
    }

    /// Where the head of the player is, as others see it
    pub fn head(&self) -> Vec3 {
        unsafe {
            let player = creatures::player().expect("a player with a head");
            let bones = models::bones(player.visual().cast());
            let bone = models::find(bones, c"bip01_head".as_ptr());
            player.position().add((*models::bone(bones, if bone == NO_BONE { 0 } else { bone })).c)
        }
    }

    /// Whether it hits anything
    pub fn pick(&self, pick: *mut Pick) -> bool {
        unsafe { overlay::xr_rs_overlay_shoot(&mut *pick) }
    }

    pub fn gun<'a>(&self, item: Item) -> Option<&'a Numbers> {
        self.item(item).numbers()
    }
}
