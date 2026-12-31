//! What mutants read from their configs. From `CBaseMonster::Load`, `PostLoad` and `settings_read`, the `Load` of
//! each kind, `CControlJump`, `CControlRunAttack`, `CMeleeChecker`, `monster_aura`, `anti_aim_ability` and the
//! abilities of the poltergeist.
//!
//! Each struct is one of `src/xrGame/ai/monsters/mutant_settings.h`, a part of the class whose settings it has.

use crate::game_sound::item;
use super::control::VelocityParam;
use crate::math::{Vec3, PI};
use crate::num;
use crate::shooting::item_count;
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::ptr::null;

/// A value from the text of a line
pub(crate) trait Value {
    fn parse(text: &CStr) -> Self;
}

impl Value for f32 {
    fn parse(text: &CStr) -> f32 {
        num::atof(text.to_bytes()) as f32
    }
}

impl Value for i32 {
    fn parse(text: &CStr) -> i32 {
        num::atoi(text.to_bytes())
    }
}

impl Value for u32 {
    fn parse(text: &CStr) -> u32 {
        i32::parse(text) as u32
    }
}

impl Value for u8 {
    fn parse(text: &CStr) -> u8 {
        i32::parse(text) as u8
    }
}

impl Value for bool {
    /// `r_bool`
    fn parse(text: &CStr) -> bool {
        ["on", "yes", "true", "1"].iter().any(|yes| text.to_bytes().eq_ignore_ascii_case(yes.as_bytes()))
    }
}

impl<const N: usize> Value for [f32; N] {
    /// `r_fvector3` and the like
    fn parse(text: &CStr) -> Self {
        let mut v = [0.0; N];
        num::scan_floats(text.to_bytes(), &mut v);
        v
    }
}

/// A name, which the file keeps. Null if nothing is there.
pub(super) type Name = *const c_char;

impl Value for Name {
    fn parse(text: &CStr) -> Name {
        if text.is_empty() { null() } else { text.as_ptr() }
    }
}

pub(crate) fn needed<T: Value>(from: &Section, key: &CStr) -> T {
    T::parse(from.ask_text(key, true).unwrap_or_default())
}

pub(crate) fn if_there<T: Value>(from: &Section, key: &CStr) -> Option<T> {
    from.ask_text(key, false).map(T::parse)
}

/// The settings of one part of a mutant
pub(super) trait Settings {
    fn read(from: &Section) -> Self;
}

