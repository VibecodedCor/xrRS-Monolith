//! What scripts are told about something in one piece: a hit, what a monster saw and heard, how it moves, how a sound is played, and
//! how the picture is to look. The classes are Rust's; the engine fills these in and takes them back.

use super::bind::offer::{fields, known, overload, worked_out, Nothing, Pointer, Text, There};
use super::bind::whole::Whole;
use super::lua::State;
use super::names::Name;
use crate::math::Vec3;

/// `CScriptGameObject`, which only C++ knows
pub struct GameObject([u8; 0]);

/// `SPPInfo::SDuality`: how far two pictures are apart
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Duality {
    h: f32,
    v: f32,
}

/// `SPPInfo::SColor`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Color {
    r: f32,
    g: f32,
    b: f32,
}

/// `SPPInfo::SNoise`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Noise {
    intensity: f32,
    grain: f32,
    fps: f32,
}

/// `SPPInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Picture {
    blur: f32,
    gray: f32,
    duality: Duality,
    noise: Noise,
    color_base: Color,
    color_gray: Color,
    color_add: Color,
    /// Of the colour map, which scripts do not see: how strong, and how far from one to the next
    map: [f32; 2],
}
const _: () = assert!(size_of::<Picture>() == 72);

impl Picture {
    fn new() -> Self {
        let color = |v| Color { r: v, g: v, b: v };
        Self {
            blur: 0.0,
            gray: 0.0,
            duality: Duality { h: 0.0, v: 0.0 },
            noise: Noise { intensity: 0.0, grain: 1.0, fps: 10.0 },
            color_base: color(0.5),
            color_gray: color(0.333),
            color_add: color(0.0),
            map: [0.0; 2],
        }
    }
}

/// `CScriptHit`
#[repr(C)]
#[derive(Clone)]
pub struct Hit {
    pub(crate) power: f32,
    direction: Vec3,
    bone: Name,
    pub(crate) draftsman: Pointer<GameObject>,
    impulse: f32,
    kind: i32,
    weapon: u16,
    bullet: u32,
}

impl Hit {
    /// Of somebody whom scripts know as that
    pub(crate) fn of(blow: &crate::hit::Blow, draftsman: *mut GameObject) -> Self {
        Hit {
            power: blow.power,
            direction: blow.dir,
            bone: Name::NONE,
            draftsman: Pointer(draftsman),
            impulse: blow.impulse,
            kind: blow.kind as i32,
            weapon: blow.weapon_id,
            bullet: blow.bullet_id,
        }
    }

    pub(crate) fn power(&self) -> f32 {
        self.power
    }
    pub(crate) fn set_power(&mut self, power: f32) {
        self.power = power;
    }

    /// What scripts have made of it, but for who did it
    fn give_back(&self, blow: &mut crate::hit::Blow) {
        blow.power = self.power;
        blow.impulse = self.impulse;
        blow.dir = self.direction;
        blow.kind = self.kind as u32;
        blow.weapon_id = self.weapon;
    }

    /// `ApplyScriptHit`
    pub(crate) unsafe fn apply(&self, blow: &mut crate::hit::Blow) {
        self.give_back(blow);
        // Nobody: who did it is gone, or a script left him out. The number of who it was stays.
        if let Some(who) = super::owners::given(self.draftsman).ok().and_then(|who| crate::object::Object::new(who.cast())) {
            (blow.who, blow.who_id) = (Some(who), who.id());
        }
    }

    pub(super) fn bone(&self) -> &Name {
        &self.bone
    }

    /// The same as another hit
    pub(crate) fn put_into(&self, hit: crate::hit::Blow, object_of: impl FnOnce(Pointer<GameObject>) -> Option<crate::object::Object>) -> crate::hit::Blow {
        let who = object_of(Pointer(self.draftsman.0));
        crate::hit::Blow {
            power: self.power,
            impulse: self.impulse,
            dir: self.direction,
            kind: self.kind as u32,
            who: who.or(hit.who),
            who_id: who.map_or(hit.who_id, |who| who.id()),
            weapon_id: self.weapon,
            ..hit
        }
    }
}

/// `CScriptMonsterHitInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LastHit {
    pub(super) who: Pointer<GameObject>,
    pub(super) direction: Vec3,
    pub(super) time: i32,
    pub(super) position: Vec3,
    pub(super) count: i32,
}

