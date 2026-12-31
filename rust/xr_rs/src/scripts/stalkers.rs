//! What stalkers do, for scripts: what they play, say and shoot with, how they aim and throw, and which covers they find.
//! `add_animation`, `play_sound`, `set_item`, `best_cover` and their likes of `game_object`. Other creatures have a voice too.
//!
//! What scripts set for a stalker is Rust's own ([`Fighter`], [`Hands`], [`Animations`], [`Squad`]), so it is read and written right here.

use crate::items::hand_calls::Hand;
use crate::object::Object as Seen;
use crate::items::boxes::bag_of;
use crate::game_sound::voices::{self, Player};
use super::bind::offer::{known, offer, overload, ByValue, Choice, Constant, New, Nothing, Pointer, Text};
use super::flags::Flags;
use super::lua::State;
use super::objects::{drawn, name_of, object, there, Name};
use super::owners::{carrier, complain, given, seen, shown, Miss, Object, Try, G};
use super::records::GameObject;
use crate::items::{owner::Owner, small::Dressed};
use crate::common_npc::Npc;
use crate::graphics::hands::{self as models, Moves};
use crate::items::bag::{Carried, OUTFIT_SLOT};
use crate::items::carried::HITS;
use crate::leftovers::rules::motion_time;
use crate::math::{Matrix, Vec3};
use crate::object::Kind;
use crate::ragdoll::{body::xr_rs_body_is_flinching, support};
use crate::stalkers::fighter::Setting;
use crate::stalkers::hands::Hands;
use crate::stalkers::parts::Parts;
use crate::stalkers::squads::Squad;
use core::f32::consts::PI;
use core::ptr::{null, null_mut};

/// `CCoverPoint`
pub struct Cover([u8; 0]);
known!(Cover = "CCoverPoint@");

/// `XrRsStalkerParts`
type Stalker = &'static Parts;

/// What is said, `xr_rs_script_voice`
#[repr(C)]
struct Lesson {
    prefix: Text,
    max_count: u32,
    sort: i32,
    priority: u32,
    mask: u32,
    kind: u32,
    bone: Text,
}

/// Until when at the latest and from when on, first when it begins and then when it ends. And which of its samples.
type Delays = [u32; 5];
const AT_ONCE: Delays = [0, 0, 0, 0, u32::MAX];

const NOT_A_STALKER: &str = "not a stalker";
const NO_TEXT: Text = Text(null());
const HEAD: Text = Text(c"bip01_head".as_ptr());
/// How many shots, and how long he waits after them, if a script does not say
const ANY_COUNT: u32 = u32::MAX;
const SHORT_PAUSE: u32 = 300;

impl Parts {
    unsafe fn his_squad(&self) -> &Squad {
        self.squad().expect("he has a squad")
    }
}

unsafe fn stalker(o: *mut Object) -> Option<Stalker> {
    Parts::of(crate::object::Object::new(o.cast())?)
}

unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Stalker, *mut Object) -> Try<T>) -> Try<T> {
    let o = object(g)?;
    match stalker(o) {
        Some(him) => does(him, o),
        None => {
            miss.tell(o);
            Ok(otherwise)
        }
    }
}

/// `CGameObject: [stalker] rank_name() called on non-stalker object`
unsafe fn called<T>(g: G, member: &str, otherwise: T, does: impl FnOnce(Stalker) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match stalker(o) {
        Some(him) => does(him),
        None => {
            complain(format!("CGameObject: [{}] {member}() called on non-stalker object", shown(name_of(o, Name::Section))));
            otherwise
        }
    })
}

unsafe fn with_npc<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(&Npc) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match seen(o).and_then(Npc::of) {
        Some(npc) => does(npc),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn with_voice<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(&Player) -> T) -> Try<T> {
    with_npc(g, miss, otherwise, |npc| does(&*npc.talker))
}

/// Its motions, if it has a model that can move
unsafe fn moves_of(o: *mut Object) -> Option<Moves> {
    let bones = models::bones(drawn(o).cast());
    if bones.is_null() {
        return None;
    }
    Some(models::moves(bones)).filter(|moves| !moves.is_null())
}

