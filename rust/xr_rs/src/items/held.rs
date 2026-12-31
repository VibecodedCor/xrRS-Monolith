//! What the configs say of an item in the hands: where it is held, its bones, how it sways and gives way when it
//! shoots, and which motions it has. From `hud_item_measures::load`, `hud_sway_params::load`,
//! `player_hud_motion_container`, the lines that `player_hud::script_anim_play` reads and those of
//! `[hud_movement_layers]` (`src/xrGame/player_hud.cpp`).

use crate::game_sound::{item, item_count};
use crate::math::{scalar, Vec2, Vec3, Vec4};
use crate::mutants::settings::{if_there, needed, Value};
use crate::num;
use crate::player_hud::SwayParams;
use crate::weather_config::Section;
use core::ffi::{c_char, CStr};
use core::ops::RangeInclusive;
use std::ffi::CString;

/// Set on a wide screen: many lines have a second form for it.
pub const WIDE_ENDING: &str = "_16x9";

fn key(name: &str, wide: bool) -> CString {
    CString::new([name, if wide { WIDE_ENDING } else { "" }].concat()).unwrap_or_default()
}

fn vec3([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

fn vec4([x, y, z, w]: [f32; 4]) -> Vec4 {
    Vec4::new(x, y, z, w)
}

fn vector(from: &Section, key: &CStr) -> Vec3 {
    if_there(from, key).map_or(Vec3::ZERO, vec3)
}

fn number(from: &Section, key: &CStr, usual: f32) -> f32 {
    if_there(from, key).unwrap_or(usual)
}

fn yes(from: &Section, key: &CStr) -> bool {
    if_there(from, key).unwrap_or(false)
}

// ---- places, bones and sway ----

/// `hud_item_measures::m_prop_flags`
pub mod flag {
    pub const FIRE_POINT: u8 = 1;
    pub const FIRE_POINT_2: u8 = 1 << 1;
    pub const SHELL_POINT: u8 = 1 << 2;
    pub const WIDE: u8 = 1 << 3;
    pub const FIRE_POINT_SILENCER: u8 = 1 << 4;
}

/// Which of [`Measures::hands_offset`]
mod offset {
    pub const AIM: usize = 1;
    pub const GRENADES: usize = 2;
    pub const AIM_ALT: usize = 3;
    pub const LOWERED: usize = 4;
    pub const BASE: usize = 5;
    pub const ATTACH_BASE: usize = 6;
    pub const ATTACH_MOUNT: usize = 7;
}

/// `inertion_params`. The hands stay behind in a turn: at the hip and while aiming.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Inertion {
    pub speed: f32,
    pub speed_aim: f32,
    pub return_speed: f32,
    pub return_speed_aim: f32,
    pub least: f32,
    pub least_aim: f32,
    /// How far at most: left, right, up, down
    pub limit: Vec4,
    pub limit_aim: Vec4,
}

/// `shooting_params`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Shaking {
    pub limit: Vec4,
    pub limit_aim: Vec4,
    pub backward: Vec2,
    pub return_speed: f32,
    pub return_speed_aim: f32,
    pub least_power: f32,
    pub shakes: bool,
}

/// `hud_item_measures`. In pairs: place and turn, or at the hip and while aiming.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Measures {
    pub item_attach: [Vec3; 2],
    pub hands_attach: [Vec3; 2],
    pub hands_offset: [[Vec3; 9]; 2],
    /// Place, turn, (on, time), (limit of the camera, least angle)
    pub strafe: [[Vec3; 2]; 4],
    pub fire_point: Vec3,
    pub fire_point_2: Vec3,
    pub fire_point_silencer: Vec3,
    pub fire_direction: Vec3,
    pub shell_point: Vec3,
    pub inertion: Inertion,
    pub shaking: Shaking,
    pub freelook_z: f32,
    pub attach_scale: f32,
    pub fire_bone: u16,
    pub fire_bone_2: u16,
    pub fire_bone_silencer: u16,
    pub shell_bone: u16,
    pub flags: u8,
    pub leads_left: bool,
}

