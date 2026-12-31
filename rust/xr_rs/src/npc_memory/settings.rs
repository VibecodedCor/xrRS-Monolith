//! How well somebody sees and hears, and how much they remember, from the configs. From the `reload` of the managers
//! of the memory and `CVisionParameters::Load`.

use super::mind::Mind;
use super::sight::Vision;
use super::sounds::Hearing;
use crate::mutants::settings::if_there;
use crate::weather_config::Section;

// What to read, the bits of `ENpcSettings`
const EYES_OF_PLAYER: u32 = 1;
const EYES: u32 = 2;
const EARS: u32 = 4;
const HITS: u32 = 8;
const IGNORED_RATING: u32 = 16;
const IGNORED_DISTANCE: u32 = 32;

fn vision(from: &Section) -> Vision {
    Vision {
        min_view_distance: from.float(c"min_view_distance"),
        max_view_distance: from.float(c"max_view_distance"),
        visibility_threshold: from.float(c"visibility_threshold"),
        always_visible_distance: from.float(c"always_visible_distance"),
        time_quant: from.float(c"time_quant"),
        decrease_value: from.float(c"decrease_value"),
        velocity_factor: from.float(c"velocity_factor"),
        transparency_threshold: from.float(c"transparency_threshold"),
        luminosity_factor: from.float(c"luminocity_factor"),
        still_visible_time: if_there(from, c"still_visible_time").unwrap_or(0),
    }
}

fn hearing(from: &Section, old: Hearing) -> Hearing {
    let perceived = from.other(from.ask_text(c"sound_perceive_section", false).unwrap_or(from.name()));
    Hearing {
        min_threshold: from.float_if(c"sound_threshold").unwrap_or(0.05),
        self_factor: from.float_if(c"self_sound_factor").unwrap_or(0.0),
        decrease_quant: if_there(from, c"self_decrease_quant").unwrap_or(250),
        decrease_factor: from.float_if(c"self_decrease_factor").unwrap_or(0.95),
        factors: [(c"weapon", 10.0), (c"item", 1.0), (c"npc", 1.0), (c"anomaly", 1.0), (c"world", 1.0)]
            .map(|(of, else_it_is)| perceived.float_if(of).unwrap_or(else_it_is)),
        ..old
    }
}

pub fn read(mind: &Mind, from: &Section, what: u32) {
    let (to, has) = (&mind.shown, |part| what & part != 0);
    if has(EYES_OF_PLAYER) {
        to.calm_vision.set(vision(from));
    }
    if has(EYES) {
        for (name, to) in [(c"vision_free_section", &to.calm_vision), (c"vision_danger_section", &to.danger_vision)] {
            to.set(vision(&from.other(from.ask_text(name, true).unwrap_or_default())));
        }
    }
    if has(EARS) {
        to.max_sounds.set(if_there(from, c"DynamicSoundsCount").unwrap_or(1));
        to.hearing.set(hearing(from, to.hearing.get()));
    }
    if has(HITS) {
        to.max_hits.set(if_there(from, c"DynamicHitCount").unwrap_or(1));
    }
    if has(IGNORED_RATING) {
        to.ignored_rating.set(from.float_if(c"ignore_monster_threshold").unwrap_or(1.0));
    }
    if has(IGNORED_DISTANCE) {
        to.ignored_distance.set(from.float_if(c"max_ignore_distance").unwrap_or(0.0));
    }
}