const fn member(member: &'static str) -> Miss {
    Miss::Member("CAI_Stalker", member)
}

const fn voice(member: &'static str) -> Miss {
    Miss::Member("CSoundPlayer", member)
}

// ---- one thing after the other ----

/// `add_animation`. `place`: where he plays it and how he is turned there, in degrees, and whether that is seen from where he stands
unsafe fn add_animation(g: G, name: Text, uses_hands: bool, moves: bool, place: Option<(Vec3, Vec3, bool)>) -> Try<Nothing> {
    with(g, Miss::Member("CGameObject", "add_animation"), Nothing, |him, o| {
        let who = || (shown(name), shown(name_of(o, Name::Name)));
        if him.moves.now().has_cover() {
            let (name, he) = who();
            complain(format!("add_animation: cannot add animation [{name}]: object [{he}] is in smart_cover!"));
        }
        if him.is_led() {
            let (name, he) = who();
            let is_in = him.moves.is_in_cover();
            complain(format!(
                "add_animation: cannot add animation [{name}]: global selector is set for object [{he}], in_smart_cover returned [{is_in}]!"
            ));
            return Ok(Nothing);
        }
        if let Some(motion) = him.motion(name.0) {
            let is_local = place.is_none_or(|(_, _, is_local)| is_local);
            let place = place.map(|(at, turn, _)| {
                let mut place = Matrix::from_xyz(turn * (PI / 180.0));
                place.c = at;
                place
            });
            him.animations.add_script(motion, uses_hands, moves, is_local, place);
        }
        Ok(Nothing)
    })
}

/// What plays on its bones, or null
unsafe fn moves(o: *mut Object) -> models::Moves {
    let look: models::Look = crate::object::Object::new(o.cast()).map_or(null_mut(), |o| o.visual()).cast();
    let bones = if look.is_null() { null_mut() } else { models::bones(look) };
    if bones.is_null() { null_mut() } else { models::moves(bones) }
}

unsafe fn play(g: G, name: Text, mixes_in: bool) -> Try<Nothing> {
    match moves_of(object(g)?) {
        Some(moves) => models::play_mixing(moves, models::needed_motion(moves, name.0), mixes_in),
        None => complain("play_cycle: CGameObject : is not animated object".into()),
    }
    Ok(Nothing)
}

/// How long a motion takes, in milliseconds. 0 if it goes on for ever, or there is none
unsafe fn motion_length(g: G, name: Text) -> Try<f64> {
    let Some(moves) = moves_of(object(g)?) else { return Ok(0.0) };
    let motion = models::motion(moves, name.0);
    if !models::has_motion(moves, motion) || !models::stops(moves, motion) {
        return Ok(0.0);
    }
    let speed = models::usual_speed(moves, motion);
    Ok(if speed > 0.0 { (motion_time(models::length(moves, motion), speed) as u32).into() } else { 0.0 })
}

/// `GetOutfit`: what somebody who carries things wears, if he wears anything
unsafe fn worn<T>(g: G, member: &'static str, otherwise: T, tells: impl FnOnce(&Carried) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match carrier(o) {
        Some(owner) => match owner.bag().in_slot(OUTFIT_SLOT) {
            outfit if outfit.is_there() => tells(&outfit),
            _ => otherwise,
        },
        None => {
            Miss::Member("CInventoryOwner", member).tell(o);
            otherwise
        }
    })
}

/// `is_speech`: words of a stalker in a fight, from which others learn. How many samples there are
unsafe fn learn(g: G, member: &'static str, is_speech: bool, lesson: Lesson) -> Try<f64> {
    let Lesson { prefix, max_count, sort, priority, mask, kind, bone } = lesson;
    let lesson = voices::Lesson { prefix: voices::text(prefix.0), max_count, sound_type: sort as u32, priority, mask, bone: voices::text(bone.0), is_speech };
    if is_speech {
        return with(g, voice(member), 0.0, |him, _| Ok((*him.talker).add(kind, &lesson).into()));
    }
    with_voice(g, voice(member), 0.0, |talker| talker.add(kind, &lesson).into())
}

