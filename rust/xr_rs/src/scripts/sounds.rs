//! Sounds that scripts play (`sound_object`), with what a sound means to those who hear it (`snd_type`). The sound itself is the
//! engine's. Before: `script_sound.cpp`.

use super::bind::offer::{free, known, offer_to_all, overload, worked_out, Choice, New, Nothing, Pointer, Text};
use super::bind::whole::Whole;
use super::calls::Function;
use super::engine::engine;
use super::errors::Kind;
use super::lua::{lua, State, NUMBER, TABLE};
use super::names::Name;
use super::objects::{form, object};
use super::owners::Try;
use super::records::{GameObject, SoundPlace};
use crate::file_system::game::files;
use crate::math::{Vec3, EPS_S};
use crate::sound::engine::game::{self, SoundData};
use crate::sound::engine::sounds::{Change, Once};
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{null, null_mut};

#[repr(C)]
pub struct Sound {
    /// `ref_sound`
    playing: *mut SoundData,
    pub(super) name: Name,
}

/// `enum_exporter<ESoundTypes>`: only has numbers
struct SoundType;
known!(Sound = "CScriptSound@", SoundType);

impl Drop for Sound {
    fn drop(&mut self) {
        unsafe { game::sound_end(&mut self.playing) }
    }
}

type S = *mut Sound;
type By = Pointer<GameObject>;

unsafe fn complain(why: &[u8]) {
    engine().script_log(Kind::Error, why);
}

unsafe fn make(name: Text, meaning: i32) -> Sound {
    /// `st_Effect`
    const EFFECT: i32 = 0;
    let file = [name.bytes(), b".ogg"].concat();
    let is_there = files().exists(Some(c"$game_sounds$"), &file);
    if !is_there {
        complain(&[b"File not found \"", &files().path_in(c"$game_sounds$", &file)[..], b"\"!"].concat());
    }
    let from = if is_there { name.0 } else { c"$no_sound.ogg".as_ptr() };
    Sound { playing: game::made(from, EFFECT, meaning), name: Name::of(name) }
}

/// Something about how it is played, or nothing if it is not. That is told then.
unsafe fn asked<T>(s: S, of: impl FnOnce(&SoundPlace) -> T, nothing: T, why: &str) -> T {
    let playing = game::playing((*s).playing);
    let place = if playing.is_null() { null() } else { game::emitter_params(playing).cast::<SoundPlace>() };
    match place.as_ref() {
        Some(place) => of(place),
        None => {
            complain(format!("Sound was not launched, can't get {why}!").as_bytes());
            nothing
        }
    }
}

unsafe fn place(s: S) -> Vec3 {
    asked(s, |p| p.position, Vec3::ZERO, "position")
}

unsafe fn frequency(s: S) -> f32 {
    asked(s, |p| p.frequency, 0.0, "frequency")
}

unsafe fn volume(s: S) -> f32 {
    asked(s, |p| p.volume, 0.0, "volume")
}

unsafe fn min_distance(s: S) -> f32 {
    asked(s, |p| p.min_distance, 0.0, "min_distance")
}

unsafe fn max_distance(s: S) -> f32 {
    asked(s, |p| p.max_distance, 0.0, "max_distance")
}

/// If it plays
unsafe fn change(s: S, how: Change) -> Nothing {
    game::change_of((*s).playing, how);
    Nothing
}

unsafe fn set_place(s: S, to: Vec3) {
    change(s, Change::Position(to));
}

unsafe fn set_frequency(s: S, to: f32) {
    change(s, Change::Frequency(to));
}

unsafe fn set_volume(s: S, to: f32) {
    change(s, Change::Volume(to));
}

unsafe fn has_voice(s: S) -> bool {
    game::is_playing((*s).playing)
}

unsafe fn set_min_distance(s: S, to: f32) {
    if has_voice(s) {
        change(s, Change::Range(to, max_distance(s)));
    }
}

unsafe fn set_max_distance(s: S, to: f32) {
    if has_voice(s) {
        change(s, Change::Range(min_distance(s), to));
    }
}

