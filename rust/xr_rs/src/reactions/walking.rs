//! What [`steps`](super::steps) ask, answered: the ground under somebody's feet, the sounds and the dust of it, and the scripts that
//! hear of a step.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::steps::{Ask, Game, Moment, Playing, Steps, NO_BONE};
use super::{ffi, shown};
use crate::configs::{stop, Config};
use crate::engine_device;
use crate::game_settings::{g_step_particle_distance, g_step_sound_distance};
use crate::game_sound::calls::{self, Sound, Who};
use crate::game_sound::ffi::xr_rs_hand_sounds_volume;
use crate::graphics::hands::{self as models, Blend};
use crate::materials::{self, Meeting};
use crate::math::{Matrix, Vec3};
use crate::object::Object;
use crate::physics::mover::Mover;
use crate::ragdoll::support;
use crate::scripts::calls::Function;
use crate::scripts::listeners::Event;
use crate::whole::{everybody, lines_of_config};
use core::cell::Cell;
use core::ffi::{c_char, c_void};
use core::ptr::{null, null_mut};

/// `sm_2D`
const FLAT: u32 = 1 << 1;

/// What only some know of their feet
///
/// # Safety
/// It is there, and only the thread of the game asks.
#[allow(clippy::missing_safety_doc)]
pub trait Feet {
    unsafe fn is_on_ground(&self, _it: Object) -> bool {
        true
    }
    /// The world may shake.
    unsafe fn steps(&self) {}
}

/// Those of everybody else
struct Usual;
impl Feet for Usual {}

/// The player jumps.
struct OfPlayer;
impl Feet for OfPlayer {
    unsafe fn is_on_ground(&self, it: Object) -> bool {
        !Mover::is_in_air((*support::of(it)).mover)
    }
}

/// `CStepManager`: somebody who walks
pub struct Walker {
    steps: Steps,
    feet: Cell<&'static dyn Feet>,
    it: Cell<Option<Object>>,
    /// The animation that plays. Null for none
    blend: Cell<*mut Blend>,
    /// Under its feet while it makes a step, and that of the last sound
    ground: Cell<*const Meeting>,
    last_ground: Cell<*const Meeting>,
}

/// One frame of it
struct Frame<'a> {
    walker: &'a Walker,
    it: Object,
    /// The player's own legs: heard as flat sounds
    is_in_view: bool,
}

impl Frame<'_> {
    unsafe fn answer(&self, what: Ask, a: u32, b: u32) -> u32 {
        let walker = self.walker;
        let is_on_ground = || walker.feet.get().is_on_ground(self.it);
        let ground = || &*walker.ground.get();
        match what {
            Ask::LookAtGround => {
                walker.ground.set(self.it.as_living().looks_at_ground());
                (!walker.ground.get().is_null()).into()
            }
            Ask::IsOnGround => is_on_ground().into(),
            Ask::IsPlayer => (self.it.id() == 0).into(),
            Ask::DoesScriptAllow => self.does_script_allow(ground(), f32::from_bits(a)).into(),
            Ask::TellNpc => {
                self.it.tell(Event::FootStep, (self.it.for_scripts(), f32::from_bits(a), true, is_on_ground(), self.is_in_view));
                0
            }
            Ask::SoundCount => ground().step_sounds().len() as u32,
            Ask::IsSameGround => (walker.last_ground.replace(walker.ground.get()) == walker.ground.get()).into(),
            Ask::PlaySound => {
                self.is_heard(ground(), a as usize, f32::from_bits(b));
                0
            }
            Ask::DustCount => ground().dust().len() as u32,
            Ask::RaiseDust => {
                self.raises_dust(ground(), a as usize, b as u16);
                0
            }
            Ask::Shake => {
                walker.feet.get().steps();
                0
            }
        }
    }

    unsafe fn does_script_allow(&self, ground: &Meeting, power: f32) -> bool {
        let Some(under) = materials::at(materials::xr_rs_materials_index_of_id(ground.second())) else { return false };
        let name = core::ffi::CStr::from_ptr(under.name()).to_bytes();
        Function::find_for::<bool>(b"_G.CActor__FootstepCallback").is_some_and(|allows| allows.ask((name, power, self.is_in_view)))
    }

    unsafe fn is_heard(&self, ground: &Meeting, number: usize, volume: f32) {
        let at = self.it.position();
        let (at, flags, volume) = if self.is_in_view {
            (Vec3::ZERO, FLAT, volume * xr_rs_hand_sounds_volume(true))
        } else {
            (Vec3::new(at.x, at.y + 0.5, at.z), 0, volume)
        };
        let Some(sound) = Sound::of((&raw const ground.step_sounds()[number]).cast_mut().cast()) else { return };
        calls::play_once(sound, Who(self.it.address()), at, flags, 0.0, volume, 1.0);
    }

    unsafe fn raises_dust(&self, ground: &Meeting, number: usize, foot: u16) {
        if foot == NO_BONE {
            return stop(b"foot bone had not been set");
        }
        let bone = &*models::bone_now(models::bones(self.it.visual().cast()), foot);
        let k = Vec3::new(0.0, 1.0, 0.0);
        let (j, i) = k.orthonormal_basis();
        let place = Matrix { i, j, k, ..self.it.place().mul_43(bone) };
        shown::burst(ground.dust()[number].c_str().unwrap_or_default(), &place, true, false);
    }
}