unsafe fn say(g: G, kind: u32, delays: Delays) -> Try<Nothing> {
    with_voice(g, voice("play_sound"), Nothing, |talker| {
        let [max_start, min_start, max_stop, min_stop, id] = delays;
        talker.say(kind, id, &voices::Delays { max_start, min_start, max_stop, min_stop });
        Nothing
    })
}

unsafe fn count_sounds(g: G, only_playing: bool) -> Try<f64> {
    let count = with_voice(g, Miss::Member("CGameObject", "active_sound_count"), -1, |it| it.active_count(only_playing) as i32);
    count.map(f64::from)
}

/// `set_item`: what he is to do, and with which of his things
unsafe fn handle(g: G, action: Choice, thing: Pointer<GameObject>, shots: u32, pause: u32) -> Try<Nothing> {
    with(g, Miss::Member("CObjectHandler", "set_item"), Nothing, |him, _| {
        let thing = if thing.0.is_null() { null_mut() } else { given(thing)? };
        him.handle_shots(action.0 as u32, crate::object::Object::new(thing.cast()), &[shots, shots, pause, pause]);
        Ok(Nothing)
    })
}

/// How long he aims with a weapon
unsafe fn aim_time<T>(g: G, weapon: Pointer<GameObject>, otherwise: T, does: impl FnOnce(&Hands, u16) -> T) -> Try<T> {
    with(g, member("aim_time"), None, |him, o| {
        let weapon = crate::object::Object::new(given(weapon)?.cast()).filter(|weapon| weapon.is(crate::object::Kind::Weapon));
        if weapon.is_none() {
            member("aim_time (not a weapon passed)").tell(o);
        }
        Ok(weapon.map(|weapon| (him.hands, weapon.id())))
    })
    .map(|found| found.map_or(otherwise, |(hands, weapon)| does(hands, weapon)))
}

unsafe fn will_strap(g: G, weapon: Pointer<GameObject>) -> Try<bool> {
    const MEMBER: &str = "is_weapon_going_to_be_strapped";
    if weapon.0.is_null() {
        let o = object(g)?;
        complain(format!("CGameObject [{}]: cannot access class member {MEMBER} (object passed is null)!", shown(name_of(o, Name::Section))));
        return Ok(false);
    }
    with(g, Miss::Member("CGameObject", MEMBER), false, |him, _| Ok(him.hands.will_strap(crate::object::Object::new(given(weapon)?.cast()).expect("a thing").id())))
}

/// A cover for the script, or nil
type Found = Option<Constant<Cover>>;

unsafe fn cover(g: G, miss: Miss, find: impl FnOnce(Stalker) -> *const Cover) -> Try<Found> {
    with(g, miss, None, |him, _| {
        let found = find(him);
        Ok((!found.is_null()).then_some(Constant(found)))
    })
}

/// What the player and others have done to him, for scripts
pub(crate) unsafe fn note_deed(him: crate::object::Object, action: u32) {
    if let Some(him) = stalker(him.address().cast()) {
        (*him.fighter.deeds.get()).0 |= action;
    }
}

unsafe fn relation_flags(g: G) -> Try<*mut Flags<u32>> {
    let him = stalker(object(g)?).ok_or(NOT_A_STALKER)?;
    Ok(him.fighter.deeds.get())
}

