//! What every device in the hand keeps (`CCustomDevice`, the PDA) and what the hand does with it in each state. The device itself is in
//! [`super::device`], the rules about the other hand and an empty battery are in [`crate::gear::hands`].

use super::held::Measures;
use super::in_hands::InHands;
use crate::gear::hands::{state, window, Raise, Sway, NONE};
use crate::math::{scalar, Matrix, Vec3};
use crate::weather_config::Section;
use core::ffi::CStr;

/// Which of the places that an item has for the hands (`hud_item_measures::m_hands_offset`)
const AT_EYES: usize = 1;
const LOWERED: usize = 5;

/// The time of a frame, smoothed. Begins with that of the first frame.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frames {
    time: f32,
    begun: bool,
}

impl Frames {
    pub(super) fn next(&mut self, dt: f32) -> f32 {
        let time = scalar::inertion(if self.begun { self.time } else { dt }, dt, 0.8);
        *self = Frames { time, begun: true };
        time
    }
}

/// `XrRsRaised`: how far it is raised to the eyes
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Raised {
    /// Place and turn, on their way to those of the item
    pub at: [Vec3; 2],
    /// 1 at the eyes
    pub zoom: f32,
    pub zoomed: bool,
    /// When it was last in place
    pub was_zoomed: bool,
}

/// What its place depends on in a frame
pub struct DeviceSway<'a> {
    pub item: &'a Measures,
    /// `m_adjust_offset` of the tuning tool, while it is on
    pub tool: Option<&'a [[Vec3; 10]; 2]>,
    pub dt: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// 1 to the left, 2 to the right
    pub walks: u32,
    pub leans: bool,
    /// Whether it sways at all now
    pub sways: bool,
}

impl Raised {
    pub(super) const NEW: Raised = Raised { at: [Vec3::ZERO; 2], zoom: 0.0, zoomed: false, was_zoomed: false };

    /// `UpdateHudAdditional`: true if it has arrived at the eyes or on the way back, so that it is not busy any more
    pub(super) fn place(&mut self, frames: &mut Frames, held: &mut InHands, q: &DeviceSway, step: f32, hand: &mut Matrix) -> bool {
        let which = if self.zoomed { AT_EYES } else { LOWERED };
        let [place, turn] = [0, 1].map(|i| q.tool.map_or_else(|| q.item.hands_offset[i][which], |tool| tool[i][which]));
        let mut raise = Raise {
            place,
            turn,
            time: q.dt,
            step,
            zoomed: self.zoomed as u32,
            at: self.at,
            zoom: self.zoom,
            hand: *hand,
            arrived: 0,
        };
        raise.decide();
        (self.at, self.zoom, *hand) = (raise.at, raise.zoom, raise.hand);
        let mut is_free = false;
        if raise.arrived != 0 {
            is_free = self.zoomed || self.was_zoomed;
            self.was_zoomed = self.zoomed;
        }
        if q.sways {
            let mut sway = Sway {
                time: frames.next(q.dt),
                yaw: q.yaw,
                pitch: q.pitch,
                walks: q.walks,
                leans: q.leans as u32,
                zoomed: self.zoomed as u32,
                zoom: self.zoom,
                turning: held.turning,
                walking: held.walking,
                side: held.side,
                up: held.up,
                hand: *hand,
                ..Sway::of(q.item)
            };
            sway.decide();
            (held.turning, held.walking, held.side, held.up) = (sway.turning, sway.walking, sway.side, sway.up);
            *hand = sway.hand;
        }
        is_free
    }
}

// ---- every device --------------------------------------------------------------------------

/// The part of `XrRsDevice` that C++ uses, too
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Device {
    pub raised: Raised,
    /// Is taken out or put away in the way for that
    pub fast: bool,
    /// Comes back as soon as the other hand is free
    pub waits: bool,
    pub can_be_zoomed: bool,
    /// Has a motion for throwing something with the other hand
    pub throws: bool,
    /// One motion for up and one for down, not one for both
    pub two_movements: bool,
    pub works: bool,
    /// By scripts
    pub enabled: bool,
}

/// `XrRsDevice`, a base of `CCustomDevice`
#[repr(C)]
pub struct DeviceKept {
    pub seen: Device,
    frames: Frames,
}

/// What the hand does as a state begins
pub struct Move {
    pub motion: Option<&'static CStr>,
    /// Instead, or `NONE`
    pub next: u32,
    /// The usual motion
    pub idles: bool,
    /// See [`crate::gear::hands::window`]: whether it is busy
    pub busy: u32,
}

impl Move {
    fn new(motion: &'static CStr, busy: u32) -> Move {
        Move { motion: Some(motion), next: NONE, idles: false, busy }
    }

