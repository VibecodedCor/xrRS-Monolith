//! What scripts ask and tell somebody about what he sees, hears and remembers, and whom he fights: `memory_time`, `see`,
//! `set_sound_threshold` and their likes of `game_object`.
//!
//! All of that is in the [`Mind`] of an NPC or the player, which is Rust's own, so most of it is read and written right here. The
//! engine is asked who somebody is, and what a look at the level tells.

use crate::common_npc::Npc;
use super::bind::offer::{known, offer, overload, Answer, Constant, Known, New, Nothing, Pointer, Text};
use super::lua::{lua, State, GLOBALS};
use super::objects::{self, object, part, somebody, Kind, Name};
use super::owners::{complain, given, shown, Miss, Object, Try, G};
use super::records::GameObject;
use crate::crews::mind;
use crate::math::Vec3;
use crate::npc_memory::dangers::Danger;
use crate::npc_memory::mind::{List, Mind, World};
use crate::npc_memory::sight::Glimpse;
use crate::npc_memory::sounds::Heard;
use crate::npc_memory::{find_linked, settings, Hit, Memory, Seen};
use crate::weather_config::Section;
use crate::whole::config;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::null_mut;

known!(Seen = "CVisibleObject@", Heard = "CSoundObject@", Hit = "CHitObject@", Glimpse = "CNotYetVisibleObject@", Danger = "CDangerObject@");

/// The player or an NPC
#[derive(Clone, Copy)]
struct Senses {
    mind: &'static Mind,
    is_npc: bool,
}

/// `ENpcSettings`
const EARS: u32 = 4;
const IGNORED_RATING: u32 = 16;
const IGNORED_DISTANCE: u32 = 32;

const NOTHING_TO_GIVE: &str = "neither the player nor an NPC";

impl Senses {
    fn mind(&self) -> &'static Mind {
        self.mind
    }
    fn world(&self) -> World<'static> {
        World::of(self.mind)
    }
    /// Reads some of its settings again. `what`: the bits of `ENpcSettings`
    unsafe fn read(&self, what: u32) {
        if let Some(him) = self.mind.him() {
            let name = him.section();
            settings::read(self.mind, &Section::new(&config(), CStr::from_ptr(name.c_text())), what);
        }
    }
}

unsafe fn senses(o: *mut Object) -> Option<Senses> {
    let mind = mind(crate::object::Object::new(o.cast())?)?;
    Some(Senses { mind, is_npc: mind.him().is_some() })
}

/// The same without the player
unsafe fn npc(o: *mut Object) -> Option<Senses> {
    senses(o).filter(|it| it.is_npc)
}

unsafe fn section(o: *mut Object) -> String {
    shown(objects::name_of(o, Name::Section))
}

/// Of the player or an NPC
unsafe fn with<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Senses) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match senses(o) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn with_npc<T>(g: G, miss: Miss, otherwise: T, does: impl FnOnce(Senses) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match npc(o) {
        Some(it) => does(it),
        None => {
            miss.tell(o);
            otherwise
        }
    })
}

unsafe fn with_stalker<T>(g: G, member: &'static str, otherwise: T, does: impl FnOnce(Senses) -> T) -> Try<T> {
    let o = object(g)?;
    Ok(match part(o, Kind::Stalker).and_then(|_| npc(o)) {
        Some(it) => does(it),
        None => {
            Miss::Member("CAI_Stalker", member).tell(o);
            otherwise
        }
    })
}

unsafe fn is_alive(o: *mut Object) -> bool {
    somebody(o).is_some_and(|it| (*it.condition).health > 0.0)
}

unsafe fn face(o: usize) -> Pointer<GameObject> {
    crate::npc_memory::game::face(crate::object::Object::new(o as *mut c_void))
}