/// `CScriptSoundInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LastSound {
    pub(super) who: Pointer<GameObject>,
    pub(super) position: Vec3,
    pub(super) power: f32,
    pub(super) time: i32,
    pub(super) dangerous: i32,
    pub(super) kind: i32,
    pub(super) count: i32,
}

/// `CScriptMonsterEnemyInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Enemy {
    pub(super) enemy: Pointer<GameObject>,
    pub(super) position: Vec3,
    pub(super) vertex: u32,
    pub(super) time_last_seen: i32,
    pub(super) count: i32,
    pub(super) my_vertex: u32,
    pub(super) its_vertex: u32,
}

/// `CScriptMonsterHomeInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Home {
    pub(super) point: Vec3,
    pub(super) radius_min: f32,
    pub(super) radius_mid: f32,
    pub(super) radius_max: f32,
    pub(super) aggressive: bool,
    pub(super) has_home: bool,
    pub(super) at_home: bool,
}

/// `CScriptMonsterMovementInfo`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Movement {
    pub(super) velocity_current: f32,
    pub(super) velocity_target: f32,
    pub(super) real_velocity: f32,
    pub(super) path_completed: bool,
    pub(super) path_actual: bool,
    pub(super) path_capturer: i32,
}

/// The part of `CSound_params` that scripts see
#[repr(C)]
pub struct SoundPlace {
    _placed: i32,
    pub(super) position: Vec3,
    _motion: [Vec3; 4],
    _base_volume: f32,
    pub(super) volume: f32,
    pub(super) frequency: f32,
    pub(super) min_distance: f32,
    pub(super) max_distance: f32,
}
/// Only have numbers.
struct Monsters;
struct PathCapturers;
known!(GameObject = "CScriptGameObject@", Duality = "SDuality@SPPInfo@", Color = "SColor@SPPInfo@", Noise = "SNoise@SPPInfo@", Picture = "SPPInfo@", Hit = "CScriptHit@", LastHit = "CScriptMonsterHitInfo@", LastSound = "CScriptSoundInfo@", Enemy = "CScriptMonsterEnemyInfo@", Home = "CScriptMonsterHomeInfo@", Movement = "CScriptMonsterMovementInfo@", SoundPlace = "CSound_params@", Monsters = "CMonsterSpace@", PathCapturers = "monster_path_capturer_tag@");


const WOUND: i32 = 5;

unsafe fn new_hit() -> Hit {
    Hit {
        power: 100.0,
        direction: Vec3::new(1.0, 0.0, 0.0),
        bone: Name::no_letters(),
        draftsman: Pointer(core::ptr::null_mut()),
        impulse: 100.0,
        kind: WOUND,
        weapon: 0,
        bullet: u32::MAX,
    }
}

unsafe fn set_bone(hit: *mut Hit, name: Text) {
    (*hit).bone.set(name)
}