    const NOTHING: Move = Move { motion: None, next: NONE, idles: false, busy: window::AS_IT_IS };

    /// Another state if the hand has no such motion
    fn or(motion: &'static CStr, busy: u32, is_there: bool, next: u32, busy_then: u32) -> Move {
        if is_there { Move::new(motion, busy) } else { Move { next, busy: busy_then, ..Move::NOTHING } }
    }
}

impl DeviceKept {
    pub fn new() -> DeviceKept {
        let seen = Device {
            raised: Raised::NEW,
            fast: false,
            waits: false,
            can_be_zoomed: false,
            throws: false,
            two_movements: false,
            works: false,
            enabled: true,
        };
        DeviceKept { seen, frames: Frames::default() }
    }

    /// `CCustomDevice::Load`
    pub fn read(&mut self, from: &Section) {
        let hud = from.other(from.ask_text(c"hud", true).unwrap_or_default());
        let has = |key| hud.ask_text(key, false).is_some();
        self.seen.can_be_zoomed = has(c"anm_idle_zoom");
        self.seen.throws = has(c"anm_throw");
        self.seen.two_movements = has(c"anm_zoom_in") && has(c"anm_zoom_out");
    }

    pub fn place(&mut self, held: &mut InHands, q: &DeviceSway, hand: &mut Matrix) -> bool {
        self.seen.raised.place(&mut self.frames, held, q, q.dt * 2.0, hand)
    }
}

impl Device {
    /// `OnStateSwitch`. `aims` and `near` are about the weapon in the other hand, see [`OtherNow`](super::device::OtherNow), `has` says whether the hand has a motion.
    /// A flashlight comes out a bit differently.
    pub fn enter(&mut self, to: u32, from: u32, [aims, near]: [bool; 2], flashlight: bool, has: impl Fn(&CStr) -> bool) -> Move {
        use state::*;
        use window::{AS_IT_IS, OFF, ON};
        let raised = &mut self.raised;
        match to {
            SHOWING => {
                let zoomed = if flashlight {
                    let zoomed = aims && has(c"anm_zoom_show");
                    raised.zoomed |= zoomed;
                    zoomed
                } else {
                    raised.zoomed |= aims && near;
                    if raised.zoomed {
                        raised.zoom = 0.51;
                    }
                    raised.zoomed && has(c"anm_zoom_show")
                };
                let motion = if zoomed {
                    c"anm_zoom_show"
                } else if self.fast {
                    c"anm_show_fast"
                } else {
                    c"anm_show"
                };
                Move::new(motion, ON)
            }
            HIDING if from != HIDING => {
                let (zoomed, usual) = if self.fast {
                    (c"anm_zoom_hide_fast", c"anm_hide_fast")
                } else {
                    (c"anm_zoom_hide", c"anm_hide")
                };
                let was_up = raised.zoom > 0.5 && matches!(from, IDLE_ZOOM | ZOOM_IN | ZOOM_OUT | SHOWING);
                raised.zoomed = false;
                Move::new(if was_up && has(zoomed) { zoomed } else { usual }, ON)
            }
            IDLE => {
                raised.zoomed = false;
                Move { idles: true, busy: OFF, ..Move::NOTHING }
            }
            IDLE_ZOOM => {
                raised.zoomed = true;
                Move::new(c"anm_idle_zoom", OFF)
            }
            ZOOM_IN | ZOOM_OUT => {
                raised.zoomed = to == ZOOM_IN;
                let motion = match (self.two_movements, to) {
                    (false, _) => c"anm_zoom",
                    (true, ZOOM_IN) => c"anm_zoom_in",
                    (true, _) => c"anm_zoom_out",
                };
                Move::or(motion, OFF, has(motion), if to == ZOOM_IN { IDLE_ZOOM } else { IDLE }, OFF)
            }
            THROW_START => Move::or(c"anm_throw_start", ON, has(c"anm_throw_start"), THROW, AS_IT_IS),
            THROW => Move::new(c"anm_throw", OFF),
            THROW_END => Move::or(c"anm_throw_end", ON, has(c"anm_throw_end"), IDLE, AS_IT_IS),
            _ => Move::NOTHING,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_without_the_motion_goes_on_at_once() {
        let mut device = DeviceKept::new().seen;
        let step = device.enter(state::ZOOM_IN, state::IDLE, [false; 2], false, |_| false);
        assert!(step.motion.is_none() && step.next == state::IDLE_ZOOM && device.raised.zoomed);
        let step = device.enter(state::THROW_START, state::IDLE, [false; 2], false, |_| true);
        assert!(step.motion.is_some() && step.next == NONE && step.busy == window::ON);
    }
}