/// Asks the script `COnBeforePlayScriptSound` how loud it may be, where 1 is as loud as ever. Without a place it is that of `by`.
unsafe fn how_loud(name: Text, place: Option<Vec3>, by: By) -> Try<f32> {
    let Some(ask) = Function::find_for::<Table>(b"_G.COnBeforePlayScriptSound") else { return Ok(1.0) };
    let place = match place {
        None if !by.0.is_null() => Some((*form(object(by.0)?)).c),
        place => place,
    };
    let look = |l: *mut State| {
        if (lua().kind)(l, -1) == TABLE && lua().rawget_name(l, b"volume_mult") == NUMBER {
            (lua().tonumber)(l, -1) as f32
        } else {
            1.0
        }
    };
    Ok(match place {
        Some(place) if !by.0.is_null() => ask.with((name, New(place), by), 1, look),
        Some(place) => ask.with((name, New(place)), 1, look),
        None => ask.with((name,), 1, look),
    })
}
/// What that answers
struct Table;

/// Whoever plays it, for the sound engine
unsafe fn player(by: By) -> Try<*mut c_void> {
    if by.0.is_null() { Ok(null_mut()) } else { Ok(object(by.0)?.cast()) }
}

/// Plays it as loud as a script allows, if at all. Without a place where `by` is.
unsafe fn play(s: S, by: By, place: Option<Vec3>, delay: f32, flags: i32) -> Try<Nothing> {
    let volume = how_loud((*s).name.text(), place, by)?;
    if volume <= EPS_S {
        return Ok(Nothing);
    }
    game::play_by((*s).playing, player(by)?, flags as u32, delay, place);
    if volume < 1.0 {
        set_volume(s, volume);
    }
    Ok(Nothing)
}

/// Nobody can stop or change it afterwards.
unsafe fn play_and_forget(s: S, by: By, flags: u32, delay: f32, place: Vec3, volume: f32, frequency: f32) -> Try<Nothing> {
    let allowed = how_loud((*s).name.text(), Some(place), by)?;
    if allowed > EPS_S {
        let how = Once { position: Some(place), volume: Some(volume * allowed), frequency: Some(frequency), range: None };
        game::play_once((*s).playing, player(by)?, flags, delay, how);
    }
    Ok(Nothing)
}

// `ESoundTypes`: who or what makes the sound, and how
const WEAPON: u32 = 1 << 31;
const ITEM: u32 = 1 << 30;
const MONSTER: u32 = 1 << 29;
const ANOMALY: u32 = 1 << 28;
const WORLD: u32 = 1 << 27;
const PICK_UP: u32 = 1 << 26;
const DROP: u32 = 1 << 25;
const HIDE: u32 = 1 << 24;
const TAKE: u32 = 1 << 23;
const USE: u32 = 1 << 22;
const SHOOT: u32 = 1 << 21;
const EMPTY: u32 = 1 << 20;
const BULLET_HIT: u32 = 1 << 19;
const RELOAD: u32 = 1 << 18;
const DIE: u32 = 1 << 17;
const INJURE: u32 = 1 << 16;
const STEP: u32 = 1 << 15;
const TALK: u32 = 1 << 14;
const ATTACK: u32 = 1 << 13;
const EAT: u32 = 1 << 12;
const IDLE: u32 = 1 << 11;
const OBJECT_BREAK: u32 = 1 << 10;
const OBJECT_COLLIDE: u32 = 1 << 9;
const OBJECT_EXPLODE: u32 = 1 << 8;
const AMBIENT: u32 = 1 << 7;