unsafe extern "C-unwind" fn answer(frame: *mut c_void, what: Ask, a: u32, b: u32) -> u32 {
    (*frame.cast::<Frame>()).answer(what, a, b)
}

impl Walker {
    pub(crate) fn new(it: Object) -> Box<Walker> {
        Box::new(Walker {
            steps: Steps::default(),
            feet: Cell::new(&Usual),
            it: Cell::new(Some(it)),
            blend: Cell::new(null_mut()),
            ground: Cell::new(null()),
            last_ground: Cell::new(null()),
        })
    }
    pub(crate) fn of_player(it: Object) -> Box<Walker> {
        let walker = Walker::new(it);
        walker.has_feet(&OfPlayer);
        walker
    }
    pub(crate) fn has_feet(&self, feet: &'static dyn Feet) {
        self.feet.set(feet);
    }
}

/// `reload`: `section` says how it walks.
///
/// # Safety
/// It has a model with motions, and `section` is a text.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_walker_read(walker: &Walker, section: *const c_char) {
    let it = walker.it.get().expect("somebody walks");
    let model = models::bones(it.visual().cast());
    let own = crate::whole::own_lines(models::settings(model));
    if ffi::xr_rs_steps_read(&walker.steps, model, own, lines_of_config(), section, it.section().c_text()) {
        walker.blend.set(null_mut());
    }
}

/// `on_animation_start`. `blend`: null if none plays now
#[no_mangle]
pub extern "C" fn xr_rs_walker_starts(walker: &Walker, motion: u32, blend: *mut Blend) {
    walker.blend.set(blend);
    if !blend.is_null() {
        // SAFETY: the engine's data stay where they are.
        walker.steps.start(motion, unsafe { (*engine_device::data()).time.global_ms });
    }
}

/// The same, and its body for the physics walks along.
///
/// # Safety
/// It has a body for the physics, or none.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_walker_plays(walker: &Walker, motion: u32, blend: *mut Blend) {
    xr_rs_walker_starts(walker, motion, blend);
    let body = walker.it.get().map_or(null_mut(), |it| support::of(it));
    if !blend.is_null() && !body.is_null() {
        support::xr_rs_support_walk_as(body, blend);
    }
}

/// The player or a stalker stands at a gun: there are no steps in what plays.
///
/// # Safety
/// It is in the level.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_walker_halts(who: Object) {
    if let Some(player) = crate::player::Player::of(who) {
        xr_rs_walker_plays(player.walker(), u32::MAX, null_mut());
    } else if let Some(him) = crate::stalkers::parts::Parts::of(who) {
        xr_rs_walker_plays(&*him.feet, u32::MAX, null_mut());
    }
}

/// `update`. `is_in_view`: the player looks down on these legs.
///
/// # Safety
/// As above, and what plays is still there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_walker_goes(walker: &Walker, is_in_view: bool) {
    let (Some(blend), Some(it)) = (walker.blend.get().as_ref(), walker.it.get()) else { return };
    let playing = Playing { length: blend.time_total, speed: blend.speed, stops_at_end: (blend.stop_at_end != 0).into() };
    let engine = &*engine_device::data();
    let moment = Moment {
        place: it.position(),
        camera: engine.numbers.position,
        heard: g_step_sound_distance.get(),
        seen: g_step_particle_distance.get(),
        now: engine.time.global_ms,
    };
    let mut frame = Frame { walker, it, is_in_view };
    walker.steps.update(&playing, &moment, everybody().random(), Game { ctx: (&raw mut frame).cast(), ask: answer });
}