/// `name: Type = key` for a line that must be there, `= key, or value` for one that need not, `=> function` for
/// what several lines are read for.
macro_rules! settings {
    ($($(#[$about:meta])* $settings:ident { $($(#[$what:meta])* $name:ident: $type:ty $(= $key:literal $(, or $usual:expr)?)? $(=> $read:expr)?;)* })*) => {$(
        $(#[$about])*
        #[repr(C)]
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $settings { $($(#[$what])* pub $name: $type,)* }

        impl Settings for $settings {
            fn read(from: &Section) -> Self {
                Self { $($name: settings!(from $(, $key $(, $usual)?)? $(=> $read)?),)* }
            }
        }
    )*};
    ($from:ident => $read:expr) => { $read($from) };
    ($from:ident, $key:literal) => { needed($from, $key) };
    ($from:ident, $key:literal, $usual:expr) => { if_there($from, $key).unwrap_or($usual) };
}

/// `SMutantEffect`: what the player sees and how the camera shakes
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    duality: [f32; 2],
    gray: f32,
    blur: f32,
    noise_intensity: f32,
    noise_grain: f32,
    noise_fps: f32,
    color_base: [f32; 3],
    color_gray: [f32; 3],
    color_add: [f32; 3],
    time: f32,
    time_attack: f32,
    time_release: f32,
    shake_time: f32,
    shake_amplitude: f32,
    shake_periods: f32,
    shake_power: f32,
}

impl Effect {
    /// `ppi`: how the picture is to look
    pub(super) fn picture(&self) -> crate::camera::Effect {
        crate::camera::Effect {
            blur: self.blur,
            gray: self.gray,
            duality: self.duality,
            noise: [self.noise_intensity, self.noise_grain, self.noise_fps],
            color_base: self.color_base,
            color_gray: self.color_gray,
            color_add: self.color_add,
            ..Default::default()
        }
    }

    /// How long it takes, how long it grows, and how long it fades
    pub(super) fn lengths(&self) -> [f32; 3] {
        [self.time, self.time_attack, self.time_release]
    }

    /// How long the camera shakes, how far, how often and how strongly
    pub(super) fn shake(&self) -> [f32; 4] {
        [self.shake_time, self.shake_amplitude, self.shake_periods, self.shake_power]
    }

    /// `SPPInfo::SPPInfo`
    const NONE: Effect = Effect {
        duality: [0.0; 2],
        gray: 0.0,
        blur: 0.0,
        noise_intensity: 0.0,
        noise_grain: 1.0,
        noise_fps: 10.0,
        color_base: [0.5; 3],
        color_gray: [0.333; 3],
        color_add: [0.0; 3],
        time: 0.0,
        time_attack: 0.0,
        time_release: 0.0,
        shake_time: 0.0,
        shake_amplitude: 0.0,
        shake_periods: 0.0,
        shake_power: 0.0,
    };

    fn look(&mut self) -> [(&'static CStr, &mut f32); 7] {
        let [h, v] = &mut self.duality;
        [
            (c"duality_h", h),
            (c"duality_v", v),
            (c"gray", &mut self.gray),
            (c"blur", &mut self.blur),
            (c"noise_intensity", &mut self.noise_intensity),
            (c"noise_grain", &mut self.noise_grain),
            (c"noise_fps", &mut self.noise_fps),
        ]
    }

    fn colors(&mut self) -> [(&'static CStr, &mut [f32; 3]); 3] {
        [(c"color_base", &mut self.color_base), (c"color_gray", &mut self.color_gray), (c"color_add", &mut self.color_add)]
    }

    fn times(&mut self) -> [(&'static CStr, &mut f32); 3] {
        [(c"time", &mut self.time), (c"time_attack", &mut self.time_attack), (c"time_release", &mut self.time_release)]
    }

    fn shakes(&mut self) -> [(&'static CStr, &mut f32); 4] {
        [
            (c"ce_time", &mut self.shake_time),
            (c"ce_amplitude", &mut self.shake_amplitude),
            (c"ce_period_number", &mut self.shake_periods),
            (c"ce_power", &mut self.shake_power),
        ]
    }

    /// The section that a line names, all of it needed
    fn read_look<'a>(from: &Section<'a>, line: &CStr) -> (Effect, Section<'a>) {
        let from = from.other(from.ask_text(line, true).unwrap_or_default());
        let mut effect = Effect::NONE;
        for (key, to) in effect.look() {
            *to = needed(&from, key);
        }
        for (key, to) in effect.colors() {
            num::scan_floats(from.text(key), to);
        }
        (effect, from)
    }

    fn read_timed<'a>(from: &Section<'a>, line: &CStr) -> (Effect, Section<'a>) {
        let (mut effect, from) = Effect::read_look(from, line);
        for (key, to) in effect.times() {
            *to = needed(&from, key);
        }
        (effect, from)
    }

    /// `load_effector`
    fn read(from: &Section, line: &CStr) -> Effect {
        let (mut effect, from) = Effect::read_timed(from, line);
        for (key, to) in effect.shakes() {
            *to = needed(&from, key);
        }
        effect
    }
}

/// `_GetItem` with `atof`
fn number(text: &[u8], index: usize, size: usize) -> f32 {
    num::atof(item(text, index, size)) as f32
}

/// `read_distance`
fn distances(from: &Section, key: &CStr) -> [f32; 2] {
    let text = from.text(key);
    [number(text, 0, 128), number(text, 1, 128)]
}

/// `read_delay`: a lone number is the longest
fn delays(from: &Section, key: &CStr) -> [u32; 2] {
    let text = from.text(key);
    if item_count(text) == 2 {
        [0, 1].map(|i| num::atoi(item(text, i, 128)) as u32)
    } else {
        [0, num::atoi(text) as u32]
    }
}

/// `SMonsterSettings`: what the spawn of a single mutant can change
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Changeable {
    pub(super) corpse_distance: f32,
    pub(super) damaged_below: f32,
    pub(super) idle_sound_delay: u32,
    pub(super) eat_sound_delay: u32,
    pub(super) attack_sound_delay: u32,
    pub(super) distant_sound_delay: u32,
    pub(super) distant_sound_range: f32,
    pub(super) loud_from: f32,
    pub(super) eat_often: f32,
    eat_slice: f32,
    pub(super) eat_slice_weight: f32,
    pub(super) hears_until: f32,
    attack_effect: Effect,
}

impl Changeable {
    /// `settings_read`. Of a spawn that changes a mutant, only what is there counts.
    pub(super) fn change(&mut self, from: &Section, all: bool) {
        fn take<T: Value>(from: &Section, key: &CStr, all: bool, to: &mut T) {
            if let Some(text) = from.ask_text(key, all) {
                *to = T::parse(text);
            }
        }
        for (key, to) in [
            (c"SoundThreshold", &mut self.loud_from),
            (c"distance_to_corpse", &mut self.corpse_distance),
            (c"DamagedThreshold", &mut self.damaged_below),
            (c"distant_idle_sound_range", &mut self.distant_sound_range),
            (c"eat_freq", &mut self.eat_often),
            (c"eat_slice", &mut self.eat_slice),
            (c"eat_slice_weight", &mut self.eat_slice_weight),
            (c"max_hear_dist", &mut self.hears_until),
        ] {
            take(from, key, all, to);
        }
        for (key, to) in [
            (c"idle_sound_delay", &mut self.idle_sound_delay),
            (c"eat_sound_delay", &mut self.eat_sound_delay),
            (c"attack_sound_delay", &mut self.attack_sound_delay),
            (c"distant_idle_sound_delay", &mut self.distant_sound_delay),
        ] {
            take(from, key, all, to);
        }
        let Some(name) = from.ask_name(c"attack_effector", false) else { return };
        let (from, effect) = (from.other(name), &mut self.attack_effect);
        for (key, to) in effect.look() {
            take(&from, key, all, to);
        }
        for (key, to) in effect.colors() {
            if let Some(text) = from.ask_text(key, false) {
                num::scan_floats(text.to_bytes(), to);
            }
        }
        for (key, to) in effect.times() {
            take(&from, key, all, to);
        }
        for (key, to) in effect.shakes() {
            take(&from, key, all, to);
        }
    }
}

impl Settings for Changeable {
    fn read(from: &Section) -> Self {
        let mut new = Changeable {
            corpse_distance: 0.0,
            damaged_below: 0.0,
            idle_sound_delay: 0,
            eat_sound_delay: 0,
            attack_sound_delay: 0,
            distant_sound_delay: 0,
            distant_sound_range: 0.0,
            loud_from: 0.0,
            eat_often: 0.0,
            eat_slice: 0.0,
            eat_slice_weight: 0.0,
            hears_until: 0.0,
            attack_effect: Effect::NONE,
        };
        new.change(from, true);
        new
    }
}

settings! {
    /// `SMeleeReach`: from how near a mutant strikes
    Reach {
        usual: f32 = c"MinAttackDist";
        farthest: f32 = c"MaxAttackDist";
        nearest: f32 = c"as_min_dist";
        step: f32 = c"as_step";
    }

    /// `SMorale`
    Morale {
        hit: f32 = c"Morale_Hit_Quant";
        strike: f32 = c"Morale_Attack_Success_Quant";
        speed: f32 = c"Morale_Stable_Speed";
        despondent_below: f32 = c"Morale_Despondent_Threashold";
    }

    /// `SMutantSettings`: what every mutant has
    Mutant {
        head_bone: Name = c"bone_head", or c"bip01_head".as_ptr();
        left_eye_bone: Name = c"bone_eye_left", or null();
        right_eye_bone: Name = c"bone_eye_right", or null();
        health: u32 = c"Health";
        rank: i32 = c"rank", or 0;
        melee_rotation_factor: f32 = c"Melee_Rotation_Factor", or 1.5;
        feels_who_hit: f32 = c"feel_enemy_who_just_hit_max_distance", or 20.0;
        feels_enemy: f32 = c"feel_enemy_max_distance", or 3.0;
        feels_noise: f32 = c"feel_enemy_who_made_sound_max_distance", or 49.0;
        separate_factor: f32 = c"separate_factor", or 0.0;
        separate_range: f32 = c"separate_range", or 0.0;
        armor: [f32; 2] => armor;
        berserk_always: bool = c"berserk_always", or false;
    }

    /// `SMutantParts`: for the objects that a mutant is made of
    Parts {
        anomaly_radius: f32 = c"Anomaly_Detect_Radius", or 15.0;
        anomaly_time: u32 = c"Anomaly_Detect_Time_Remember", or 30_000;
        reach: Reach => Reach::read;
        morale: Morale => Morale::read;
        auras: [Aura; 4] => Aura::all;
    }

    /// `SMutantLateSettings`: what is read when the kind of mutant is done
    Late {
        rush: Rush => Rush::read;
        defence: Defence => Defence::read;
    }

    /// `SAttackOnMove`
    Rush {
        enabled: bool = c"aom_enabled", or false;
        longest: f32 = c"aom_max_go_close_time", or 8.0;
        far_radius: f32 = c"aom_far_radius", or 9.0;
        prepare_radius: f32 = c"aom_prepare_radius", or 7.0;
        prepare_time: f32 = c"aom_prepare_time", or 0.0;
        attack_radius: f32 = c"aom_attack_radius", or 0.6;
        side_period: f32 = c"aom_update_side_period", or 4000.0;
        prediction: f32 = c"aom_prediction_factor", or 1.3;
        left: Name = c"aom_animation_left", or c"stand_attack_run_".as_ptr();
        right: Name = c"aom_animation_right", or c"stand_attack_run_".as_ptr();
    }

    /// `SAntiAim`: a mutant that defends itself when it is aimed at
    Defence {
        effects: Name = c"anti_aim_effectors", or null();
        animation: Name = c"anti_aim_animation", or c"stand_attack_".as_ptr();
        timeout: f32 = c"anti_aim_timeout", or 5.0;
        max_angle: f32 = c"anti_aim_max_angle", or 0.5;
        gain: f32 = c"anti_aim_detection_gain_speed", or 1.0;
        loss: f32 = c"anti_aim_detection_loose_speed", or 0.1;
        has: bool => |from: &Section| from.ask_text(c"anti_aim_effectors", false).is_some();
    }

    /// `SJumpSettings`
    Jump {
        delay_after: u32 = c"jump_delay";
        factor: f32 = c"jump_factor";
        ground_range: f32 = c"jump_ground_trace_range";
        hit_range: f32 = c"jump_hit_trace_range";
        line_distance: f32 = c"jump_build_line_distance";
        min_distance: f32 = c"jump_min_distance";
        max_distance: f32 = c"jump_max_distance";
        max_angle: f32 = c"jump_max_angle";
        max_height: f32 = c"jump_max_height";
        aim: f32 = c"jump_auto_aim_factor", or 0.0;
    }

    /// `SRunAttackSettings`
    RunAttack {
        distance: [f32; 2] => |from| distances(from, c"Run_Attack_Dist");
        delay: [u32; 2] => |from| delays(from, c"Run_Attack_Delay");
    }

    /// `SBoarSettings`
    Boar {
        is_friendly: bool => |from: &Section| from.ask_text(c"is_friendly", false).is_some();
    }

    /// `SAcceleration`
    Acceleration {
        calm: f32 = c"Accel_Calm";
        aggressive: f32 = c"Accel_Aggressive";
    }

    /// `SBloodsuckerSettings`
    Bloodsucker {
        invisible_speed: f32 = c"Velocity_Invisible_Linear";
        invisible_turn: f32 = c"Velocity_Invisible_Angular";
        vampire_delay: u32 = c"Vampire_Delay";
        vampire_want: f32 = c"Vampire_Want_Speed";
        vampire_wound: f32 = c"Vampire_Wound";
        vampire_gain: f32 = c"Vampire_GainHealth", or 0.5;
        vampire_distance: f32 = c"Vampire_Distance", or 1.0;
        vampire_hits: u32 = c"Vampire_Sufficient_Hits", or 5;
        critical_hit: f32 = c"critical_hit_chance", or 0.25;
        visibility_delay: u32 = c"visibility_state_change_min_delay", or 1000;
        full_visibility: f32 = c"full_visibility_radius", or 5.0;
        partial_visibility: f32 = c"partial_visibility_radius", or 10.0;
        predator_visual: Name = c"Predator_Visual";
        invisible_particles: Name = c"Particle_Invisible";
        vampire_effect: Effect => |from| Effect::read_look(from, c"vampire_effector").0;
        ignores_collision_hits: bool => |from: &Section| from.ask_text(c"collision_hit_off", false).is_some();
        is_friendly: bool => |from: &Section| from.ask_text(c"is_friendly", false).is_some();
        has_no_fx: bool => |from: &Section| from.ask_text(c"is_no_fx", false).is_some();
    }

    /// `SBurerGravi`
    Gravi {
        speed: f32 = c"Gravi_Speed";
        cooldown: u32 = c"Gravi_Cooldown";
        min_dist: f32 = c"Gravi_MinDist";
        max_dist: f32 = c"Gravi_MaxDist";
        step: f32 = c"Gravi_Step";
        time_to_hold: u32 = c"Gravi_Time_To_Hold";
        radius: f32 = c"Gravi_Radius";
        impulse_to_objects: f32 = c"Gravi_Impulse_To_Objects";
        impulse_to_enemy: f32 = c"Gravi_Impulse_To_Enemy";
        hit_power: f32 = c"Gravi_Hit_Power";
    }

    /// `SBurerSettings`
    Burer {
        wave_particles: Name = c"Particle_Gravi_Wave";
        prepare_particles: Name = c"Particle_Gravi_Prepare";
        thing_particles: Name = c"Particle_Tele_Object";
        shield_particles: Name = c"Particle_Shield";
        shield_kept_particles: Name = c"shield_keep_particle", or null();
        wave_sound: Name = c"sound_gravi_wave";
        hold_sound: Name = c"sound_tele_hold";
        throw_sound: Name = c"sound_tele_throw";
        most_things: u32 = c"Tele_Max_Handled_Objects";
        hold_time: u32 = c"Tele_Time_To_Hold";
        longest: u32 = c"Tele_Max_Time", or 10_000;
        min_mass: f32 = c"Tele_Object_Min_Mass";
        max_mass: f32 = c"Tele_Object_Max_Mass";
        find_radius: f32 = c"Tele_Find_Radius";
        min_distance: f32 = c"tele_min_distance", or 8.0;
        max_distance: f32 = c"tele_max_distance", or 30.0;
        raise_speed: f32 = c"tele_raise_speed", or 5.0;
        fly_speed: f32 = c"tele_fly_velocity", or 30.0;
        thing_height: f32 = c"tele_object_height", or 2.0;
        weight_to_stamina_hit: f32 = c"weight_to_stamina_hit", or 0.02;
        weapon_drop_stamina: f32 = c"weapon_drop_stamina_k", or 3.0;
        runaway_distance: f32 = c"runaway_distance", or 6.0;
        normal_distance: f32 = c"normal_distance", or 12.0;
        longest_runaway: u32 = c"max_runaway_time", or 5000;
        weapon_drop_speed: f32 = c"weapon_drop_velocity", or 8.0;
        shield_cooldown: u32 = c"shield_cooldown", or 4000;
        shield_time: u32 = c"shield_time", or 3000;
        shield_kept_period: u32 = c"shield_keep_particle_period", or 1000;
        gravi: Gravi => Gravi::read;
    }

    /// `SChimeraAttack`
    Chimera {
        attack_radius: f32 = c"attack_radius", or 10.0;
        prepare_jump_timeout: u32 = c"prepare_jump_timeout", or 2000;
        attack_jump_timeout: u32 = c"attack_jump_timeout", or 1000;
        stealth_timeout: u32 = c"stealth_timeout", or 2000;
        force_attack_distance: f32 = c"force_attack_distance", or 8.0;
        attack_jumps: u32 = c"num_attack_jumps", or 4;
        prepare_jumps: u32 = c"num_prepare_jumps", or 2;
    }

    /// `SControllerSettings`
    Controller {
        start_sound: Name = c"sound_control_start";
        hit_sound: Name = c"sound_control_hit";
        hit_particles: Name = c"Control_Hit";
        friends: Name = c"Friend_Community_Overrides";
        tube_damage: f32 = c"tube_damage";
        tube_see_time: u32 = c"tube_condition_see_duration", or 50;
        tube_delay: u32 = c"tube_condition_min_delay", or 10_000;
        tube_distance: f32 = c"tube_condition_min_distance", or 10.0;
        stamina_hit: f32 = c"stamina_hit", or 0.2;
        most_controlled: u8 = c"Max_Controlled_Count";
        tube_at_once: bool = c"tube_at_once";
        effect: Effect => |from| Effect::read(from, c"control_effector");
    }

    /// `SGigantSettings`
    Gigant {
        step_time: f32 = c"step_effector_time";
        step_amplitude: f32 = c"step_effector_amplitude";
        step_periods: f32 = c"step_effector_period_number";
        kick_damage: f32 = c"HugeKick_Damage";
        kick_slow_down: u32 = c"HugeKick_Time_SlowDown";
        kick_particles: Name = c"HugeKick_Particles";
        hit_sound: Name = c"sound_threaten_hit";
        start_sound: Name = c"sound_threaten_start";
        distance: [f32; 2] => |from| distances(from, c"HugeKick_MinMaxDist");
        delay: [u32; 2] => |from| delays(from, c"HugeKick_MinMaxDelay");
        effect: Effect => |from| Effect::read(from, c"threaten_effector");
    }

    /// `SPoltergeistSettings`
    Poltergeist {
        invisible_speed: f32 = c"Velocity_Invisible_Linear";
        invisible_turn: f32 = c"Velocity_Invisible_Angular";
        height_speed: f32 = c"Height_Change_Velocity", or 0.5;
        height_min_time: u32 = c"Height_Change_Min_Time", or 3000;
        height_max_time: u32 = c"Height_Change_Max_Time", or 10_000;
        height_min: f32 = c"Height_Min", or 0.4;
        height_max: f32 = c"Height_Max", or 2.0;
        fly_around_level: f32 = c"detection_fly_around_level", or 5.0;
        fly_around_distance: f32 = c"detection_fly_around_distance", or 15.0;
        fly_around_time: f32 = c"detection_fly_around_change_direction_time", or 7.0;
        near_factor: f32 = c"detection_near_range_factor", or 2.0;
        far_factor: f32 = c"detection_far_range_factor", or 1.0;
        far_range: f32 = c"detection_far_range", or 20.0;
        speed_factor: f32 = c"detection_speed_factor", or 1.0;
        loose_speed: f32 = c"detection_loose_speed", or 5.0;
        success_level: f32 = c"detection_success_level", or 4.0;
        max_level: f32 = c"detection_max_level", or 100.0;
        effect_name: Name = c"detection_pp_effector_name", or null();
        burns: bool => |from: &Section| from.text(c"type") == b"flamer";
    }

    /// `SEnergySettings`: of a poltergeist that hides
    Energy {
        restore_speed: f32 = c"Invisible_Energy_Restore_Velocity";
        decline_speed: f32 = c"Invisible_Energy_Decline_Velocity";
        critical: f32 = c"Invisible_Energy_Critical_Value";
        activate: f32 = c"Invisible_Energy_Activate_Value";
        aggressive_restore_speed: f32 = c"Invisible_Energy_Aggressive_Restore_Velocity";
    }

    /// `SGhostSettings`: of both abilities of a poltergeist
    Ghost {
        hidden_particles: Name = c"Particles_Hidden";
        damage_particles: Name = c"Particles_Damage";
        death_particles: Name = c"Particles_Death";
        idle_particles: Name = c"Particles_Idle";
        sound: Name = c"Sound_Idle";
    }

    /// `SFlameSettings`
    Flame {
        sound: Name = c"flame_sound";
        scan_sound: Name = c"flame_scan_sound";
        prepare_particles: Name = c"flame_particles_prepare";
        fire_particles: Name = c"flame_particles_fire";
        stop_particles: Name = c"flame_particles_stop";
        fire_delay: u32 = c"flame_fire_time_delay";
        fire_time: u32 = c"flame_fire_time_play";
        length: f32 = c"flame_length";
        hit: f32 = c"flame_hit_value";
        hit_delay: u32 = c"flame_hit_delay";
        count: u32 = c"flames_count";
        delay: u32 = c"flames_delay";
        min_distance: f32 = c"flame_min_dist";
        max_distance: f32 = c"flame_max_dist";
        min_height: f32 = c"flame_min_height";
        max_height: f32 = c"flame_max_height";
        aura_radius: f32 = c"flame_aura_radius";
        scan_radius: f32 = c"flame_scan_radius";
        scan_delay: [u32; 2] => |from| delays(from, c"flame_scan_delay_min_max");
        scan_effect: Effect => |from| Effect::read_timed(from, c"flame_scan_effector_section").0;
    }

    /// `STeleSettings`
    Tele {
        radius: f32 = c"Tele_Find_Radius", or 10.0;
        min_mass: f32 = c"Tele_Object_Min_Mass", or 40.0;
        max_mass: f32 = c"Tele_Object_Max_Mass", or 500.0;
        count: u32 = c"Tele_Object_Count", or 10;
        hold_time: u32 = c"Tele_Hold_Time", or 3000;
        wait_time: u32 = c"Tele_Wait_Time", or 3000;
        between_things: u32 = c"Tele_Delay_Between_Objects_Time", or 500;
        between_raised: u32 = c"Tele_Delay_Between_Objects_Raise_Time", or 500;
        distance: f32 = c"Tele_Distance", or 50.0;
        height: f32 = c"Tele_Object_Height", or 10.0;
        keep_time: u32 = c"Tele_Time_Object_Keep", or 10_000;
        raise_speed: f32 = c"Tele_Raise_Speed", or 3.0;
        fly_speed: f32 = c"Tele_Fly_Velocity", or 30.0;
        damage: f32 = c"Tele_Collision_Damage", or 0.5;
        hold_sound: Name = c"sound_tele_hold";
        throw_sound: Name = c"sound_tele_throw";
    }

    /// `SPseudodogSettings`
    Pseudodog {
        anger_hunger: f32 = c"anger_hunger_threshold";
        anger_loud: f32 = c"anger_loud_threshold";
    }

    /// `SPsyDogSettings`
    PsyDog {
        aura_section: Name = c"aura_effector";
        phantom_section: Name = c"phantom_section", or c"psy_dog_phantom".as_ptr();
        respawn_time: u32 => |from| if_there(from, c"Time_Phantom_Respawn").unwrap_or_else(|| needed(from, c"Time_Phantom_Appear"));
        least: u8 => |from| if_there(from, c"Min_Phantoms_Count").unwrap_or(1);
        most: u8 => |from| if_there(from, c"Phantoms_Count").unwrap_or_else(|| needed(from, c"Max_Phantoms_Count"));
    }

    /// `SPhantomSettings`
    Phantom {
        appear_particles: Name = c"particles_appear";
        disappear_particles: Name = c"particles_disappear";
        effect: Effect => |from| Effect::read(from, c"appear_effector");
    }

    /// `SZombieSettings`
    Zombie {
        rise_below: f32 = c"StartFakeDeathHealthThreshold";
        fake_deaths: u8 = c"FakeDeathCount";
    }
}

/// How well the skin protects, and what is left of a hit by another mutant
fn armor(from: &Section) -> [f32; 2] {
    let Some(name) = from.ask_text(c"protections_sect", false) else { return [0.0, 0.1] };
    let from = from.other(name);
    [if_there(&from, c"skin_armor").unwrap_or(0.0), if_there(&from, c"hit_fraction_monster").unwrap_or(0.1)]
}

impl Jump {
    /// Of one that has not read them
    pub(super) const NONE: Jump = Jump {
        delay_after: 0,
        factor: 0.0,
        ground_range: 0.0,
        hit_range: 0.0,
        line_distance: 0.0,
        min_distance: 0.0,
        max_distance: 0.0,
        max_angle: 0.0,
        max_height: 0.0,
        aim: 0.0,
    };
}

impl Acceleration {
    /// Of one that has not read them
    pub(super) const NONE: Acceleration = Acceleration { calm: 0.0, aggressive: 0.0 };
}

impl Aura {
    /// `set_params`
    pub(super) fn take(&mut self, [linear, quadratic, max_power, max_distance]: [f32; 4]) {
        self.linear.take(linear);
        self.quadratic.take(quadratic);
        self.max_power.take(max_power);
        self.max_distance.take(max_distance);
    }
}

impl Rush {
    /// `set_attack_on_move_params`: where and when. Whether it does that at all is for the config.
    pub(crate) fn take(&mut self, [longest, far_radius, prepare_radius, prepare_time, attack_radius, side_period, prediction]: [f32; 7]) {
        self.longest.take(longest);
        self.far_radius.take(far_radius);
        self.prepare_radius.take(prepare_radius);
        self.prepare_time.take(prepare_time);
        self.attack_radius.take(attack_radius);
        self.side_period.take(side_period);
        self.prediction.take(prediction);
    }
}

impl RunAttack {
    /// Of one that has not read them
    pub(super) const NONE: RunAttack = RunAttack { distance: [0.0; 2], delay: [0; 2] };
}

/// `SAuraSettings`: what harms whoever comes near
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aura {
    pub linear: f32,
    pub quadratic: f32,
    pub max_power: f32,
    pub max_distance: f32,
    pub highest_at: f32,
    pub works_for_dead: bool,
    pub enabled: bool,
    pub effect: Name,
    pub sound: Name,
    pub detector_sound: Name,
}

impl Aura {
    fn read(from: &Section, name: &str, for_dead: bool) -> Aura {
        fn ask<T: Value>(from: &Section, name: &str, line: &str) -> Option<T> {
            let mut key = [0; 32];
            key[..name.len()].copy_from_slice(name.as_bytes());
            key[name.len()..][..line.len()].copy_from_slice(line.as_bytes());
            if_there(from, CStr::from_bytes_until_nul(&key).unwrap_or_default())
        }
        let number = |line, usual| ask(from, name, line).unwrap_or(usual);
        let text = |line| ask(from, name, line).unwrap_or(null());
        let mut aura = Aura {
            linear: number("_linear_factor", 0.0),
            quadratic: number("_quadratic_factor", 0.0),
            max_power: number("_max_power", 0.0),
            max_distance: number("_max_distance", 0.0),
            highest_at: number("_pp_highest_at", 1.0),
            works_for_dead: ask(from, name, "_enable_for_dead").unwrap_or(for_dead),
            enabled: false,
            effect: text("_pp_effector_name"),
            sound: text("_sound"),
            detector_sound: text("_detect_sound"),
        };
        aura.enabled = aura.max_power != 0.0 || aura.max_distance != 0.0 || [aura.effect, aura.sound, aura.detector_sound].iter().any(|n| !n.is_null());
        aura
    }

    fn all(from: &Section) -> [Aura; 4] {
        [("psy", false), ("radiation", true), ("fire", false), ("base", false)].map(|(name, for_dead)| Aura::read(from, name, for_dead))
    }
}

/// `SDogSettings`: times in seconds in the config, in milliseconds here
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dog {
    pub(super) anim_factor: u32,
    pub(super) corpse_use_timeout: u32,
    pub(super) min_sleep_time: u32,
    pub(super) min_life_time: u32,
    pub(super) drive_out_time: u32,
    pub(super) min_move_dist: u32,
    pub(super) max_move_dist: u32,
}

impl Settings for Dog {
    fn read(from: &Section) -> Dog {
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        let time = |key, usual| if_there(from, key).map_or(usual, |seconds: u32| seconds.wrapping_mul(1000));
        let mut dog = Dog {
            anim_factor: number(c"anim_factor", 50),
            corpse_use_timeout: time(c"corpse_use_timeout", 5000),
            min_sleep_time: time(c"min_sleep_time", 5000),
            min_life_time: time(c"min_life_time", 10_000),
            drive_out_time: time(c"drive_out_time", 10_000),
            min_move_dist: number(c"min_move_dist", 5),
            max_move_dist: number(c"max_move_dist", 7),
        };
        if dog.max_move_dist < dog.min_move_dist {
            (dog.min_move_dist, dog.max_move_dist) = (5, 7);
        }
        dog
    }
}

/// An angle in degrees, that is counted in radians here
fn angle(from: &Section, key: &CStr) -> f32 {
    needed::<f32>(from, key) / 180.0 * PI
}

settings! {
    /// `SRatSettings`
    #[derive(Default)]
    Rat {
        restless: f32 = c"ChangeActiveStateProbability";
        /// How often one that is not active thinks
        passive_min: u32 = c"PassiveScheduleMin";
        passive_max: u32 = c"PassiveScheduleMax";
        /// Where the time begins of when it was startled
        recoiled: u32 = c"LostRecoilTime";
        under_fire: f32 = c"UnderFireDistance";
        retreat_time: u32 = c"RetreatTime";
        retreat: f32 = c"RetreatDistance";
        stable: f32 = c"StableDistance";
        turn_calm: f32 = c"AngleSpeed";
        goal_delta: f32 = c"GoalChangeDelta";
        goal_variation: Vec3 => |from: &Section| {
            let mut to = [0.0; 3];
            num::scan_floats(from.text(c"GoalVariation"), &mut to);
            Vec3::new(to[0], to[1], to[2])
        };
        /// How long the choice between attack and flight counts
        choice_time: u32 = c"ActionRefreshRate";
        sound_threshold: f32 = c"SoundThreshold";
        eats_members: bool = c"EatMemberCorpses";
        is_cannibal: bool = c"Cannibalism";
        corpse_interval: u32 = c"EatCorpseInterval";
        // How fast it turns at which speed
        turn_still: f32 => |from: &Section| angle(from, c"AngularStandSpeed");
        turn_slow: f32 => |from: &Section| angle(from, c"AngularMinSpeed");
        turn_fast: f32 => |from: &Section| angle(from, c"AngularMaxSpeed");
        turn_attack: f32 => |from: &Section| angle(from, c"AngularAttackSpeed");
    }
}

/// A setting that a script changes. A number below 0 leaves it as it is.
pub(super) trait FromScript {
    fn take(&mut self, given: f32);
}

impl FromScript for f32 {
    fn take(&mut self, given: f32) {
        if given >= 0.0 {
            *self = given;
        }
    }
}

impl FromScript for u32 {
    /// Milliseconds. More than 64 bits can hold is 0, as `cvttss2si` has it.
    fn take(&mut self, given: f32) {
        if given >= 0.0 {
            *self = if given < 9_223_372_036_854_775_808.0 { given as u64 as u32 } else { 0 };
        }
    }
}

/// How many. Below 0 leaves it as it is.
pub(super) fn take_count(to: &mut u32, given: i32) {
    if given >= 0 {
        *to = given as u32;
    }
}

/// Changes some of the settings that a mutant has.
pub(super) fn change<T: Copy>(settings: &core::cell::Cell<T>, by: impl FnOnce(&mut T)) {
    let mut new = settings.get();
    by(&mut new);
    settings.set(new);
}

/// Which struct is wanted (`EMutantSettings`)
#[repr(u32)]
#[derive(Clone, Copy, Debug)]
pub enum Which {
    Changeable,
    Mutant,
    Parts,
    Late,
    Jump,
    RunAttack,
    Acceleration,
    Bloodsucker,
    Burer,
    Chimera,
    Controller,
    Gigant,
    Poltergeist,
    Energy,
    Ghost,
    Flame,
    Tele,
    Pseudodog,
    PsyDog,
    Phantom,
    Zombie,
    Dog,
    Boar,
    Rat,
}

/// `SVelocityParam::Load`. None if there is no such line and it is not `needed`.
pub fn read_velocity(from: &Section, line: &CStr, needed: bool) -> Option<VelocityParam> {
    let text = from.ask_text(line, needed)?;
    let [linear, angular_real, angular_path, min_factor, max_factor] = [0, 1, 2, 3, 4].map(|i| number(text.to_bytes(), i, 32));
    Some(VelocityParam { linear, angular_path, angular_real, min_factor, max_factor })
}