/// The last time and place of `what` that somebody knows of. An NPC knows what it has seen, heard or felt as long as it lives, and
/// the player only what he has seen.
unsafe fn known_of<T>(g: G, what: Pointer<GameObject>, member: &'static str, never: T, does: impl FnOnce(&Memory) -> T) -> Try<T> {
    let o = object(g)?;
    let Some(it) = senses(o) else {
        Miss::Member("CScriptEntity", member).tell(o);
        return Ok(never);
    };
    let what = given(what)? as usize;
    let mind = it.mind();
    let Some(shared) = mind.shared().filter(|_| !it.is_npc || is_alive(o)) else {
        return Ok(never);
    };
    Ok(shared.look(|lists| {
        let last = if !it.is_npc {
            find_linked(&lists.seen, what, &shared.fields).map(|i| &lists.seen[i].memory)
        } else {
            lists.recall(shared.fields.id(what), &shared.fields).last
        };
        last.map_or(never, does)
    }))
}

unsafe fn sees(g: G, what: Pointer<GameObject>) -> Try<bool> {
    let o = object(g)?;
    if somebody(o).is_some_and(|it| it.is_alive_kind && (*it.condition).health <= 0.0) {
        complain("CheckObjectVisibility: CScriptGameObject : cannot check visibility of dead object!".into());
        return Ok(false);
    }
    let is_scripted = part(o, Kind::Scripted).is_some();
    if !is_scripted && part(o, Kind::Actor).is_none() {
        Miss::Member("CScriptGameObject", "CheckObjectVisibility").tell(o);
        return Ok(false);
    }
    let what = given(what)?;
    // Traders take orders of scripts too, but have no eyes.
    Ok(senses(o).is_some_and(|it| it.mind().sees(what as usize, false, it.world())))
}

/// Has it seen something of this section?
unsafe fn sees_any(g: G, wanted: Text) -> Try<bool> {
    with_npc(g, Miss::Member("CScriptGameObject", "CheckTypeVisibility"), false, |it| {
        let wanted = CStr::from_ptr(wanted.0);
        it.mind().shared().is_some_and(|shared| {
            shared.look(|lists| {
                lists.seen.iter().any(|seen| {
                    let section = objects::name_of(seen.memory.object as *mut Object, Name::Section);
                    !section.0.is_null() && CStr::from_ptr(section.0) == wanted
                })
            })
        })
    })
}

/// How far away it would see something, or how bright that is
unsafe fn measure(
    g: G,
    what: Pointer<GameObject>,
    member: &str,
    by: fn(&Mind, usize, World) -> f32,
) -> Try<f32> {
    let o = object(g)?;
    if what.0.is_null() {
        complain(format!("CGameObject [{}]: {member} called with a null object!", section(o)));
        return Ok(0.0);
    }
    let Some(it) = senses(o) else {
        complain(format!("CGameObject [{}]: {member} requires an actor or monster!", section(o)));
        return Ok(0.0);
    };
    Ok(by(it.mind(), given(what)? as usize, it.world()))
}

/// What an NPC has chosen. Nil for all others, also for one that is gone.
unsafe fn best<T>(g: G, of: impl FnOnce(&Mind) -> Option<T>) -> Option<T> {
    let it = objects::there(g).and_then(|o| npc(o))?;
    of(it.mind())
}

unsafe fn best_enemy(g: G) -> Option<Pointer<GameObject>> {
    best(g, |mind| {
        let given = mind.shown.given_enemy.get();
        let enemy = if given != 0 && is_alive(given as *mut Object) { given } else { mind.shown.enemy.get() };
        Some(face(enemy))
    })
}

unsafe fn target(g: G, corpse: bool, member: &'static str) -> Try<Pointer<GameObject>> {
    let o = object(g)?;
    let it = npc(o).filter(|_| corpse || is_alive(o));
    if it.is_none() {
        Miss::Member("CScriptGameObject", member).tell(o);
    }
    let whom = it.and_then(|it| it.mind().him()).and_then(Npc::of).and_then(|him| him.nature().whom(corpse));
    Ok(whom.filter(|whom| !whom.goes()).map_or(Pointer(null_mut()), |whom| whom.for_scripts()))
}

/// As if it had been seen
fn make_known(it: Senses, enemy: *mut c_void) {
    if !it.mind().be_told_of(enemy as usize, it.world()) {
        crate::configs::log(b"![CMemoryManager::make_object_visible_somewhen] tried to make obj1 visible, but its nullptr");
    }
}

