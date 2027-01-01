//! Pictures on the graphics card: those the engine draws into (render targets), and pictures that it fills itself: films, animated
//! pictures, noise.

use super::objects::{Answer, Device1, Object};
use super::picture::{self, Form, Picture, Pixels, View};
use super::thing::{self, Body};
use crate::graphics::shader_make::picture_format;
use core::ptr::null_mut;

/// `XrRsTargetAsk`: what the engine wants to draw into
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    pub width: u32,
    pub height: u32,
    /// `D3DFORMAT`
    pub format: u32,
    /// `u32::MAX`: one, and smaller sizes too
    pub samples: u32,
    /// Shaders may write anywhere in it
    pub is_unordered: bool,
    /// Room for smaller sizes, down to one pixel
    pub has_mips: bool,
    /// Samples at the places that all graphics cards have in common
    pub is_standard_pattern: bool,
    /// Whether the graphics card has Direct3D 11.0
    pub is_level_11: bool,
}
/// `XrRsTarget`: the begin of `CRT`
#[repr(C)]
pub struct Target {
    pub surface: Object,
    pub colours: Object,
    pub depth: Object,
    pub unordered: Object,
}
/// Formats of Direct3D 9 for depth: D24X8, D24S8, D15S1, D16, D16_LOCKABLE, D32F_LOCKABLE and "DF24"
fn is_depth(format: u32) -> bool {
    matches!(format, 77 | 75 | 73 | 80 | 70 | 82) || format == u32::from_le_bytes(*b"DF24")
}
impl Ask {
    fn form(&self) -> Form {
        let (samples, has_mips) = if self.samples == u32::MAX { (1, true) } else { (self.samples, self.has_mips) };
        let is_depth = is_depth(self.format);
        Form {
            size: [self.width, self.height, 1],
            mips: !(has_mips && !is_depth && samples == 1) as u32, // 0: all
            format: if self.format == 75 { 44 } else { picture_format(self.format) },
            samples,
            is_target: !is_depth,
            is_depth,
            is_written: self.is_unordered && !is_depth && samples == 1,
            is_seen: !(is_depth && samples > 1),
            ..Form::FLAT
        }
    }
}

/// `XrRsPictureKind`: pictures that the engine fills itself
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Written anew for each picture of the film
    Film,
    /// One of an animated picture, never changed
    Animated,
    Noise,
    /// With all smaller sizes, filled later
    NoiseMips,
    /// Of numbers with a point
    Directions,
    /// One byte a pixel, for smoke
    SmokeNoise,
}
/// Its format, and the bytes of a pixel
fn format(kind: Kind) -> (u32, usize) {
    match kind {
        Kind::Film | Kind::Animated => (28, 4),
        Kind::Noise | Kind::NoiseMips => (31, 4), // R8G8B8A8_SNORM
        Kind::Directions => (2, 16),
        Kind::SmokeNoise => (61, 1),
    }
}

/// The answer, and the thing if there is one
pub unsafe fn make(form: Form, data: &[Pixels], to: &mut Object) -> Answer {
    *to = null_mut();
    match Picture::new(form, data) {
        Ok(new) => {
            *to = thing::new(Body::Picture(new));
            0
        }
        Err(e) => {
            super::pipelines::refused(&format!("{e}, a picture: {form:?}"));
            e.code().0
        }
    }
}
/// Null if there is none
pub fn of_view(view: Option<View>) -> Object {
    view.map_or(null_mut(), |v| thing::new(Body::View(v)))
}

/// Makes a picture to draw into, and its views.
/// # Safety
/// The graphics card is there, for all of these. What is in `to` before is not released.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_target(_device: Device1, ask: &Ask, to: &mut Target) -> Answer {
    *to = Target { surface: null_mut(), colours: null_mut(), depth: null_mut(), unordered: null_mut() };
    let form = ask.form();
    let answer = make(form, &[], &mut to.surface);
    if answer < 0 {
        return answer;
    }
    if form.is_depth {
        to.depth = of_view(picture::depth(to.surface));
    } else {
        to.colours = of_view(picture::target(to.surface));
    }
    if form.is_written {
        to.unordered = of_view(picture::written(to.surface));
    }
    0
}
/// `data`: may be null. `seen`: null, or where the view for shaders goes.
/// # Safety
/// `data` has `height` rows.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_picture(_device: Device1, kind: Kind, width: u32, height: u32, data: *const u8, to: &mut Object, seen: Option<&mut Object>) -> Answer {
    let (format, bytes) = format(kind);
    let form = Form { size: [width, height, 1], mips: (kind != Kind::NoiseMips) as u32, format, is_target: kind == Kind::NoiseMips, ..Form::FLAT };
    let pixels = Pixels { data, row: width as usize * bytes, slice: 0 };
    let answer = make(form, if data.is_null() { &[] } else { core::slice::from_ref(&pixels) }, to);
    if let (0.., Some(seen)) = (answer, seen) {
        *seen = of_view(picture::seen(*to));
    }
    answer
}
/// How materials reflect light
/// # Safety
/// `data` has two bytes for each point.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_materials(_device: Device1, width: u32, height: u32, depth: u32, data: *const u16, to: &mut Object) -> Answer {
    let form = Form { size: [width, height, depth], is_deep: true, format: 49, ..Form::FLAT }; // R8G8_UNORM
    make(form, &[Pixels { data: data.cast(), row: width as usize * 2, slice: (width * height * 2) as usize }], to)
}

/// `CGIFAnimationPlayer::Frame`
#[repr(C)]
pub struct Frame {
    pub surface: Object,
    pub seen: Object,
    /// Milliseconds that it is shown
    pub delay: u32,
}
/// Where an animated picture is
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AnimatedTime {
    pub frame: u32,
    /// Milliseconds this frame has been shown
    pub shown: u32,
    pub last: u32,
}
/// After a long pause it does not run through all that was missed.
const MOST_SKIPPED: u32 = 10;
/// Whether another frame is shown now
/// # Safety
/// `frames` must have `count`, and `time.frame` be one of them.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_card_animate(frames: *const Frame, count: u32, now: u32, time: &mut AnimatedTime) -> bool {
    let frames = core::slice::from_raw_parts(frames, count as usize);
    time.shown = time.shown.wrapping_add(now.wrapping_sub(time.last));
    time.last = now;
    let mut delay = frames[time.frame as usize].delay;
    if time.shown < delay {
        return false;
    }
    let mut skipped = 0;
    loop {
        time.shown -= delay;
        time.frame = if time.frame + 1 == count { 0 } else { time.frame + 1 };
        delay = frames[time.frame as usize].delay;
        if skipped == MOST_SKIPPED {
            time.shown = 0;
            return true;
        }
        skipped += 1;
        if time.shown < delay {
            return true;
        }
    }
}
