//! What the rest of the engine asks the controls of a mutant

use super::motions::Order;
pub(in crate::mutants) use super::walk::Turned;
use super::{Controls, Game};
use crate::mutants::fight::AttentionSpeeds;
use crate::mutants::settings;
use crate::navigation::journey::Journey;
use core::ffi::{c_char, CStr};

/// # Safety
/// `turned` and `journey` must live as long as `own` is used.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mutant_controls_body(own: &Controls, turned: *const Turned, journey: *const Journey) {
    own.turned.set(turned);
    own.journey.set(journey);
}

// ---- what happens. `host` must do and answer what it is asked, for the mutant of `own`.

/// `EControlDeed`
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // C++ makes them
pub enum Deed {
    /// Who, what
    Capture,
    /// Who, what
    Release,
    /// Who
    CaptureBody,
    /// Who
    ReleaseBody,
    Activate,
    Deactivate,
    /// Who, `EEventType`
    Listen,
    /// Who, `EEventType`
    StopListening,
    MayStart,

    /// For a script
    Try,
    FinishTriple,
    /// Motion
    PlayOne,

    /// The orders to the animations are none.
    ForgetTracks,
    PlayTracks,
    RestartTracks,
    /// Whether
    FreezeTracks,

    /// For whoever chooses the animations when nobody else wants to
    GetMotions,
    LoseMotions,
    UpdateMotions,
    /// Whether the one before is over
    StartMotion,
    /// `EMotionAnim`, which variant or -1: gives the motion
    MotionOf,
    /// `EMotionAnim`, which variant: how long until it hits (float)
    HitsAfter,
    /// Motion, moment (float): it hits
    Strike,

    MayDefend,
    Defend,
    EndDefence,
}

// ---- animations

// ---- which animations there are, and which one it plays

#[no_mangle]
pub extern "C" fn xr_rs_mutant_motions_order(own: &Controls, anim: u32, variant: u32, is_script: bool) -> Order {
    own.motions.order(&own.motion, anim, variant, is_script)
}

/// # Safety
/// `name` must be a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mutant_motions_order_named(own: &Controls, name: *const c_char) -> Order {
    own.motions.order_named(&own.motion, unsafe { CStr::from_ptr(name) })
}

// ---- defence against aiming

impl Controls {
    pub(in crate::mutants) fn set_defence(&self, from: &settings::Defence) {
        self.defence.timeout.set(from.timeout);
        self.defence.speeds.set(AttentionSpeeds { max_angle: from.max_angle, gain: from.gain, loss: from.loss });
    }
}

// ---- jumps

// ---- how it walks

// ---- where it goes

impl Game<'_> {
    pub(in crate::mutants) fn does(self, what: Deed, a: u32, b: u32) -> u32 {
        match what {
            Deed::Capture => self.capture(a, b),
            Deed::Release => self.release(a, b),
            Deed::CaptureBody => self.capture_body(a),
            Deed::ReleaseBody => self.release_body(a),
            Deed::Activate => self.activate(a),
            Deed::Deactivate => self.deactivate(a),
            Deed::Listen => self.listen(a, b),
            Deed::StopListening => self.stop_listening(a, b),
            Deed::MayStart => return self.may_start(a).into(),
            Deed::Try => return self.tries(a).into(),
            Deed::FinishTriple => self.end_triple(),
            Deed::PlayOne => self.plays_one(a),
            Deed::ForgetTracks => self.own.animation.reset(),
            Deed::PlayTracks => self.play_tracks(),
            Deed::RestartTracks => self.restart_tracks(),
            Deed::FreezeTracks => self.freeze(a != 0),
            Deed::GetMotions => self.get_motions(),
            Deed::LoseMotions => self.lose_motions(),
            Deed::UpdateMotions => self.update_motions(),
            Deed::StartMotion => self.start_motion(a != 0),
            Deed::MotionOf => return self.motion_of(a, b),
            Deed::HitsAfter => return self.hits_after(a, b).to_bits(),
            Deed::Strike => self.strike(a, f32::from_bits(b)),
            Deed::MayDefend => return self.may_defend().into(),
            Deed::Defend => self.defend(),
            Deed::EndDefence => self.end_defence(),
        }
        0
    }
}