unsafe fn make_object_known(g: G, enemy: Pointer<GameObject>) -> Try<Nothing> {
    const MEMBER: &str = "make_object_visible_somewhen";
    let o = object(g)?;
    let Some(it) = part(o, Kind::Stalker).and_then(|_| npc(o)) else {
        Miss::Member("CAI_Stalker", MEMBER).tell(o);
        return Ok(Nothing);
    };
    match part(given(enemy)?, Kind::EntityAlive) {
        Some(enemy) => make_known(it, enemy),
        None => Miss::Member("CEntityAlive", MEMBER).tell(o),
    }
    Ok(Nothing)
}

/// The same for mods that want a stalker to fight somebody: who counts as seen comes far before who was only heard or felt when it
/// chooses, so telling it of a hit is not enough.
unsafe fn make_enemy_known(g: G, enemy: Pointer<GameObject>) -> Try<Nothing> {
    let o = object(g)?;
    let Some(it) = part(o, Kind::Stalker).and_then(|_| npc(o)) else {
        complain("CAI_Stalker : cannot access class member make_enemy_visible!".into());
        return Ok(Nothing);
    };
    if enemy.0.is_null() {
        complain("CAI_Stalker : make_enemy_visible : enemy is nil!".into());
        return Ok(Nothing);
    }
    match part(given(enemy)?, Kind::EntityAlive) {
        Some(enemy) => make_known(it, enemy),
        None => complain("CAI_Stalker : make_enemy_visible : enemy is not an alive entity!".into()),
    }
    Ok(Nothing)
}

/// All that is in a list, one after the other, for the `for` of a script (`return_stl_iterator`). Each is a copy. As with C++, the
/// list must not grow meanwhile.
struct Each<T> {
    at: *const T,
    end: *const T,
}

impl<T> Each<T> {
    fn of(list: &[T]) -> Self {
        let all = list.as_ptr_range();
        Each { at: all.start, end: all.end }
    }
    fn shown(list: &List<T>) -> Self {
        let (data, count) = list.shown();
        Each { at: data, end: data.wrapping_add(count) }
    }
}

unsafe extern "C-unwind" fn next<T: Known + Copy>(l: *mut State) -> c_int {
    let each = &mut *(lua().touserdata)(l, GLOBALS - 1).cast::<Each<T>>();
    if each.at == each.end {
        (lua().pushnil)(l);
        return 1;
    }
    let it = each.at.read();
    each.at = each.at.add(1);
    New(it).give(l)
}

impl<T: Known + Copy> Answer for Each<T> {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().newuserdata)(l, size_of::<Self>()).cast::<Self>().write(self);
        (lua().pushcclosure)(l, next::<T>, 1);
        1
    }
}

/// The lists have nothing to give for what is neither the player nor an NPC. The game ended there.
unsafe fn list<T>(g: G, player_too: bool, member: &'static str, of: impl FnOnce(&Mind) -> Each<T>) -> Try<Each<T>> {
    let o = object(g)?;
    match senses(o).filter(|it| player_too || it.is_npc) {
        Some(it) => Ok(of(it.mind())),
        None => {
            Miss::Member("CGameObject", member).tell(o);
            Err(NOTHING_TO_GIVE)
        }
    }
}

fn not_below_zero(x: f32) -> f32 {
    if x < 0.0 {
        0.0
    } else {
        x
    }
}

