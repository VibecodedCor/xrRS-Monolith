//! What scripts ask the offline world, `alife():object(id)` and the like.
//!
//! An object that a script made is that script's own object, all others are shown as `cse_alife_dynamic_object`.

use super::bind::object::Object;
use super::bind::offer::{free, known, offer, offer_to_all, overload, Answer, Pointer};
use super::bind::registry::{class_of, TypeInfo};
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::engine::engine;
use super::lua::{lua, State};
use super::server_classes::shown;
use crate::alife::game;
use crate::alife::life::{Face, Life, List};
use crate::alife::simulator::{xr_rs_alife, Simulator};
use crate::configs::log;
use crate::entities::kinds::Kind;
use crate::entities::object::fields_of;
use core::ffi::{c_int, c_void};

struct Nobody;
known!(Simulator = "CALifeSimulator@", Nobody);

const NOBODY: u16 = u16::MAX;
/// `INVALID_STORY_ID`
const NO_STORY: u32 = u32::MAX;

/// There is one world at a time, whichever a script has.
pub(super) unsafe fn life(_: *const Simulator) -> *const Life {
    game::life()
}

/// An object as scripts see it, nil for none
pub(super) struct Seen(pub Face);

/// `script` is what a script has for the object, null if no script made it.
pub(super) unsafe fn show(l: *mut State, script: *const *const Weak, at: *mut c_void, class: TypeInfo) {
    if script.is_null() {
        Object::push(l, at, &*class_of(l, class), 0, None);
    } else {
        (**script).get(l);
    }
}

impl Answer for Seen {
    unsafe fn give(self, l: *mut State) -> c_int {
        shown(fields_of(self.0), Kind::ALifeDynamicObject).give(l)
    }
}

/// The player, the same way
struct Player(Face);

impl Answer for Player {
    unsafe fn give(self, l: *mut State) -> c_int {
        shown(fields_of(self.0), Kind::ALifeCreatureActor).give(l)
    }
}

unsafe fn object(world: *const Simulator, id: u16) -> Seen {
    if id == NOBODY {
        log(b"alife():object(id) ! invalid id specified");
        engine().print_stack();
        return Seen(core::ptr::null_mut());
    }
    Seen((*life(world)).objects.face(id))
}

unsafe fn of_story(world: *const Simulator, story: u32) -> Seen {
    let face = if story == NO_STORY { None } else { (*life(world)).story(story) };
    Seen(face.unwrap_or(core::ptr::null_mut()))
}

/// A table of all objects or their numbers, by number or one after the other
struct All {
    life: *const Life,
    numbers_only: bool,
    by_number: bool,
    with_player: bool,
}

impl Answer for All {
    unsafe fn give(self, l: *mut State) -> c_int {
        let lua = lua();
        (lua.createtable)(l, 0, 0);
        let objects = &raw const (*self.life).objects;
        let mut next = u32::from(!self.with_player);
        let mut place = 1;
        while let Some((id, face)) = (*objects).from(next) {
            next = u32::from(id) + 1;
            (lua.pushnumber)(l, if self.by_number { f64::from(id) } else { f64::from(place) });
            if !self.numbers_only {
                Seen(face).give(l);
            } else {
                // The number 1 and not `true`, as it has always been
                (lua.pushnumber)(l, if self.by_number { 1.0 } else { f64::from(id) });
            }
            (lua.rawset)(l, -3);
            place += 1;
        }
        1
    }
}

/// # Safety
/// The classes of the engine are being offered.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_offer_offline(l: *mut State) {
    type World = *const Simulator;
    // Only names for scripts: nothing makes such an object.
    Whole::<Nobody>::new(c"alife_object_iterator").register(l, None);
    Whole::<Nobody>::new(c"alife_object_without_actor_iterator").register(l, None);
    Whole::<Simulator>::new(c"alife_simulator").register(l, None);
    offer_to_all(l, &[(c"alife", free(|| Pointer(xr_rs_alife())))]);
    offer::<Simulator>(
        l,
        vec![
            (c"last_save_ok", vec![overload(|world: World| unsafe { (*life(world)).world.is_saved })]),
            (c"valid_object_id", vec![overload(|_: World, id: u16| id != NOBODY)]),
            (
                c"object",
                vec![
                    overload(|world: World, id: u16| unsafe { object(world, id) }),
                    overload(|world: World, id: u16, _may_miss: bool| Seen(unsafe { (*life(world)).objects.face(id) })),
                ],
            ),
            (c"story_object", vec![overload(|world: World, story: u32| unsafe { of_story(world, story) })]),
            (c"actor", vec![overload(|world: World| Player(unsafe { (*life(world)).actor.unwrap_or(core::ptr::null_mut()) }))]),
            (c"object_count", vec![overload(|world: World| f64::from(unsafe { (*life(world)).size(List::Objects, 0) } as u16))]),
            (
                c"object_ids",
                vec![overload(|world: World, by_number: bool, with_player: bool| All {
                    life: unsafe { life(world) },
                    numbers_only: true,
                    by_number,
                    with_player,
                })],
            ),
            (
                c"objects",
                vec![overload(|world: World, by_number: bool, with_player: bool| All {
                    life: unsafe { life(world) },
                    numbers_only: false,
                    by_number,
                    with_player,
                })],
            ),
        ],
    );
}