/// # Safety
/// `l` is a state of Lua.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_records(l: *mut State) {
    Whole::<Duality>::new(c"duality")
        .made_by(|| Duality { h: 0.0, v: 0.0 })
        .made_by(|h: f32, v: f32| Duality { h, v })
        .fields(fields!(Duality; c"h" => h, c"v" => v))
        .functions(vec![(c"set", vec![overload(|it: &mut Duality, h: f32, v: f32| *it = Duality { h, v })])])
        .register(l, None);
    Whole::<Color>::new(c"color")
        .made_by(|| Color { r: 0.0, g: 0.0, b: 0.0 })
        .made_by(|r: f32, g: f32, b: f32| Color { r, g, b })
        .fields(fields!(Color; c"r" => r, c"g" => g, c"b" => b))
        .functions(vec![(c"set", vec![overload(|it: &mut Color, r: f32, g: f32, b: f32| *it = Color { r, g, b })])])
        .register(l, None);
    Whole::<Noise>::new(c"noise")
        .made_by(|| Noise { intensity: 0.0, grain: 0.0, fps: 0.0 })
        .made_by(|intensity: f32, grain: f32, fps: f32| Noise { intensity, grain, fps })
        .fields(fields!(Noise; c"intensity" => intensity, c"grain" => grain, c"fps" => fps))
        .functions(vec![(c"set", vec![overload(|it: &mut Noise, intensity: f32, grain: f32, fps: f32| *it = Noise { intensity, grain, fps })])])
        .register(l, None);
    Whole::<Picture>::new(c"effector_params")
        .made_by(Picture::new)
        .fields(fields!(Picture;
            c"blur" => blur, c"gray" => gray, c"dual" => duality, c"noise" => noise,
            c"color_base" => color_base, c"color_gray" => color_gray, c"color_add" => color_add,
        ))
        .functions(vec![(c"assign", vec![overload(|to: *mut Picture, from: There<Pointer<Picture>>| {
            *to = *from.0 .0;
            Nothing
        })])])
        .register(l, None);

    Whole::<Hit>::new(c"hit")
        // `ALife::EHitType`
        .constants(&[
            (c"burn", 0), (c"shock", 1), (c"strike", 7), (c"wound", WOUND), (c"radiation", 3), (c"telepatic", 4), (c"chemical_burn", 2),
            (c"explosion", 8), (c"fire_wound", 6), (c"light_burn", 10), (c"dummy", 11),
        ])
        .made_by(|| new_hit())
        .made_by(|from: There<Pointer<Hit>>| (*from.0 .0).clone())
        .fields(fields!(Hit;
            c"power" => power, c"direction" => direction, c"draftsman" => draftsman, c"impulse" => impulse, c"type" => kind,
            c"weapon_id" => weapon;
            c"bullet_id" => bullet,
        ))
        // What is read by this name is the function.
        .fields(vec![worked_out(c"bone", |hit: *mut Hit| (*hit).bone.text(), set_bone)])
        .functions(vec![(c"bone", vec![overload(|hit: *mut Hit, name: Text| {
            set_bone(hit, name);
            Nothing
        })])])
        .register(l, None);
    Whole::<LastHit>::new(c"MonsterHitInfo")
        .fields(fields!(LastHit;
            c"who" => who, c"direction" => direction, c"time" => time, c"position" => position, c"count" => count,
        ))
        .register(l, None);
    Whole::<LastSound>::new(c"SoundInfo")
        .fields(fields!(LastSound;
            c"who" => who, c"danger" => dangerous, c"position" => position, c"power" => power, c"time" => time, c"type" => kind,
            c"count" => count,
        ))
        .register(l, None);
    Whole::<Enemy>::new(c"MonsterEnemyInfo")
        .fields(fields!(Enemy;
            c"enemy" => enemy, c"position" => position, c"vertex" => vertex, c"time_last_seen" => time_last_seen,
            c"enemies_count" => count, c"my_vertex_enemy_last_seen" => my_vertex, c"enemy_vertex_enemy_last_seen" => its_vertex,
        ))
        .register(l, None);
    Whole::<Home>::new(c"MonsterHomeInfo")
        .fields(fields!(Home;
            c"point" => point, c"radius_min" => radius_min, c"radius_mid" => radius_mid, c"radius_max" => radius_max,
            c"aggressive" => aggressive, c"has_home" => has_home, c"at_home" => at_home,
        ))
        .register(l, None);
    Whole::<Movement>::new(c"MonsterMovementInfo")
        .fields(fields!(Movement;
            c"velocity_current" => velocity_current, c"velocity_target" => velocity_target, c"real_velocity" => real_velocity,
            c"path_completed" => path_completed, c"path_actual" => path_actual, c"path_capturer" => path_capturer,
        ))
        .register(l, None);
    Whole::<SoundPlace>::new(c"sound_params")
        .fields(fields!(SoundPlace;
            c"position" => position, c"volume" => volume, c"frequency" => frequency, c"min_distance" => min_distance,
            c"max_distance" => max_distance,
        ))
        .register(l, None);
    Whole::<Monsters>::new(c"MonsterSpace")
        .constants(&[(c"sound_script", 1 << 7), (c"head_anim_normal", 0), (c"head_anim_angry", 1), (c"head_anim_glad", 2), (c"head_anim_kind", 3)])
        .register(l, None);
    // What can hold the path of a monster (`ControlCom::EControlType`); `path_capturer` says one of these, or none.
    Whole::<PathCapturers>::new(c"monster_path_capturer")
        .constants(&[
            (c"none", -1), (c"sequencer", 4), (c"triple_animation", 5), (c"jump", 6), (c"rotation_jump", 7), (c"run_attack", 8), (c"threaten", 9),
            (c"melee_jump", 10), (c"custom1", 16), (c"critical_wound", 17), (c"anti_aim", 18),
        ])
        .register(l, None);
}
