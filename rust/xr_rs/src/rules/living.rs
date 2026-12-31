//! What people and monsters have in common: how they stood at a moment, critical wounds, where the eyes are and how far
//! they see. From `CustomMonster.cpp`. Blood, fire and the spots of a body are in [`crate::alive`].
//!
//! How much a hit hurts is in `hit.rs`, and what somebody sees in `npc_memory`.

use crate::core_math::class_of;
use crate::game_sound::{item, item_count};
use crate::math::scalar::{clamp, deg2rad, min};
use crate::math::{angle, Matrix, Vec3};
use crate::weather_config::Section;
use core::ffi::CStr;
use core::mem::offset_of;
use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::CString;

// ---- the past ----

/// `CCustomMonster::net_update`: how he stood at a moment.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Moment {
    pub time: u32,
    pub model_yaw: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub place: Vec3,
    pub health: f32,
}

/// What [`Moments::find`] made of a time: `XrRsMomentFound`
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// The latest moment is as good as it gets.
    Latest,
    /// No two moments are around this time.
    None,
    Between,
}

/// `CCustomMonster::NET`: the last moments that the server told of, the oldest first
#[derive(Default)]
pub struct Moments(pub VecDeque<Moment>);

impl Moments {
    /// Of `CCustomMonster::shedule_Update`: the past of which there is a newer moment before then
    pub fn forget(&mut self, before: u32) {
        let list = &mut self.0;
        while list.len() > 2 && list[1].time < before {
            list.pop_front();
        }
    }

    /// Of `CCustomMonster::UpdateCL`: how he stood at the time `now`
    pub fn find(&self, now: u32, state: &mut Moment) -> Found {
        let list = &self.0;
        match list.back() {
            Some(last) if list.len() < 2 || now > last.time => {
                *state = *last;
                return Found::Latest;
            }
            _ => {}
        }
        let around = list.iter().zip(list.iter().skip(1)).filter(|(a, b)| a.time <= now && now <= b.time).last();
        let Some((a, b)) = around else { return Found::None };
        between(state, a, b, now);
        Found::Between
    }
}

/// `net_update::lerp`: how he stood between two moments.
pub fn between(state: &mut Moment, a: &Moment, b: &Moment, now: u32) {
    let whole = b.time.wrapping_sub(a.time);
    let share = if whole != 0 { now.wrapping_sub(a.time) as f32 / whole as f32 } else { 1.0 };
    state.model_yaw = angle::lerp(a.model_yaw, b.model_yaw, share);
    state.yaw = angle::lerp(a.yaw, b.yaw, share);
    state.pitch = angle::lerp(a.pitch, b.pitch, share);
    state.place = a.place.lerp(b.place, share);
    state.health = a.health * (1.0 - share) + b.health * share;
}

// ---- the present ----

/// The plain fields of `CCustomMonster`, which it has from `SLivingPresent`
#[repr(C)]
pub struct Present {
    pub(crate) eyes: Cell<Matrix>,
    pub(crate) eye_bone: Cell<i32>,
    pub(crate) eye_fov: Cell<f32>,
    pub(crate) eye_range: Cell<f32>,
    /// He looks and thinks about it in turns.
    pub(crate) eye_stage: Cell<u32>,
    pub(crate) looked_at: Cell<u32>,
    pub(crate) eye_shift: Cell<Vec3>,
    eye_shift_yaw: Cell<f32>,

    pub(crate) speed: Cell<f32>,

    /// How long he thinks for, in seconds, and when he did last.
    pub(crate) thinks_for: Cell<f32>,
    pub(crate) thought_at: Cell<u32>,
    pub(crate) now: Cell<u32>,
    /// How long ago the picture before this one was, at most [`Present::LONG_AGO`]
    pub(crate) since_drawn: Cell<u32>,
    drawn_at: Cell<u32>,

    /// How he stands in this picture
    pub(crate) stands: Cell<Moment>,
    /// Where he was when the game last took note of it
    pub(crate) noted_place: Cell<Vec3>,

    pub(crate) is_invulnerable: Cell<bool>,
    /// Not only his place is that of the moment.
    turns: Cell<bool>,
    /// Before an animation moved him
    pub(crate) could_move: Cell<bool>,
}
const _: () = assert!(size_of::<Present>() == 176 && offset_of!(Present, speed) == 100 && offset_of!(Present, stands) == 124);

impl Present {
    const LONG_AGO: u32 = 100;

    /// Of `CCustomMonster::net_Spawn`: he has not looked anywhere yet.
    pub fn opens_eyes(&self) {
        self.eyes.set(Matrix::IDENTITY);
    }

    /// The game takes note of where he is.
    pub fn note_place(&self, place: Vec3) {
        self.noted_place.set(place);
    }

