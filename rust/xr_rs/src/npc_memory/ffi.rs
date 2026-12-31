//! The C interface of what NPCs remember, declared for C++ in `src/xrGame/xr_rs_npc_memory.h`.

use super::dangers::Danger;
use super::ears::Sound;
use super::mind::{CHost, Mind, Shared, World};
use super::sight::Vision;
use super::sounds::{Hearing, Heard};
use super::{find_linked, game, recall_previous, settings, sight, Fields, Hit, Memory, Object, Seen};
use crate::math::Vec3;
use crate::scripts::lua::State;
use crate::scripts::calls::Callback;
use crate::stop::until_thrown;
use crate::weather_config::Section;
use crate::whole::config;
use std::ffi::{c_char, c_int, CStr};
use std::ptr::null;
use std::slice::from_raw_parts;

// SAFETY of all these: C++ passes what these functions have made and it has not freed yet, objects that exist,
// and a host that is valid for the call. Only one thread at a time changes something.

/// Does something with the game. Null for `host`: with the real one. If a script throws, the answer is `T::default()`, and C++ goes on throwing.
unsafe fn with_game<T: Default>(host: *const CHost, mind: &Mind, work: impl FnOnce(World) -> T) -> T {
    if host.is_null() {
        return work(World::of(mind));
    }
    let mut answer = T::default();
    until_thrown(|| answer = work(World::new(host, mind)));
    answer
}

fn address<T>(found: Option<&T>) -> *const T {
    found.map_or(null(), |found| found)
}