/// # Safety
/// `l` is a state in which the class `game_object` is registered.
pub(crate) unsafe fn offer_stalkers(l: *mut State) {
    use Miss::{Line, Member};

    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Does something with a stalker.
    macro_rules! tell_him {
        ($g:ident, $miss:expr, |$him:ident| $does:expr) => {
            with($g, $miss, Nothing, |$him, _| {
                $does;
                Ok(Nothing)
            })
        };
    }
    macro_rules! ask_him {
        ($g:ident, $miss:expr, $otherwise:expr, |$him:ident| $answer:expr) => {
            with($g, $miss, $otherwise, |$him, _| Ok($answer))
        };
    }
    /// Yes or no for a stalker: a script sets it with an argument and asks without one.
    macro_rules! switch {
        ($g:ident, $member:literal, $which:ident, $on:ident) => {
            tell_him!($g, member($member), |him| him.fighter.set(Setting::$which, $on.into()))
        };
        ($g:ident, $member:literal, $which:ident) => {
            ask_him!($g, member($member), false, |him| him.fighter.get(Setting::$which) != 0)
        };
    }
    /// Does something with whoever has a voice.
    macro_rules! tell_monster {
        ($g:ident, $miss:expr, |$it:ident| $does:expr) => {
            with_voice($g, $miss, Nothing, |$it| {
                $does;
                Nothing
            })
        };
    }

    let functions = functions! {
        // What a script sets for him
        c"can_select_weapon" => |g| switch!(g, "can_select_weapon", CanSelectWeapon), |g, on: bool| switch!(g, "can_select_weapon", CanSelectWeapon, on);
        c"can_throw_grenades" => |g| switch!(g, "can_throw_grenades", CanThrow), |g, on: bool| switch!(g, "can_throw_grenades", CanThrow, on);
        c"take_items_enabled" => |g, on: bool| switch!(g, "take_items_enabled", TakesItems, on), |g| switch!(g, "take_items_enabled", TakesItems);
        c"death_sound_enabled" =>
            |g, on: bool| switch!(g, "death_sound_enabled", HasDeathSound, on),
            |g| switch!(g, "death_sound_enabled", HasDeathSound);
        c"sniper_update_rate" =>
            |g, on: bool| switch!(g, "sniper_update_rate", SniperUpdateRate, on),
            |g| switch!(g, "sniper_update_rate", SniperUpdateRate);
        c"sniper_fire_mode" =>
            |g, on: bool| switch!(g, "sniper_fire_mode", SniperFireMode, on),
            |g| switch!(g, "sniper_fire_mode", SniperFireMode);
        c"set_aim_params" => |g, most: f32, least: f32, slowest: f32, ahead: f32|
            tell_him!(g, Line("CAI_Stalker : cannot access class member set_aim_params!"), |him| {
                him.fighter.set(Setting::AimMaxAngle, most.to_bits());
                him.fighter.set(Setting::AimMinAngle, least.to_bits());
                him.fighter.set(Setting::AimMinSpeed, slowest.to_bits());
                him.fighter.set(Setting::AimPredictTime, ahead.to_bits());
            });
        c"set_fire_queue_scale" => |g, shots: f32, pause: f32|
            tell_him!(g, Line("CAI_Stalker : cannot access class member set_fire_queue_scale!"), |him| {
                him.fighter.set(Setting::BurstSizeScale, shots.to_bits());
                him.fighter.set(Setting::BurstPauseScale, pause.to_bits());
            });
        c"group_throw_time_interval" =>
            |g| ask_him!(g, member("group_throw_time_interval"), 0.0, |him| f64::from(him.his_squad().throw_pause())),
            |g, pause: u32| tell_him!(g, member("group_throw_time_interval"), |him| him.his_squad().set_throw_pause(pause));
        c"register_in_combat" => |g| with(g, member("register_in_combat"), Nothing, |him, o| {
            him.his_squad().set_fighting(o.cast(), true);
            Ok(Nothing)
        });
        c"unregister_in_combat" => |g| with(g, member("unregister_in_combat"), Nothing, |him, o| {
            him.his_squad().set_fighting(o.cast(), false);
            Ok(Nothing)
        });
        c"wounded" =>
            |g| switch!(g, "wounded", IsWounded),
            |g, yes: bool| tell_him!(g, member("wounded"), |him| him.set_wounded(yes));
        c"critically_wounded" =>
            |g| with_npc(g, Member("CCustomMonster", "critically_wounded"), false, |npc| (*npc.living).has_wound());
        c"set_enable_movement_collision" => |g, on: bool| {
            match there(g).and_then(|o| stalker(o)) {
                Some(him) => him.set_solid(on),
                None => complain("CAI_Stalker : cannot set_enable_movement_collision for non CAI_Stalker objects".into()),
            }
            Nothing
        };
        c"rank" => |g| ask_him!(g, member("GetRank"), 0, |him| him.rank()).map(f64::from);
        c"rank_name" => |g| called(g, "rank_name", Text(c"".as_ptr()), |him| Text(him.rank_name()));
        c"get_actor_relation_flags" => |g| relation_flags(g).map(|flags| New(*flags));
        c"set_actor_relation_flags" => |g, flags: ByValue<Flags<u32>>| relation_flags(g).map(|own| {
            *own = flags.0;
            Nothing
        });

        // How he shoots
        c"can_kill_enemy" =>
            |g| ask_him!(g, Line("CAI_Stalker : cannot access class member can_kill_enemy!"), false, |him| him.hits_enemy());
        c"can_kill_member" =>
            |g| ask_him!(g, Line("CAI_Stalker : cannot access class member can_kill_member!"), false, |him| him.hits_member());
        c"fire_make_sense" =>
            |g| ask_him!(g, Line("CAI_Stalker : cannot access class member fire_make_sense!"), false, |him| him.is_fire_worth_it());
        c"aim_bone_id" =>
            |g, bone: Text| tell_him!(g, member("aim_bone_id"), |him| him.set_aim_bone(bone.0)),
            |g| ask_him!(g, member("aim_bone_id"), NO_TEXT, |him| Text(him.aim_bone()));
        c"aim_time" =>
            |g, weapon: Pointer<GameObject>, time: u32| aim_time(g, weapon, Nothing, |hands, weapon| {
                hands.set_aim_time(weapon, time);
                Nothing
            }),
            |g, weapon: Pointer<GameObject>| aim_time(g, weapon, u32::MAX, |hands, weapon| hands.aim_time(weapon)).map(f64::from);
        c"weapon_strapped" =>
            |g| ask_him!(g, Member("CScriptGameObject", "weapon_strapped"), false, |him| him.holds_strapped(true));
        c"weapon_unstrapped" =>
            |g| ask_him!(g, Member("CScriptGameObject", "weapon_unstrapped"), false, |him| him.holds_strapped(false));
        c"is_weapon_going_to_be_strapped" => |g, weapon: Pointer<GameObject>| will_strap(g, weapon);
        c"best_weapon" => |g| ask_him!(g, Member("CScriptEntity", "best_weapon"), Pointer(null_mut()), |him| him.best_of_his());
        c"set_item" =>
            |g, action: Choice| handle(g, action, Pointer(null_mut()), ANY_COUNT, SHORT_PAUSE),
            |g, action: Choice, thing: Pointer<GameObject>| handle(g, action, thing, ANY_COUNT, SHORT_PAUSE),
            |g, action: Choice, thing: Pointer<GameObject>, shots: u32| handle(g, action, thing, shots, SHORT_PAUSE),
            |g, action: Choice, thing: Pointer<GameObject>, shots: u32, pause: u32| handle(g, action, thing, shots, pause);

        // Covers
        c"affect_cover" => |g| called(g, "affect_cover", false, |him| him.brain.affects_cover.get());
        c"best_cover_invalidate" => |g| called(g, "best_cover_invalidate", Nothing, |him| {
            him.fighter.doubt_cover();
            Nothing
        });
        c"find_best_cover" => |g, from: ByValue<Vec3>| cover(g, member("find_best_cover"), |him| him.find_cover(from.0).cast());
        c"best_cover" => |g, place: Vec3, enemy: Vec3, radius: f32, least: f32, most: f32|
            cover(g, Member("CGameObject", "best_cover"), |him| him.cover_from(place, enemy, radius, least, most).cast());
        c"safe_cover" => |g, place: Vec3, radius: f32, least: f32|
            cover(g, Member("CGameObject", "safe_cover"), |him| him.safe_cover(place, radius, least).cast());
        c"use_smart_covers_only" =>
            |g| ask_him!(g, member("use_smart_covers_only"), false, |him| him.best_cover_search().only_smart.get()),
            |g, only: bool| tell_him!(g, member("use_smart_covers_only"), |him| him.best_cover_search().only_smart.set(only));

        // What he plays
        c"add_animation" =>
            |g, name: Text, uses_hands: bool, moves: bool| add_animation(g, name, uses_hands, moves, None),
            |g, name: Text, uses_hands: bool, place: ByValue<Vec3>, turn: ByValue<Vec3>, is_local: bool|
                add_animation(g, name, uses_hands, true, Some((place.0, turn.0, is_local)));
        c"clear_animations" => |g| tell_him!(g, Member("CGameObject", "clear_animations"), |him| him.animations.drop_scripts());
        c"animation_count" => |g|
            ask_him!(g, Member("CGameObject", "animation_count"), -1, |him| him.animations.script_count() as i32).map(f64::from);
        c"special_danger_move" =>
            |g, on: bool| tell_him!(g, member("special_danger_move"), |him| him.animations.set_special(on)),
            |g| ask_him!(g, member("special_danger_move"), false, |him| him.animations.is_special());
        c"animation_slot" => |g| {
            let o = object(g)?;
            let hand = seen(o).and_then(Hand::of);
            if hand.is_none() {
                Member("CHudItem", "animation_slot").tell(o);
            }
            Try::Ok(hand.map_or(-1.0, |hand| f64::from(hand.state().animation_slot as i32)))
        };
        c"get_motion_length" => |g, name: Text| motion_length(g, name);
        c"play_cycle" => |g, name: Text| play(g, name, true), |g, name: Text, mixes_in: bool| play(g, name, mixes_in);
        c"is_hit_anim_playing" => |g| {
            let body = seen(object(g)?).filter(|it| it.is(Kind::EntityAlive)).map_or(null_mut(), |it| support::of(it));
            if body.is_null() {
                complain("CEntityAlive : cannot access class member is_hit_anim_playing!".into());
            }
            Try::Ok(!body.is_null() && xr_rs_body_is_flinching(body.cast()))
        };

        // What he says
        c"add_sound" =>
            |g, prefix: Text, max_count: u32, sort: Choice, priority: u32, mask: u32, kind: u32|
                learn(g, "add_sound", false, Lesson { prefix, max_count, sort: sort.0, priority, mask, kind, bone: HEAD }),
            |g, prefix: Text, max_count: u32, sort: Choice, priority: u32, mask: u32, kind: u32, bone: Text|
                learn(g, "add_sound", false, Lesson { prefix, max_count, sort: sort.0, priority, mask, kind, bone });
        c"add_combat_sound" => |g, prefix: Text, max_count: u32, sort: Choice, priority: u32, mask: u32, kind: u32, bone: Text|
            learn(g, "add_combat_sound", true, Lesson { prefix, max_count, sort: sort.0, priority, mask, kind, bone });
        c"remove_sound" => |g, kind: u32| tell_monster!(g, voice("remove_sound"), |it| it.remove(kind));
        c"set_sound_mask" => |g, mask: u32| tell_monster!(g, voice("set_sound_mask"), |it| it.set_mask(mask));
        c"play_sound" =>
            |g, kind: u32| say(g, kind, AT_ONCE),
            |g, kind: u32, a: u32| say(g, kind, [a, 0, 0, 0, u32::MAX]),
            |g, kind: u32, a: u32, b: u32| say(g, kind, [a, b, 0, 0, u32::MAX]),
            |g, kind: u32, a: u32, b: u32, c: u32| say(g, kind, [a, b, c, 0, u32::MAX]),
            |g, kind: u32, a: u32, b: u32, c: u32, d: u32| say(g, kind, [a, b, c, d, u32::MAX]),
            |g, kind: u32, a: u32, b: u32, c: u32, d: u32, id: u32| say(g, kind, [a, b, c, d, id]);
        c"active_sound_count" => |g| count_sounds(g, false), |g, only_playing: bool| count_sounds(g, only_playing);
        c"sound_prefix" =>
            |g| with_voice(g, Member("CCustomMonster", "sound_prefix"), NO_TEXT, |it| Text(it.prefix())),
            |g, prefix: Text| tell_monster!(g, Member("CCustomMonster", "sound_prefix"), |it| it.set_prefix(voices::text(prefix.0)));

        // What he wears
        c"get_current_outfit" => |g| worn(g, "GetCurrentOutfit", Pointer(null_mut()), |outfit| outfit.object().for_scripts());
        c"get_current_outfit_protection" => |g, kind: i32| worn(g, "GetCurrentOutfitProtection", 0.0, |outfit| {
            Dressed::of(outfit.object()).filter(|_| (0..HITS as i32).contains(&kind)).map_or(0.0, |it| it.holds_off(kind as usize))
        });
    };
    offer::<GameObject>(l, functions);
}