    /// Of `CCustomMonster::reinit`
    pub fn begins_again(&self, now: u32) {
        self.since_drawn.set(0);
        self.drawn_at.set(now);
        self.eye_stage.set(0);
        self.thought_at.set(u32::MAX);
        self.eye_shift.set(Vec3::ZERO);
        self.eye_shift_yaw.set(0.0);
        self.turns.set(true);
        self.could_move.set(true);
    }

    /// Of a stalker: only his place is that of the moment, until something says otherwise.
    pub(crate) fn turns_only_when_told(&self) {
        self.turns.set(false);
    }

    pub fn is_drawn(&self, now: u32) {
        self.since_drawn.set(now.wrapping_sub(self.drawn_at.get()).min(Self::LONG_AGO));
        self.drawn_at.set(now);
    }

    /// Of `CCustomMonster::UpdateCL`: puts him where he is now.
    pub fn stand(&self, form: &mut Matrix) {
        let moment = self.stands.get();
        let does_turn = self.turns.get();
        if does_turn {
            *form = Matrix::rotate_y(moment.model_yaw);
        }
        form.c = moment.place;
        if does_turn {
            *form = form.mul_43(&Matrix::from_hpb(0.0, -moment.pitch, 0.0));
        }
    }

    /// `CCustomMonster::eye_pp_s0`: where his eyes are, by how the head is turned. `ahead`: in a vehicle he looks there,
    /// wherever his head is turned to.
    pub fn moves_eyes(&self, form: &Matrix, bone: &Matrix, yaw: f32, pitch: f32, ahead: Option<Vec3>) {
        let shift_yaw = self.eye_shift_yaw.get();
        let mut eyes = match ahead {
            Some(ahead) => Matrix::from_hpb(ahead.h() + shift_yaw, ahead.p(), 0.0),
            None => Matrix::from_hpb(-yaw + shift_yaw, -pitch, 0.0),
        };
        eyes.c = form.mul_43(bone).c.add(self.eye_shift.get());
        self.eyes.set(eyes);
    }

    /// Of `CCustomMonster::eye_pp_s1`: what the eyes can see at once.
    pub fn view(&self, fov: f32, range: f32) -> Matrix {
        let eyes = self.eyes.get();
        Matrix::projection(deg2rad(fov), 1.0, 0.1, range).mul(&Matrix::camera_dir(eyes.c, eyes.k, eyes.j))
    }

    /// Of `CCustomMonster::destroy_anim_mov_ctrl`: where he looks after an animation has moved him.
    pub fn faces(&self, form: &Matrix) -> (f32, f32) {
        let (heading, pitch, _) = form.hpb();
        let (yaw, pitch) = (heading * -1.0, pitch * -1.0);
        self.stands.set(Moment { model_yaw: yaw, pitch, ..self.stands.get() });
        (yaw, pitch)
    }
}

// ---- what he is like ----

/// Who has critical wounds, and where the config says of what
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    /// Rats: their hits add up, but nobody sees it.
    Other,
    Person,
    Mutant,
}

/// The parts of a person as the config calls them. The first is wound 4 (`ECriticalWoundType`), the others follow.
const PARTS_OF_PERSON: [&CStr; 6] = [c"head", c"torso", c"hand_left", c"hand_right", c"leg_left", c"leg_right"];
const FIRST_WOUND_OF_PERSON: u32 = 4;
/// The bones of a mutant's wounds, from 0, and how it moves with each
const PARTS_OF_MUTANT: [(&CStr, &CStr); 3] = [
    (c"critical_wound_bones_head", c"critical_wound_anim_head"),
    (c"critical_wound_bones_torso", c"critical_wound_anim_torso"),
    (c"critical_wound_bones_legs", c"critical_wound_anim_legs"),
];
/// `u32(-1)`: has no critical wound now
pub(crate) const NO_WOUND: u32 = u32::MAX;

/// What hits add up to
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hurt {
    pub sum: f32,
    /// 0 before the first hit, and after a critical wound
    pub last_hit: u32,
}

/// What `CCustomMonster` kept of the config, and its critical wounds. C++ knows the first three as `SLiving`.
#[repr(C)]
pub struct Living {
    /// How bad a fight has to look for him to panic, now and by the config
    pub(crate) panic: f32,
    usual_panic: f32,
    /// The critical wound that he has, or [`NO_WOUND`]. The game asks for it while it shows it.
    pub(crate) wound: Cell<u32>,
    /// What the weather does to how far he sees
    far_plane_factor: f32,
    fog_factor: f32,
    /// The classes of anomalies that say more about a death than other things
    killers: Vec<u64>,

    /// How much is too much. Below 0: has no critical wounds.
    limit: f32,
    /// How much he gets over in a second
    recovery: f32,
    hurt: Cell<Hurt>,
    /// The wound that each bone belongs to
    parts: BTreeMap<u16, u32>,
    motions: [CString; PARTS_OF_MUTANT.len()],
}