const USUAL_SPEED: f32 = 1.0;
const USUAL_RETURN_SPEED: f32 = 5.0;
const USUAL_LEAST: f32 = 0.0;
const USUAL_LEAST_AIM: f32 = 3.5;
const USUAL_LIMIT: Vec4 = Vec4::new(0.04, 0.04, 0.04, 0.02);
const USUAL_LIMIT_AIM: Vec4 = Vec4::new(0.015, 0.015, 0.01, 0.005);
const USUAL_BONE: &CStr = c"wpn_body";

impl Measures {
    /// `bone` finds one of the item's bones by name. It gets the line that names it, if a missing one is worth a
    /// warning.
    pub fn read(from: &Section, wide: bool, mut bone: impl FnMut(Option<&CStr>, &CStr) -> u16) -> Measures {
        let place = |name: &str| key(name, wide);
        let must = |name: &CStr| vec3(needed(from, name));
        let named = |line: &CStr| from.ask_text(line, false);
        let mut m = Measures::default();
        m.hands_attach = [must(&place("hands_position")), must(&place("hands_orientation"))];
        m.item_attach = [must(c"item_position"), must(c"item_orientation")];

        if let Some(name) = named(c"fire_bone") {
            m.flags |= flag::FIRE_POINT;
            m.fire_bone = bone(Some(c"fire_bone"), name);
            m.fire_point = must(c"fire_point");
            m.fire_direction = if_there(from, c"fire_direction").map_or(Vec3::new(0.0, 0.0, 1.0), vec3);
        }
        if let Some(name) = named(c"fire_bone2") {
            m.flags |= flag::FIRE_POINT_2;
            m.fire_bone_2 = bone(Some(c"fire_bone2"), name);
            m.fire_point_2 = must(c"fire_point2");
        }
        let silencer = named(c"fire_bone_silencer");
        if silencer.is_some() {
            m.flags |= flag::FIRE_POINT_SILENCER;
        }
        m.fire_bone_silencer = bone(None, silencer.or_else(|| named(c"fire_bone")).unwrap_or(USUAL_BONE));
        m.fire_point_silencer = if_there(from, c"fire_point_silencer").map_or(m.fire_point, vec3);
        if let Some(name) = named(c"shell_bone") {
            m.flags |= flag::SHELL_POINT;
            m.shell_bone = bone(Some(c"shell_bone"), name);
            m.shell_point = must(c"shell_point");
        }

        let mut offset = |which: usize, name: &str, needed: bool| {
            for (i, ending) in ["_pos", "_rot"].into_iter().enumerate() {
                let line = place(&[name, ending].concat());
                m.hands_offset[i][which] = if needed { must(&line) } else { vector(from, &line) };
            }
        };
        offset(offset::BASE, "base_hud_offset", false);
        offset(offset::AIM, "aim_hud_offset", true);
        offset(offset::GRENADES, "gl_hud_offset", true);
        offset(offset::AIM_ALT, "aim_hud_offset_alt", false);
        offset(offset::LOWERED, "lowered_hud_offset", false);
        offset(offset::ATTACH_BASE, "attach_base_hud_offset", false);
        offset(offset::ATTACH_MOUNT, "attach_mount_hud_offset", false);
        if wide {
            m.flags |= flag::WIDE;
        }

        for (i, name) in ["strafe_hud_offset", "strafe_aim_hud_offset"].into_iter().enumerate() {
            m.strafe[0][i] = vector(from, &place(&[name, "_pos"].concat()));
            m.strafe[1][i] = vector(from, &place(&[name, "_rot"].concat()));
        }
        let strafe = |on, time, limit, usual_limit, least, usual_least| {
            let on = if yes(from, on) { 1.0 } else { 0.0 };
            let camera = Vec3::new(number(from, limit, usual_limit), number(from, least, usual_least), 0.0);
            (Vec3::new(on, number(from, time, 0.5), 0.0), camera)
        };
        (m.strafe[2][0], m.strafe[3][0]) =
            strafe(c"strafe_enabled", c"strafe_transition_time", c"strafe_cam_limit_factor", 0.5, c"strafe_cam_min_angle", 0.0);
        (m.strafe[2][1], m.strafe[3][1]) = strafe(
            c"strafe_aim_enabled",
            c"strafe_aim_transition_time",
            c"strafe_cam_limit_aim_factor",
            1.0,
            c"strafe_cam_aim_min_angle",
            7.0,
        );

        m.inertion = Inertion {
            speed: number(from, c"inertion_tendto_speed", USUAL_SPEED),
            speed_aim: number(from, c"inertion_tendto_aim_speed", USUAL_SPEED),
            return_speed: number(from, c"inertion_tendto_ret_speed", USUAL_RETURN_SPEED),
            return_speed_aim: number(from, c"inertion_tendto_ret_aim_speed", USUAL_RETURN_SPEED),
            least: number(from, c"inertion_min_angle", USUAL_LEAST),
            least_aim: number(from, c"inertion_min_angle_aim", USUAL_LEAST_AIM),
            limit: if_there(from, c"inertion_offset_LRUD").map_or(USUAL_LIMIT, vec4),
            limit_aim: if_there(from, c"inertion_offset_LRUD_aim").map_or(USUAL_LIMIT_AIM, vec4),
        };
        m.shaking = Shaking {
            shakes: yes(from, c"shooting_hud_effect"),
            limit: if_there(from, c"shooting_max_LRUD").map_or(Vec4::default(), vec4),
            limit_aim: if_there(from, c"shooting_max_LRUD_aim").map_or(Vec4::default(), vec4),
            backward: if_there(from, c"shooting_backward_offset").map_or(Vec2::ZERO, |[x, y]: [f32; 2]| Vec2::new(x, y)),
            return_speed: number(from, c"shooting_ret_speed", 1.0),
            return_speed_aim: number(from, c"shooting_ret_aim_speed", 1.0),
            least_power: number(from, c"shooting_min_LRUD_power", 0.0),
        };
        m.freelook_z = number(from, c"freelook_z_offset_mul", 0.0);
        m.leads_left = yes(from, c"lh_lead_gun");
        m.attach_scale = number(from, c"attach_scale", 1.0);
        m
    }
}

