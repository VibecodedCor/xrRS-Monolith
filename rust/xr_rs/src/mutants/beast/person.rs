//! The player as mutants ask about them and have them do things: `CControlledActor`, and what C++ reached by `g_actor`

use super::*;
use crate::actor_movement::{Movement, FALL, JUMP, LANDING, LANDING_2};
use crate::camera_lists::{self, CameraWork, Cameras, PictureWork};
use crate::game_settings::{flags::*, psActorFlags, psHUD_Flags};
use crate::hit::kind;
use crate::items::bag::Carried;
use crate::items::gun::Arm;
use crate::physics::hands;
use crate::physics::mover::{stands, xr_rs_mover_impulse};
use crate::player::{is_god, Player};
use crate::player_input::action;
use crate::view_effects::ffi::{CameraMotion, StrengthOf};
use crate::view_effects::{CameraEffect, Now};
use crate::things;
use crate::crews;
use crate::scripts::bind::offer::Pointer;
use crate::scripts::calls::Function;
use crate::view_effects::ffi as view;

/// The one player that there is, as long as nothing else happens
pub(crate) struct Person(Player);

/// `g_actor`
pub(crate) fn person() -> Option<Person> {
    Player::current().map(Person)
}

/// Where the player looks from: `SEyes`
pub(super) unsafe fn eyes(who: Object) -> Eyes {
    const RANGE: f32 = 500.0;
    const FIELD_OF_VIEW: f32 = 90.0;
    let torso = person().map(|person| person.player().update().torso).unwrap_or_default();
    Eyes { place: who.position(), yaw: torso.yaw, pitch: torso.pitch, fov: FIELD_OF_VIEW, range: RANGE }
}

/// The player's cameras. They are there as long as the player.
pub(super) fn cameras() -> &'static Cameras {
    camera_lists::of_player().expect("cameras of the player")
}

/// How a picture is changed: as strongly as a number says, or as `share` says whenever it is asked
pub(super) enum Power {
    Fixed(f32),
    Asked(unsafe extern "C-unwind" fn(*const c_void) -> f32, *const c_void),
}

/// The effects by a section of the config. `id`: 0 for one that is free. Its number
pub(super) unsafe fn tints(id: u32, name: *const c_char, how: Power) -> u32 {
    let cameras = cameras();
    let (id, strength) = match how {
        Power::Asked(share, whom) if id != 0 => {
            let free = (id..).find(|&id| cameras.picture_of_kind(id as i32).is_none()).unwrap_or(id);
            (free, StrengthOf::asks(share, whom))
        }
        Power::Asked(share, whom) => (cameras.free_picture() as u32, StrengthOf::asks(share, whom)),
        Power::Fixed(power) => (if id == 0 { cameras.free_picture() as u32 } else { id }, StrengthOf::always(crate::math::scalar::clamp(power, 0.001, 1.5))),
    };
    camera_lists::ffi::xr_rs_cameras_add_named(cameras, id as i32, name, &strength);
    id
}

pub(super) unsafe fn tints_no_more(id: u32) {
    cameras().remove_camera(id as i32);
    cameras().remove_picture(id as i32);
}

/// The camera shakes as a section of the config says. The number of the effect, and how many seconds it lasts
pub(super) unsafe fn shakes(name: &CStr) -> (u32, f32) {
    let config = crate::whole::config();
    let section = Section::new(&config, name);
    let moves_hands = section.ask_text(c"cam_eff_hud_affect", false).is_none() || section.yes(c"cam_eff_hud_affect");
    let file = section.ask_text(c"cam_eff_name", true).expect("the name of a motion").as_ptr();
    let id = cameras().free_camera();
    let (life, does) = CameraMotion::named(file, false, &StrengthOf::WHOLE).open();
    cameras().add_camera(CameraWork::new(id, life, does).with_hands(moves_hands));
    (id as u32, life)
}

/// The camera moves so.
pub(super) fn moves_camera(id: u32, life: f32, effect: Box<CameraEffect>) {
    cameras().add_camera(CameraWork::new(id as i32, life, *effect));
}

/// The picture looks so. `id`: 0 for the address of the effect
pub(super) unsafe fn changes_picture(id: u32, life: f32, look: &Look, effect: Box<PictureEffect>) -> *mut PictureEffect {
    let effect = Box::into_raw(effect);
    let id = if id == 0 { effect.addr() as u32 } else { id };
    cameras().add_picture(Box::into_raw(Box::new(PictureWork::new(id as i32, life, Box::from_raw(effect), *look))));
    effect
}

/// `SMutantEffect::show`
pub(super) unsafe fn shows(how: &super::super::settings::Effect, power: f32) {
    let [time, amplitude, periods, strength] = how.shake();
    moves_camera(effect_id::SHAKEN, time, view::xr_rs_view_hit(time, amplitude * power, periods, strength * power, &Now::of_frame()));
    let [time, attack, release] = how.lengths();
    changes_picture(effect_id::HIT, time, &how.picture(), view::xr_rs_look_hit(time, attack, release, power));
}

/// Shows the cross. Was it there before?
pub(super) fn shows_cross(on: bool) -> bool {
    let others = psHUD_Flags.get();
    psHUD_Flags.set(if on { others | HUD_CROSSHAIR_RT } else { others & !HUD_CROSSHAIR_RT });
    others & HUD_CROSSHAIR_RT != 0
}

/// Who is played, if that is a person, and not who fights for them
pub(super) fn played() -> Option<Object> {
    things::controlled()
}

/// `CActor` is there, and the level goes on.
pub(super) fn is_ready() -> bool {
    person().is_some() && crate::the_level::is_ready()
}