/// # Safety
/// `l` is a state in which C++ has registered the class `game_object`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_scripts_offer_senses(l: *mut State) {
    macro_rules! functions {
        ($($name:literal => $(|$g:ident $(, $a:ident: $t:ty)*| $does:expr),+;)*) => {
            vec![$(($name, vec![$(overload(|$g: G $(, $a: $t)*| unsafe { $does })),+])),*]
        };
    }
    /// Sets something of the mind.
    macro_rules! set {
        ($with:ident, $g:ident, $miss:expr, |$mind:ident| $does:expr) => {
            $with($g, $miss, Nothing, |it| {
                let $mind = &it.mind().shown;
                $does;
                Nothing
            })
        };
    }
    /// Changes what somebody hears.
    macro_rules! hearing {
        ($g:ident, $miss:expr, |$hearing:ident| $does:expr) => {
            set!(with_npc, $g, $miss, |mind| {
                let mut $hearing = mind.hearing.get();
                $does;
                mind.hearing.set($hearing);
            })
        };
    }
    use Miss::{Line, Member};
    const EYES: &str = "CVisualMemoryManager";
    const HEARING: &str = "CSoundMemoryManager";

    let functions = functions! {
        c"see" => |g, what: Pointer<GameObject>| sees(g, what), |g, section: Text| sees_any(g, section);
        c"get_object_visible_distance" => |g, what: Pointer<GameObject>| measure(g, what, "GetObjectVisibleDistance", |mind, what, w| mind.distances(what, w).0);
        c"get_object_luminocity" => |g, what: Pointer<GameObject>| measure(g, what, "GetObjectLuminocity", Mind::brightness);
        c"set_visual_memory_enabled" => |g, on: bool| {
            let o = object(g)?;
            match senses(o) {
                Some(it) => it.mind().shown.is_looking.set(on),
                None => complain(format!("CCustomMonster[{}]: cannot access class member SetVisualMemoryEnabled!", section(o))),
            }
            Try::Ok(Nothing)
        };
        c"enable_vision" => |g, on: bool| set!(with, g, Member(EYES, "enable_vision"), |mind| mind.is_looking.set(on));
        c"vision_enabled" => |g| with(g, Member(EYES, "vision_enabled"), false, |it| it.mind().shown.is_looking.get());
        c"visibility_threshold" => |g| {
            let o = object(g)?;
            match senses(o) {
                Some(it) => Ok(it.mind().vision(it.world()).visibility_threshold),
                None => {
                    Member("CGameObject", "visibility_threshold").tell(o);
                    Err(NOTHING_TO_GIVE)
                }
            }
        };
        c"set_vision_speed" => |g, speed: f32|
            set!(with, g, Line("CCustomMonster : cannot access class member set_vision_speed!"), |mind| mind.vision_speed.set(not_below_zero(speed)));
        c"set_view_distance_factor" => |g, factor: f32| set!(
            with, g, Line("CCustomMonster : cannot access class member set_view_distance_factor!"),
            |mind| mind.view_distance_factor.set(not_below_zero(factor))
        );

        c"memory_time" => |g, what: Pointer<GameObject>| known_of(g, what, "memory_time", 0, |memory| memory.time).map(f64::from);
        c"memory_position" => |g, what: Pointer<GameObject>|
            known_of(g, what, "memory_position", Vec3::ZERO, |memory| memory.object_place.position).map(New);
        c"enable_memory_object" => |g, what: Pointer<GameObject>, on: bool| {
            let o = object(g)?;
            match npc(o) {
                Some(it) => it.mind().enable(given(what)? as usize, on),
                None => Member("CGameObject", "enable_memory_object").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"memory_remove_links" => |g, what: Pointer<GameObject>| {
            let o = object(g)?;
            match senses(o) {
                Some(it) => it.mind().remove_object(given(what)? as usize, !it.is_npc || is_alive(o)),
                None => Member("CGameObject", "memory_remove_links").tell(o),
            }
            Try::Ok(Nothing)
        };
        c"memory_visible_objects" => |g| list(g, true, "memory_visible_objects", |mind| {
            mind.shared().map_or(Each::of(&[]), |shared| shared.look(|lists| Each::of(&lists.seen)))
        });
        c"memory_sound_objects" => |g| list(g, false, "memory_sound_objects", |mind| {
            mind.shared().map_or(Each::of(&[]), |shared| shared.look(|lists| Each::of(&lists.heard)))
        });
        c"memory_hit_objects" => |g| list(g, false, "memory_hit_objects", |mind| {
            mind.shared().map_or(Each::of(&[]), |shared| shared.look(|lists| Each::of(&lists.hits)))
        });
        c"not_yet_visible_objects" => |g| list(g, true, "not_yet_visible_objects", |mind| Each::shown(&mind.shown.glimpses));
        c"make_object_visible_somewhen" => |g, enemy: Pointer<GameObject>| make_object_known(g, enemy);
        c"make_enemy_visible" => |g, enemy: Pointer<GameObject>| make_enemy_known(g, enemy);

        c"set_sound_threshold" => |g, to: f32| hearing!(g, Member(HEARING, "set_sound_threshold"), |hearing| hearing.threshold = to);
        c"restore_sound_threshold" => |g|
            hearing!(g, Member(HEARING, "restore_sound_threshold"), |hearing| hearing.threshold = hearing.min_threshold);
        c"set_sound_threshold_floor" => |g, to: f32|
            hearing!(g, Line("CSoundMemoryManager : cannot access class member set_sound_threshold_floor!"), |hearing| {
                hearing.min_threshold = to;
                hearing.threshold = to;
            });
        c"set_sound_factor" => |g, kind: i32, factor: f32|
            hearing!(g, Line("CSoundMemoryManager : cannot access class member set_sound_factor!"), |hearing| hearing.set_factor(kind as u32, factor));
        // Reads the lowest threshold and the factors anew, as when it comes into the world
        c"restore_hearing" => |g| with_npc(g, Line("CSoundMemoryManager : cannot access class member restore_hearing!"), Nothing, |it| {
            it.read(EARS);
            let mind = &it.mind().shown;
            let mut hearing = mind.hearing.get();
            hearing.threshold = hearing.min_threshold;
            mind.hearing.set(hearing);
            Nothing
        });
        c"get_sound_threshold" => |g|
            with_npc(g, Line("CSoundMemoryManager : cannot access class member get_sound_threshold!"), -1.0, |it| it.mind().shown.hearing.get().threshold);

        c"best_enemy" => |g| best_enemy(g);
        c"best_item" => |g| best(g, |mind| Some(face(mind.shown.item.get())));
        c"best_danger" => |g| best(g, |mind| {
            let danger = mind.shown.danger.get();
            (!danger.is_null()).then_some(Constant(danger))
        });
        c"get_enemy" => |g| target(g, false, "GetEnemy");
        c"get_corpse" => |g| target(g, true, "GetCorpse");
        c"is_there_items_to_pickup" => |g| with_stalker(g, "is_there_items_to_pickup", false, |it| it.mind().shown.item.get() != 0);
        c"set_visible_enemy_bias" => |g, player: f32, others: f32|
            set!(with_npc, g, Line("CCustomMonster : cannot access class member set_visible_enemy_bias!"), |mind| {
                let [hit, hit_distance, ..] = mind.bias.get();
                mind.bias.set([hit, hit_distance, player, others]);
            });
        c"set_hit_redirect" => |g, max: f32, falloff: f32|
            set!(with_npc, g, Line("CCustomMonster : cannot access class member set_hit_redirect!"), |mind| {
                let [.., player, others] = mind.bias.get();
                mind.bias.set([max, if falloff > 0.0 { falloff } else { 60.0 }, player, others]);
            });
        c"ignore_monster_threshold" =>
            |g, to: f32| set!(with_stalker, g, "set_ignore_monster_threshold", |mind| mind.ignored_rating.set(if to < 0.0 { 0.0 } else if to > 1.0 { 1.0 } else { to })),
            |g| with_stalker(g, "ignore_monster_threshold", 0.0, |it| it.mind().shown.ignored_rating.get());
        c"restore_ignore_monster_threshold" => |g| with_stalker(g, "restore_ignore_monster_threshold", Nothing, |it| {
            it.read(IGNORED_RATING);
            Nothing
        });
        c"max_ignore_monster_distance" =>
            |g, to: f32| set!(with_stalker, g, "set_max_ignore_monster_distance", |mind| mind.ignored_distance.set(to)),
            |g| with_stalker(g, "max_ignore_monster_distance", 0.0, |it| it.mind().shown.ignored_distance.get());
        c"restore_max_ignore_monster_distance" => |g| with_stalker(g, "restore_max_ignore_monster_distance", Nothing, |it| {
            it.read(IGNORED_DISTANCE);
            Nothing
        });
    };
    offer::<GameObject>(l, functions);
}