/// `hud_sway_params()`
pub const USUAL_SWAY: SwayParams = SwayParams {
    speed: USUAL_SPEED,
    return_speed: USUAL_RETURN_SPEED,
    least: USUAL_LEAST,
    limit: USUAL_LIMIT,
    lean_at: Vec3::ZERO,
    lean_turn: Vec3::ZERO,
    leans: 0.0,
    lean_time: 0.5,
    camera_limit: 0.5,
    camera_least: 0.0,
};

/// How a hand sways that a script keeps up: the lines for the hip that an item has, too
pub fn sway(from: &Section, wide: bool) -> SwayParams {
    let usual = USUAL_SWAY;
    SwayParams {
        lean_at: vector(from, &key("strafe_hud_offset_pos", wide)),
        lean_turn: vector(from, &key("strafe_hud_offset_rot", wide)),
        leans: if yes(from, c"strafe_enabled") { 1.0 } else { 0.0 },
        lean_time: number(from, c"strafe_transition_time", usual.lean_time),
        camera_limit: number(from, c"strafe_cam_limit_factor", usual.camera_limit),
        camera_least: number(from, c"strafe_cam_min_angle", usual.camera_least),
        speed: number(from, c"inertion_tendto_speed", usual.speed),
        return_speed: number(from, c"inertion_tendto_ret_speed", usual.return_speed),
        least: number(from, c"inertion_min_angle", usual.least),
        limit: if_there(from, c"inertion_offset_LRUD").map_or(usual.limit, vec4),
    }
}

/// The same from what was read for an item
pub fn sway_of(m: &Measures) -> SwayParams {
    SwayParams {
        speed: m.inertion.speed,
        return_speed: m.inertion.return_speed,
        least: m.inertion.least,
        limit: m.inertion.limit,
        lean_at: m.strafe[0][0],
        lean_turn: m.strafe[1][0],
        leans: m.strafe[2][0].x,
        lean_time: m.strafe[2][0].y,
        camera_limit: m.strafe[3][0].x,
        camera_least: m.strafe[3][0].y,
    }
}