/// `danger_table` is the virtual table of `CDangerObject`. `own` is 0 for the player.
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_mind_new(own: Object, is_stalker: i32, danger_table: usize, fields: *const Fields) -> *mut Mind {
    Box::into_raw(Box::new(Mind::new(own, is_stalker != 0, danger_table, *fields)))
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_mind_free(mind: *mut Mind) {
    drop(Box::from_raw(mind));
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_new(fields: *const Fields) -> *mut Shared {
    Box::into_raw(Box::new(Shared::new(*fields)))
}

/// # Safety
/// See above, and no mind may belong to it any more.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_free(squad: *mut Shared) {
    drop(Box::from_raw(squad));
}

/// Functions about one mind that ask the game.
macro_rules! with_the_game {
    ($($(#[$doc:meta])* $name:ident($mind:ident, $w:ident $(, $arg:ident: $what:ty)*) -> $out:ty { $work:expr })*) => {
        $($(#[$doc])*
        /// # Safety
        /// See above.
        #[no_mangle]
        pub unsafe extern "C" fn $name(mind: *const Mind $(, $arg: $what)*, host: *const CHost) -> $out {
            let $mind = &*mind;
            with_game(host, $mind, |$w| $work)
        })*
    };
}

with_the_game! {
    // ---- all of it ----
    xr_rs_npc_update(m, w, time_delta: f32) -> () { m.update(time_delta, w) }
    /// How many bytes it has read. Only the old test programs call it now.
    xr_rs_npc_load(m, w, data: *const u8, size: u32) -> u32 { m.load(from_raw_parts(data, size as usize), w) as u32 }
    xr_rs_npc_stop_waiting(m, w) -> () {{
        m.stop_waiting::<Seen>(w);
        m.stop_waiting::<Heard>(w);
        m.stop_waiting::<Hit>(w);
    }}

    // ---- eyes ----
    xr_rs_npc_look_around(m, w, time_delta: f32) -> () { m.look_around(time_delta, w) }
    xr_rs_npc_notices(m, w, object: Object, time_delta: f32) -> i32 { m.notices(object, time_delta, w).into() }
    xr_rs_npc_see(m, w, object: Object, time_delta: f32) -> () { m.see(object, Some(time_delta), w) }
    xr_rs_npc_expect(m, w, object: Object) -> () { m.expect(object, w) }
    xr_rs_npc_sees(m, w, object: Object, only_last_look: i32) -> i32 { m.sees(object, only_last_look != 0, w).into() }
    xr_rs_npc_view_distance(m, w, object: Object, object_distance: *mut f32) -> f32 {{
        let (distance, to_object) = m.distances(object, w);
        *object_distance = to_object;
        distance
    }}
    xr_rs_npc_brightness(m, w, object: Object) -> f32 { m.brightness(object, w) }
    /// 0 if there is no memory of it afterwards.
    xr_rs_npc_be_told_of(m, w, enemy: Object) -> i32 { m.be_told_of(enemy, w).into() }
    xr_rs_npc_be_told_by(m, w, other: *const Mind, enemy: Object) -> i32 { m.be_told_by(&*other, enemy, w).into() }
    xr_rs_npc_learn_from_friends(m, w) -> i32 { m.learn_from_friends(w).into() }

    // ---- ears and hits ----
    xr_rs_npc_hear(m, w, sound: *const Sound) -> () { m.hear(&*sound, w) }
    xr_rs_npc_feel_hit(m, w, who: Object, amount: f32) -> () { m.feel_hit(who, amount, w) }

    // ---- enemies, things and dangers ----
    xr_rs_npc_is_useful_enemy(m, w, enemy: Object) -> i32 { m.is_useful_enemy(enemy, w).into() }
    xr_rs_npc_next_enemy(m, w, from: *mut u32) -> Object { m.next_enemy(&mut *from, w) }
    xr_rs_npc_rate_enemy(m, w, enemy: Object) -> f32 { m.rate_enemy(enemy, w) }
    xr_rs_npc_check_item(m, w) -> () { m.check_item(w) }
    xr_rs_npc_add_danger(m, w, danger: *const Danger) -> () { m.add_danger(&*danger, w) }
    xr_rs_npc_rate_danger(m, w, danger: *const Danger) -> f32 { m.rate_danger(&*danger, w) }
}

// ---- in the game only ----

/// What a living NPC knows, for a saved game
pub(crate) unsafe fn saved(mind: *const Mind) -> Vec<u8> {
    let mind = &*mind;
    mind.save(World::of(mind))
}

/// It knows that again. How much of it that was
pub(crate) unsafe fn load(mind: *const Mind, from: &[u8]) -> u32 {
    let mind = &*mind;
    mind.load(from, World::of(mind)) as u32
}

/// What an NPC knows. `vision`: its eyes
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_new(own: crate::object::Object, vision: *const crate::senses::Seeing) -> *mut Mind {
    Box::into_raw(Box::new(Mind::of_game(own.address() as usize, own.is(crate::object::Kind::Stalker), vision)))
}

/// Nobody needs it any more. Its NPC is still there.
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_end(mind: *mut Mind) {
    let mind = Box::from_raw(mind);
    if mind.him().is_some() {
        xr_rs_npc_stop_waiting(&*mind, null());
    }
}

/// `reload`: reads all the settings from the section of the NPC, and forgets whom a script was asked about
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_reload(mind: *const Mind, section: *const c_char, what: u32) {
    let mind = &*mind;
    settings::read(mind, &Section::new(&config(), CStr::from_ptr(section)), what);
    if mind.him().is_some() {
        mind.shown.last_enemy_time.set(0);
        mind.shown.last_enemy.set(0);
        mind.shown.last_enemy_change.set(0);
        mind.set_script(Callback::default());
    }
}

/// `reinit`
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_reinit(mind: *const Mind) {
    (*mind).begin();
}

/// `sound`: what he hears. `speaker`: the stalker who says it, or null
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_hears(mind: *const Mind, sound: *const Sound, speaker: Object) {
    (*mind).hear_all(&*sound, speaker, World::of(&*mind));
}

/// `current_state`: how well he sees now
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_vision(mind: *const Mind) -> *const Vision {
    (*mind).vision_now(World::of(&*mind)).as_ptr()
}

/// When he last knew of an object, 0 if he does not
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_last_time(mind: *const Mind, object: Object) -> u32 {
    game::last_time(&*mind, object)
}

/// A script that is asked whom he should fight: a function and an object on the stack of `l`, or none if `l` is null
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_set_script(mind: *const Mind, l: *mut State, function: c_int, with: c_int) {
    (*mind).set_script(if l.is_null() { Callback::default() } else { Callback::at(l, function, with) });
}

/// Joins a squad, or leaves it if there is none.
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_join(mind: *const Mind, squad: *const Shared) {
    (*mind).join(squad);
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_remove_object(mind: *const Mind, object: Object, is_alive: i32) {
    (*mind).remove_object(object, is_alive != 0);
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_is_useful_danger(mind: *const Mind, danger: *const Danger) -> i32 {
    (*mind).is_useful_danger(&*danger).into()
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_ignore_danger(mind: *const Mind, object: Object) {
    (*mind).ignore_danger(object);
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_forget_dangers(mind: *const Mind) {
    (*mind).forget_dangers();
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_set_sound_factor(hearing: *mut Hearing, sound_type: u32, factor: f32) {
    (*hearing).set_factor(sound_type, factor);
}

// ---- what a squad knows ----

/// The newest that the members know of an object, or null.
#[repr(C)]
pub struct CRecalled {
    last: *const Memory,
    /// Who sees it.
    visible: u64,
    is_seen: bool,
    is_heard: bool,
    is_hit: bool,
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_recall(squad: *const Shared, id: u16, out: *mut CRecalled) {
    let squad = &*squad;
    squad.look(|lists| {
        let r = lists.recall(id, &squad.fields);
        out.write(CRecalled {
            last: address(r.last),
            visible: r.seen.map_or(0, |i| lists.seen[i].visible),
            is_seen: r.seen.is_some(),
            is_heard: r.is_heard,
            is_hit: r.is_hit,
        });
    });
}

/// `CAgentMemoryManager::object_information`, or null if there is nothing newer.
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_recall_previous(squad: *const Shared, id: u16, time: u32) -> *const Memory {
    let squad = &*squad;
    squad.look(|lists| address(recall_previous(&lists.seen, &lists.heard, &lists.hits, id, time, &squad.fields)))
}

/// Only for the rig `squad`, which makes up what they know.
///
/// # Safety
/// See above.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_take(squad: *const Shared, seen: *const Seen, heard: *const Heard, hits: *const Hit, counts: *const [u32; 3]) {
    let counts = *counts;
    (*squad).change(|lists| {
        lists.seen = (0..counts[0] as usize).map(|i| seen.add(i).read_unaligned()).collect();
        lists.heard = (0..counts[1] as usize).map(|i| heard.add(i).read_unaligned()).collect();
        lists.hits = (0..counts[2] as usize).map(|i| hits.add(i).read_unaligned()).collect();
    });
}

/// The one about this object, or null.
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_seen_of(squad: *const Shared, object: Object) -> *const Seen {
    let squad = &*squad;
    squad.look(|lists| address(find_linked(&lists.seen, object, &squad.fields).map(|i| &lists.seen[i])))
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_hit_of(squad: *const Shared, object: Object) -> *const Hit {
    let squad = &*squad;
    squad.look(|lists| address(find_linked(&lists.hits, object, &squad.fields).map(|i| &lists.hits[i])))
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_share(squad: *const Shared, in_combat: u64) {
    (*squad).change(|lists| lists.share(in_combat));
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_drop_member(squad: *const Shared, gone: u64) {
    (*squad).change(|lists| lists.drop_member(gone));
}

/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_squad_tell(squad: *const Shared, id: u16, mask: u64) {
    let squad = &*squad;
    squad.change(|lists| lists.tell(id, mask, &squad.fields));
}

/// Does somebody who looks to `yaw` have a place in view?
///
/// # Safety
/// See above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_npc_in_view(from: *const Vec3, to: *const Vec3, yaw: f32, field_of_view: f32) -> i32 {
    sight::is_in_view(*from, *to, yaw, field_of_view).into()
}