impl Default for Living {
    fn default() -> Self {
        Self {
            panic: 0.0,
            usual_panic: 0.0,
            far_plane_factor: 1.0,
            fog_factor: 0.05,
            killers: Vec::new(),
            limit: -1.0,
            recovery: 0.0,
            hurt: Cell::default(),
            wound: Cell::new(NO_WOUND),
            parts: BTreeMap::new(),
            motions: Default::default(),
        }
    }
}

impl Living {
    /// `CCustomMonster::reload`
    pub(crate) fn read(&mut self, from: &Section) {
        let killers = from.text(c"killer_clsids");
        self.killers = (0..item_count(killers)).map(|i| class_of(item(killers, i, 16))).collect();
        self.far_plane_factor = from.float_if(c"far_plane_factor").unwrap_or(1.0);
        self.fog_factor = from.float_if(c"fog_density_factor").unwrap_or(0.05);
        self.panic = from.float(c"panic_threshold");
        self.usual_panic = self.panic;
    }

    /// `CCustomMonster::reinit`: unhurt again. `bones` tells which bones the lines of a section name. Those of an earlier life
    /// stay, and a bone belongs to the first part that names it.
    pub(crate) fn begin(&mut self, from: &Section, sort: Sort, mut bones: impl FnMut(&CStr, &mut dyn FnMut(u16))) {
        self.wound.set(NO_WOUND);
        self.hurt.set(Hurt::default());
        self.limit = from.float(c"critical_wound_threshold");
        self.recovery = from.float(c"critical_wound_decrease_quant");
        if !(self.limit >= 0.0) {
            return;
        }
        let needed = |section: &Section, key: &CStr| section.ask_text(key, true).unwrap_or_default().to_owned();
        let parts = &mut self.parts;
        let mut fill = |section: &CStr, wound: u32| bones(section, &mut |bone| _ = parts.entry(bone).or_insert(wound));
        match sort {
            Sort::Other => {}
            Sort::Person => {
                for (key, wound) in PARTS_OF_PERSON.into_iter().zip(FIRST_WOUND_OF_PERSON..) {
                    let of_parts = needed(from, c"body_parts_section_id");
                    fill(&needed(&from.other(&of_parts), key), wound);
                }
            }
            Sort::Mutant => {
                for (i, (bones, motion)) in PARTS_OF_MUTANT.into_iter().enumerate() {
                    // Without an animation it has no such wound.
                    if let Some(motion) = from.ask_text(motion, false) {
                        fill(&needed(from, bones), i as u32);
                        self.motions[i] = motion.to_owned();
                    }
                }
            }
        }
    }

    /// `is_special_killer`
    pub fn is_special_killer(&self, class: u64) -> bool {
        self.killers.contains(&class)
    }

    /// `CCustomMonster::update_range_fov`: how much of `range` is left with this weather
    pub fn sight_range(&self, range: f32, eye_range: f32, far_plane: f32, fog: f32) -> f32 {
        range * (min(self.far_plane_factor * far_plane, eye_range) / eye_range) * (1.0 / (1.0 + self.fog_factor * fog))
    }

    /// How a mutant moves with the wound that it has
    pub fn motion(&self) -> Option<&CStr> {
        self.motions.get(self.wound.get() as usize).map(CString::as_c_str)
    }

    /// Is this hit one too many? Then the sum begins again.
    pub fn is_too_much(&self, power: f32, now: u32) -> bool {
        if self.limit < 0.0 {
            return false;
        }
        let mut hurt = self.hurt.get();
        let seconds = if hurt.last_hit != 0 { now.wrapping_sub(hurt.last_hit) as f32 / 1000.0 } else { 0.0 };
        hurt.sum = clamp(hurt.sum + (power - self.recovery * seconds), 0.0, self.limit);
        hurt.last_hit = now;
        let is_too_much = !(hurt.sum < self.limit);
        self.hurt.set(if is_too_much { Hurt::default() } else { hurt });
        is_too_much
    }

    /// He has the critical wound that a hit on this bone gives. False if there is none.
    pub fn is_wounded(&self, bone: u16) -> bool {
        let Some(&wound) = self.parts.get(&bone) else { return false };
        self.wound.set(wound);
        true
    }

    /// `critically_wounded`
    pub(crate) fn has_wound(&self) -> bool {
        self.wound.get() != NO_WOUND
    }

    /// `critical_wounded_state_stop`
    pub(crate) fn end_wound(&self) {
        self.wound.set(NO_WOUND);
    }

    /// `panic_thresholds`: now, and as usual
    pub(crate) fn panics(it: *mut Living) -> *mut [f32; 2] {
        const _: () = assert!(offset_of!(Living, usual_panic) == offset_of!(Living, panic) + 4);
        // SAFETY: the two are beside each other.
        unsafe { (&raw mut (*it).panic).cast() }
    }

    /// Only for the rig
    pub fn hurt(&self) -> Hurt {
        self.hurt.get()
    }
}