// ---- motions ----

/// `motion_descr`: one of the motions that a line gives
#[repr(C)]
pub struct Variant {
    name: *const c_char,
    /// `MotionID`
    pub id: u32,
}

impl Variant {
    pub fn name(&self) -> &CStr {
        // SAFETY: the text belongs to the same [`Motions`].
        unsafe { CStr::from_ptr(self.name) }
    }
}

/// `player_hud_motion`: a line such as `anm_reload = base motion of the hands, that of the item, speed, end`.
/// The texts belong to [`Motions`].
#[repr(C)]
pub struct Motion {
    alias: *const c_char,
    base: *const c_char,
    /// That of the item
    item: *const c_char,
    variants: *const Variant,
    count: u32,
    /// The item has a motion of its own.
    has_own: bool,
    pub speed: f32,
    end: f32,
}

/// The texts are there for as long as its [`Motions`].
impl Motion {
    /// What the item plays when the hands play this
    pub fn for_item<'a>(&'a self, own_name: &'a CStr) -> &'a CStr {
        if self.has_own { unsafe { CStr::from_ptr(self.item) } } else { own_name }
    }

    pub fn alias(&self) -> *const c_char {
        self.alias
    }

    pub fn base(&self) -> *const c_char {
        self.base
    }

    pub fn of_item(&self) -> *const c_char {
        self.item
    }

    pub fn end(&self) -> f32 {
        self.end
    }

    pub fn variants(&self) -> &[Variant] {
        unsafe { core::slice::from_raw_parts(self.variants, self.count as usize) }
    }
}

/// What the pointers of a [`Motion`] lead to
struct Kept {
    alias: CString,
    _names: Vec<CString>,
    _variants: Box<[Variant]>,
}

/// `player_hud_motion_container`: the motions that a section has, in the order of its lines
#[derive(Default)]
pub struct Motions {
    list: Vec<Motion>,
    kept: Vec<Kept>,
}

/// As many as the text buffers of the engine take
const LONGEST: usize = 512;
/// With numbers behind their names, next to the one without
const MOST_VARIANTS: u32 = 8;

fn text(bytes: &[u8]) -> CString {
    CString::new(bytes).unwrap_or_default()
}

impl Motions {
    pub fn clear(&mut self) {
        *self = Motions::default();
    }

    pub fn list(&self) -> &[Motion] {
        &self.list
    }

    /// One line of the section. `find` finds a motion of the hands by name.
    pub fn line(&mut self, alias: &CStr, line: &CStr, find: impl FnMut(&CStr) -> Option<u32>) {
        if !alias.to_bytes().starts_with(b"anm_") {
            return;
        }
        let line = line.to_bytes();
        let count = item_count(line);
        let part = |i| item(line, i, LONGEST);
        let (base, of_item) = if count == 1 { (line, line) } else { (part(0), part(1)) };
        let speed = if count == 1 || count == 2 { 1.0 } else { num::atof(part(2)) as f32 };
        let end = if count >= 4 { num::atof(part(3)) as f32 } else { 0.0 };

        self.take(alias, [base, of_item], 0..=MOST_VARIANTS, [speed, end], find);
    }

    /// `load_single_motion`: one that a script gives: of the hands and of the item. False if the name is taken
    pub fn add(&mut self, alias: &CStr, [base, of_item]: [&CStr; 2], find: impl FnMut(&CStr) -> Option<u32>) -> bool {
        let is_new = self.find(alias).is_none();
        if is_new {
            self.take(alias, [base.to_bytes(), of_item.to_bytes()], 0..=0, [1.0, 0.0], find);
        }
        is_new
    }