impl Person {
    fn player(&self) -> &Player {
        &self.0
    }

    /// Whether that is the car they are in
    pub(crate) fn drives(&self, car: Object) -> bool {
        self.player().drives(car)
    }

    pub(super) fn object(&self) -> Object {
        self.player().me()
    }

    fn movement(&self) -> &mut Movement {
        self.player().movement()
    }

    pub(super) fn is_god(&self) -> bool {
        is_god()
    }

    // ---- what they have in the hands

    fn weapon(&self) -> Option<Arm> {
        // SAFETY: they are there.
        unsafe { Arm::in_hands_of(self.object()) }
    }

    fn in_hands(&self) -> Carried {
        self.player().bag().in_hands()
    }

    pub(super) fn has_weapon(&self) -> bool {
        self.weapon().is_some()
    }

    pub(super) fn is_reloading(&self) -> bool {
        self.weapon().is_some_and(Arm::is_reloading)
    }

    pub(super) fn weight_of_weapon(&self) -> f32 {
        self.in_hands().weight()
    }

    /// Does a script let that mutant take it?
    pub(super) unsafe fn may_lose_weapon(&self, to: &Beast) -> bool {
        let Some(ask) = Function::find_for::<bool>(b"_G.CBurer_BeforeWeaponDropCallback") else { return true };
        ask.ask::<bool>((Pointer(to.face()), Pointer(game().face(self.in_hands().object().address()))))
    }

    /// So fast it flies away. A script may have taken it.
    pub(super) unsafe fn loosens_weapon(&self, speed: Vec3) {
        if let Some(weapon) = self.weapon() {
            weapon.flies_off(speed);
        }
    }

    /// As if they pressed the key
    pub(super) unsafe fn drops_weapon(&self) -> bool {
        const STOP: u32 = 2; // `CMD_STOP`
        self.player().bag().action(action::DROP, STOP, psActorFlags.get() & AF_3D_PDA != 0)
    }

    /// `g_PerformDrop`
    pub(super) unsafe fn lets_go_of_weapon(&self) {
        self.0.drops_what_is_held();
    }

    /// `GEG_PLAYER_WEAPON_HIDE_STATE` with `INV_STATE_BLOCK_ALL`
    pub(super) unsafe fn hides_weapon(&self, hides: bool) {
        const EVERY_SLOT: u16 = 0xffff;
        self.0.hides_weapons(EVERY_SLOT, hides);
    }

    pub(super) fn may_open_bag(&self, may: bool) {
        self.player().update().no_bag = !may;
    }

    // ---- how they are

    pub(super) fn power(&self) -> f32 {
        self.player().condition().body.power
    }

    pub(super) fn tires(&self, power: f32) {
        unsafe { self.0.tires(power, false) };
    }

    /// Of their mind
    pub(super) fn immunity(&self) -> f32 {
        self.player().condition().immunities[kind::TELEPATIC as usize]
    }

    /// Is one of the phantoms of a psy dog in view?
    pub(super) unsafe fn sees_phantom(&self) -> bool {
        let Some(shared) = crews::mind(self.object()).and_then(|mind| mind.shared()) else { return false };
        let known: Vec<usize> = shared.look(|lists| lists.seen.iter().map(|seen| seen.memory.object).collect());
        let is_one = |who: usize| game().beast(who as Who).as_ref().is_some_and(|who| matches!(who.thing.kind, crate::whole::Kind::PsyDogPhantom));
        known.into_iter().any(|who| is_one(who) && game().sees(self.object().address(), who as Who, false))
    }

    /// How well the mutant with that number has noticed them
    pub(super) unsafe fn noted_by(&self, id: u16, value: f32) {
        self.player().update().seen_by(id, value);
    }

    // ---- how they move

    /// 1 jumps, 2 falls
    pub(super) fn moves(&self) -> u32 {
        u32::from(self.movement().goes(JUMP)) | u32::from(self.movement().goes(FALL)) << 1
    }

    pub(super) fn is_leaping(&self) -> bool {
        self.movement().goes(JUMP | FALL | LANDING | LANDING_2)
    }

    /// They do not run for so many milliseconds.
    pub(super) fn staggers(&self, time: u32) {
        self.movement().slow_until(game().now() + time);
    }

    pub(super) fn stagger(&self) -> f32 {
        self.player().update().stagger
    }

    pub(super) unsafe fn mass(&self) -> f32 {
        stands(self.0.mover()).1
    }

    /// By so much for their mass, in this direction
    pub(super) unsafe fn is_pushed(&self, dir: &Vec3, force: f32) {
        let mass = if self.player().is_alive() { self.mass() } else { self.object().body().map_or(0.0, |body| hands::shell_mass(body)) };
        xr_rs_mover_impulse(self.0.mover(), dir, mass * force);
    }

    pub(super) fn is_held(&self) -> bool {
        self.player().update().is_held
    }

    /// The mutant takes over what they do, or lets go of them.
    pub(super) unsafe fn is_taken(&self, on: bool) {
        self.0.is_taken(on);
    }

    // ---- where they look

    /// Where the camera is, where it looks, and what is up for it
    pub(super) unsafe fn camera(&self) -> [Vec3; 3] {
        let cam = self.0.camera().numbers();
        [cam.at, cam.dir, cam.up]
    }

    /// Where they look, with all effects
    pub(super) fn looks_to(&self) -> Vec3 {
        cameras().direction()
    }

    /// `way`: to the left, right, up or down
    pub(super) unsafe fn camera_turns(&self, way: u32, by: f32) {
        self.0.camera().moves(way, by, 1.0, (*crate::engine_device::data()).time.delta);
    }
}