const TYPES: [(&CStr, u32); 46] = [
    (c"no_sound", 0),
    (c"weapon", WEAPON),
    (c"item", ITEM),
    (c"monster", MONSTER),
    (c"anomaly", ANOMALY),
    (c"world", WORLD),
    (c"pick_up", PICK_UP),
    (c"drop", DROP),
    (c"hide", HIDE),
    (c"take", TAKE),
    (c"use", USE),
    (c"shoot", SHOOT),
    (c"empty", EMPTY),
    (c"bullet_hit", BULLET_HIT),
    (c"reload", RELOAD),
    (c"die", DIE),
    (c"injure", INJURE),
    (c"step", STEP),
    (c"talk", TALK),
    (c"attack", ATTACK),
    (c"eat", EAT),
    (c"idle", IDLE),
    (c"object_break", OBJECT_BREAK),
    (c"object_collide", OBJECT_COLLIDE),
    (c"object_explode", OBJECT_EXPLODE),
    (c"ambient", AMBIENT),
    (c"item_pick_up", ITEM | PICK_UP),
    (c"item_drop", ITEM | DROP),
    (c"item_hide", ITEM | HIDE),
    (c"item_take", ITEM | TAKE),
    (c"item_use", ITEM | USE),
    (c"weapon_shoot", WEAPON | SHOOT),
    (c"weapon_empty", WEAPON | EMPTY),
    (c"weapon_bullet_hit", WEAPON | BULLET_HIT),
    (c"weapon_reload", WEAPON | RELOAD),
    (c"monster_die", MONSTER | DIE),
    (c"monster_injure", MONSTER | INJURE),
    (c"monster_step", MONSTER | STEP),
    (c"monster_talk", MONSTER | TALK),
    (c"monster_attack", MONSTER | ATTACK),
    (c"monster_eat", MONSTER | EAT),
    (c"anomaly_idle", ANOMALY | IDLE),
    (c"world_object_break", WORLD | OBJECT_BREAK),
    (c"world_object_collide", WORLD | OBJECT_COLLIDE),
    (c"world_object_explode", WORLD | OBJECT_EXPLODE),
    (c"world_ambient", WORLD | AMBIENT),
];

/// # Safety
/// `l` is the state of the scripts.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_sounds(l: *mut State) {
    let types: Vec<_> = TYPES.iter().map(|&(name, number)| (name, number as c_int)).collect();
    Whole::<SoundType>::new(c"snd_type").constants(&types).register(l, None);
    Whole::<Sound>::new(c"sound_object")
        .made_by(|name: Text| make(name, 0))
        .made_by(|name: Text, meaning: Choice| make(name, meaning.0))
        // How to play it: `sm_Looped` and `sm_2D`
        .constants(&[(c"looped", 1), (c"s2d", 2), (c"s3d", 0)])
        .fields(vec![
            worked_out(c"frequency", frequency, set_frequency),
            worked_out(c"min_distance", min_distance, set_min_distance),
            worked_out(c"max_distance", max_distance, set_max_distance),
            worked_out(c"volume", volume, set_volume),
            worked_out(c"position", place, set_place),
        ])
        .functions(vec![
            (c"get_position", vec![overload(|s: S| New(place(s)))]),
            (c"set_position", vec![overload(|s: S, to: Vec3| {
                set_place(s, to);
                Nothing
            })]),
            (c"play", vec![
                overload(|s: S, by: By| play(s, by, None, 0.0, 0)),
                overload(|s: S, by: By, delay: f32| play(s, by, None, delay, 0)),
                overload(|s: S, by: By, delay: f32, flags: i32| play(s, by, None, delay, flags)),
            ]),
            (c"play_at_pos", vec![
                overload(|s: S, by: By, at: Vec3| play(s, by, Some(at), 0.0, 0)),
                overload(|s: S, by: By, at: Vec3, delay: f32| play(s, by, Some(at), delay, 0)),
                overload(|s: S, by: By, at: Vec3, delay: f32, flags: i32| play(s, by, Some(at), delay, flags)),
            ]),
            (c"play_no_feedback", vec![overload(|s: S, by: By, flags: u32, delay: f32, at: Vec3, volume: f32, frequency: f32| {
                play_and_forget(s, by, flags, delay, at, volume, frequency)
            })]),
            (c"stop", vec![overload(|s: S| change(s, Change::Stop))]),
            (c"stop_deffered", vec![overload(|s: S| change(s, Change::StopSoon))]),
            (c"playing", vec![overload(|s: S| has_voice(s))]),
            // In milliseconds
            (c"length", vec![overload(|s: S| f64::from((game::length((*s).playing) * 1000.0).floor() as i32 as u32))]),
            (c"attach_tail", vec![overload(|s: S, name: Text| {
                if !(*s).playing.is_null() {
                    game::sound_attach_tail(&raw mut (*s).playing, name.0);
                }
                Nothing
            })]),
        ])
        .register(l, None);
    offer_to_all(l, &[
        (c"set_sound_ai_range", free(|kind: i32, min: f32, max: f32| {
            game::sound_set_ai_range(kind, min, max);
            Nothing
        })),
        (c"clear_sound_ai_ranges", free(|| {
            game::sound_clear_ai_ranges();
            Nothing
        })),
    ]);
}