    fn take(&mut self, alias: &CStr, [base, of_item]: [&[u8]; 2], numbers: RangeInclusive<u32>, [speed, end]: [f32; 2], mut find: impl FnMut(&CStr) -> Option<u32>) {
        let mut names = Vec::new();
        let mut variants = Vec::new();
        for i in numbers {
            let mut name = base.to_vec();
            if i > 0 {
                name.extend(i.to_string().bytes());
            }
            let name = text(&name);
            // Without the plain one the hands hang down, under its name.
            if let Some(id) = find(&name).or_else(|| if i == 0 { find(c"hand_idle_doun") } else { None }) {
                variants.push(Variant { name: name.as_ptr(), id });
                names.push(name);
            }
        }
        let [base_name, item_name] = [base, of_item].map(text);
        let (alias, variants) = (alias.to_owned(), variants.into_boxed_slice());
        // What they point to stays where it is when its owner moves.
        self.list.push(Motion {
            alias: alias.as_ptr(),
            base: base_name.as_ptr(),
            item: item_name.as_ptr(),
            variants: variants.as_ptr(),
            count: variants.len() as u32,
            has_own: base != of_item,
            speed,
            end,
        });
        names.extend([base_name, item_name]);
        self.kept.push(Kept { alias, _names: names, _variants: variants });
    }

    pub fn find(&self, alias: &CStr) -> Option<&Motion> {
        self.kept.iter().position(|k| *k.alias == *alias).map(|i| &self.list[i])
    }

    /// The one for a wide screen, if `wide` and there is one, or else the plain one
    pub fn find_for(&self, alias: &CStr, wide: bool) -> Option<&Motion> {
        let for_wide = if wide { self.find(&text(&[alias.to_bytes(), WIDE_ENDING.as_bytes()].concat())) } else { None };
        for_wide.or_else(|| self.find(alias))
    }
}

// ---- what a script plays ----

/// `XrRsHeldScript`: what `script_anim_play` reads
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Script {
    /// Of the hands: place, turn
    pub offset: [Vec3; 2],
    /// Of the item, if there is one
    pub item: [Vec3; 2],
    /// 0 to 1: how much the hands go with the camera
    pub lock: f32,
    /// Seconds until it is so
    pub lock_time: f32,
    pub has_item: bool,
    pub attached: bool,
    pub leads_left: bool,
    pub place: u8,
}

impl Script {
    pub fn read(from: &Section, wide: bool) -> Script {
        let mut s = Script {
            offset: ["hands_position", "hands_orientation"].map(|name| vector(from, &key(name, wide))),
            has_item: from.ask_text(c"item_visual", false).is_some(),
            ..Script::default()
        };
        if s.has_item {
            s.item = [vector(from, c"item_position"), vector(from, c"item_orientation")];
            s.attached = if_there(from, c"item_attached").unwrap_or(true);
            s.place = if_there(from, c"attach_place_idx").unwrap_or(0);
            s.leads_left = yes(from, c"lh_lead_gun");
        }
        s.lock = scalar::clamp(number(from, c"lock_to_camera", 0.0), 0.0, 1.0);
        s.lock_time = number(from, c"lock_to_camera_time", 0.0);
        s
    }
}

/// A motion that all moves of one kind add to the hands
pub struct Layer {
    /// With a 0 at the end
    pub name: [u8; LONGEST],
    pub speed: f32,
    pub power: f32,
}

impl Layer {
    /// Null if the text says nothing
    pub fn read(line: &CStr) -> Option<Layer> {
        let line = line.to_bytes();
        let part = |i| item(line, i, LONGEST);
        // 0 stands for the usual, as does nothing.
        let number = |i| Some(<f32 as Value>::parse(&text(part(i)))).filter(|n| *n != 0.0).unwrap_or(1.0);
        (item_count(line) > 0).then(|| {
            let mut name = [0; LONGEST];
            name[..part(0).len()].copy_from_slice(part(0));
            Layer { name, speed: number(1), power: number(2) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_adds_a_motion_once() {
        let mut motions = Motions::default();
        let find = |name: &CStr| (name == c"hand_idle_doun").then_some(7);
        assert!(motions.add(c"anm_mine", [c"hand_mine", c"item_mine"], find));
        assert!(!motions.add(c"anm_mine", [c"other", c"other"], find));
        let motion = motions.find(c"anm_mine").unwrap();
        assert_eq!((motion.speed, motion.variants().len(), motion.variants()[0].id), (1.0, 1, 7));
        assert_eq!(motion.for_item(c"hand_mine"), c"item_mine");
    }
}
