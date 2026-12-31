//! The classes of server objects as scripts see them, `cse_abstract`, `cse_alife_smart_zone` and the others. A script makes objects of
//! them, derives classes of its own and does some things in its own way; what the engine does itself is there for it by the name of the
//! class: `cse_alife_smart_zone.on_register(self)`. Was in `src/xrServerEntities/xrServer_Objects*_script*.cpp` and
//! `xrServer_script_macroses.h`.
//!
//! All classes are one table, [`SEEN`]. What an object does is asked of the engine, which asks its script first
//! ([`crate::entities::object`]). What a class does itself is asked with its [`Kind`]. [`body`] makes an object and knows where its parts are.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::call::{Callable, OnStack, Overload};
use super::bind::class::{register, BaseOf, Constructor, Description, Destructor, Named, OnField};
use super::bind::ffi::{xr_rs_bind_cast, xr_rs_bind_fits, Constness};
use super::bind::object::Object;
use super::bind::offer::{known, marked, only_read, Answer, Any, Argument, Nothing, Pointer, Text, There, Value};
use super::bind::registry::{named, TypeInfo};
use super::bind::weak::Weak;
use super::bind::whole::Whole;
use super::configs::Config;
use super::journeys::{HumanBrain, Task};
use super::lua::{lua, State, GLOBALS};
use super::offline::show;
use super::remembered::Turned;
use super::calls::Kept;
use crate::engine_device::has_level;
use crate::entities::body::{self, whose};
use crate::entities::answers::Question;
use crate::entities::fields::{
    set_text, ALifeCreatureAbstractFields, ALifeInventoryItemFields, ALifeItemWeaponFields, ALifeLevelChangerFields, ALifeMonsterAbstractFields,
    ALifeObjectFields, ALifeStationaryMgunFields, ALifeTraderAbstractFields, AbstractFields, Entity, MovementFields, SmartCoverFields, VisualFields,
};
use crate::alife::game::{life, settings};
use crate::entities::brain::Brain;
use crate::entities::cast::{character_with, xr_rs_cast_choose};
use crate::entities::kinds::Kind;
use crate::entities::object::{fields_of, Deed};
use crate::items::owner::Owner;
use crate::math::Vec3;
use crate::net_packet::NetPacket;
use crate::rules::relations::{xr_rs_people_name, By};
use crate::whole::game;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::marker::PhantomData;
use core::ptr::{null, null_mut};
use core::sync::atomic::AtomicPtr;

/// Objects by their place, as somebody is given to a function or comes back from one. The names are those of the [`Kind`].
pub struct Abstract([u8; 0]);
pub struct Monster([u8; 0]);
pub struct Weapon([u8; 0]);
/// The parts that have functions of their own
pub struct Visual([u8; 0]);
pub struct Item([u8; 0]);
pub struct Trader([u8; 0]);
/// Somebody in a squad
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Member {
    id: u16,
    object: *mut Monster,
}
known!(Abstract = "CSE_Abstract@", Monster = "CSE_ALifeMonsterAbstract@", Weapon = "CSE_ALifeItemWeapon@", Visual = "CSE_Visual@", Item = "CSE_ALifeInventoryItem@", Trader = "CSE_ALifeTraderAbstract@", Member);

const COUNT: usize = Kind::ALL.len();

type E = *mut AbstractFields;

fn log(line: impl Into<Vec<u8>>) {
    crate::configs::log(&line.into());
}

/// A server object whose function a script calls, and the class that it belongs to
#[derive(Clone, Copy)]
struct Me {
    at: E,
    kind: Kind,
}

impl Me {
    unsafe fn ammo_magsize(&self) -> u16 {
        let section = settings().section(self.it().of::<AbstractFields>().name.text());
        section.and_then(|section| section.line(b"ammo_mag_size")).map_or(0, |line| crate::num::atoi(line.second.text()) as u16)
    }

    unsafe fn it(&self) -> Entity<'static> {
        Entity::new(self.at)
    }
}

/// Bytes as they are, whatever language they are in
fn line(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn bytes(at: *const c_char) -> &'static [u8] {
    if at.is_null() {
        b"(null)"
    } else {
        // SAFETY: as above
        unsafe { CStr::from_ptr(at) }.to_bytes()
    }
}

/// An object as the class that a function in C++ gives it as. One of a script is what it is there.
pub struct Shown {
    at: E,
    kind: Kind,
}

impl Answer for Shown {
    unsafe fn give(self, l: *mut State) -> c_int {
        if self.at.is_null() {
            (lua().pushnil)(l);
        } else {
            show(l, (*self.at).script, self.at.cast(), type_of(self.kind));
        }
        1
    }
}

pub fn shown(at: E, kind: Kind) -> Shown {
    Shown { at, kind }
}

// ---- functions that know the class that they belong to ----

/// `|me, x: f32, ...| answer`, which has nothing to remember, so that its type is enough to call it
trait Does<A>: Copy + 'static {
    const ARITY: c_int;
    unsafe fn fits(l: *mut State) -> c_int;
    unsafe fn run(l: *mut State, me: Me) -> c_int;
}

macro_rules! does {
    ($($arg:ident $at:literal),*; $arity:literal) => {
        impl<F: Fn(Me, $($arg),*) -> R + Copy + 'static, R: Answer, $($arg: Argument),*> Does<(R, $($arg,)*)> for F {
            const ARITY: c_int = $arity;
            unsafe fn fits(_l: *mut State) -> c_int {
                let steps = 0;
                $(let more = $arg::fits(_l, $at);
                if more < 0 { return -1; }
                let steps = steps + more;)*
                steps
            }
            #[allow(non_snake_case)]
            unsafe fn run(l: *mut State, me: Me) -> c_int {
                const { assert!(size_of::<F>() == 0) };
                $(let $arg = $arg::get(l, $at);)*
                core::mem::zeroed::<F>()(me, $($arg),*).give(l)
            }
        }
    };
}
does!(; 1);
does!(A 2; 2);
does!(A 2, B 3; 3);

/// What [`fits`] and [`run`] are told: the type, the kind, and whether the object may be a constant. Of the fourth place see [`mark`].
type Told = [usize; 4];

unsafe extern "C-unwind" fn fits<A, F: Does<A>>(l: *mut State, data: *const c_void) -> c_int {
    let [info, _, constant, _] = *data.cast::<Told>();
    // This takes any object for a function that promises not to change it, if there is another of the name. Scripts may live on that.
    let steps = xr_rs_bind_fits(l, 1, info as TypeInfo, if constant != 0 { Constness::RatherConstant } else { Constness::NoConstant });
    if steps < 0 {
        return -1;
    }
    let more = F::fits(l);
    if more < 0 {
        -1
    } else {
        steps + more
    }
}

unsafe extern "C-unwind" fn run<A, F: Does<A>>(l: *mut State, data: *const c_void) -> c_int {
    let [info, kind, ..] = *data.cast::<Told>();
    let object = (lua().touserdata)(l, 1).cast::<Object>();
    if object.is_null() {
        lua().push(l, b"an object is missing, there is something else in place 1");
        (lua().error)(l);
    }
    (*object).must_stand(l);
    let at = xr_rs_bind_cast(&*object, info as TypeInfo);
    F::run(l, Me { at: at.cast(), kind: Kind::ALL[kind] })
}

/// A function that is told about its class in [`Table::add`]
fn does<A, F: Does<A>>(_: F) -> Overload {
    Overload {
        arity: F::ARITY,
        is_const: 0,
        fits: Callable { run: Some(fits::<A, F> as OnStack), data: [0, 0, 0, mark(F::ARITY, false)] },
        call: Callable { run: Some(run::<A, F>), data: [0; 4] },
        call_default: Callable { run: None, data: [0; 4] },
    }
}

/// The same for one that does not change the object
fn asks<A, F: Does<A>>(f: F) -> Overload {
    let mut overload = marked(mark(F::ARITY, true), does(f));
    overload.is_const = 1;
    overload
}

/// A derived class has the function instead of the one of its base if both take the same, which all with the same number of arguments do.
const fn mark(arity: c_int, constant: bool) -> usize {
    1 + arity as usize * 2 + constant as usize
}

/// One that was a function in C++ and no member of the class: it stands beside that of the base, and the nearer one is called.
fn beside(overload: Overload) -> Overload {
    marked(0, overload)
}

/// One that scripts replace. `itself` is what a script gets that calls the function of the class.
fn or_own<A, F: Does<A>>(overload: Overload, _: F) -> Overload {
    Overload { call_default: Callable { run: Some(run::<A, F>), data: [0; 4] }, ..overload }
}

// ---- fields ----

/// Reads: `|me| value`, and writes: `|me, value|`
struct Fields<F>(PhantomData<F>);

impl<F> Fields<F> {
    unsafe extern "C-unwind" fn read<V: Value>(l: *mut State, offset: isize, data: *const c_void) -> c_int
    where
        F: Fn(Me) -> V,
    {
        core::mem::zeroed::<F>()(owner(l, offset, data)).show(l);
        1
    }

    unsafe extern "C-unwind" fn write<V: Argument>(l: *mut State, offset: isize, data: *const c_void) -> c_int
    where
        F: Fn(Me, V),
    {
        let value = V::get(l, 3);
        core::mem::zeroed::<F>()(owner(l, offset, data), value);
        0
    }
}

unsafe fn owner(l: *mut State, offset: isize, data: *const c_void) -> Me {
    let [_, kind, ..] = *data.cast::<Told>();
    let object = &*(lua().touserdata)(l, 1).cast::<Object>();
    Me { at: object.at.byte_offset(offset).cast(), kind: Kind::ALL[kind] }
}

fn read<V: Value, F: Fn(Me) -> V + Copy + 'static>(_: F) -> Callable<OnField> {
    const { assert!(size_of::<F>() == 0) };
    Callable { run: Some(Fields::<F>::read::<V>), data: [0; 4] }
}

fn write<V: Argument, F: Fn(Me, V) + Copy + 'static>(_: F) -> Callable<OnField> {
    const { assert!(size_of::<F>() == 0) };
    Callable { run: Some(Fields::<F>::write::<V>), data: [0; 4] }
}

/// What a class has for scripts besides its name
#[derive(Default)]
struct Table {
    functions: Vec<(&'static CStr, Overload)>,
    fields: Vec<(&'static CStr, Callable<OnField>, Option<Callable<OnField>>)>,
}

impl Table {
    fn add<const N: usize>(&mut self, functions: [(&'static CStr, Overload); N]) {
        self.functions.extend(functions);
    }

    fn show<const N: usize>(&mut self, fields: [(&'static CStr, Callable<OnField>, Option<Callable<OnField>>); N]) {
        self.fields.extend(fields);
    }
}

// ---- what classes of scripts may do in their own way ----

/// Which of these functions a class has. Each has those above it too, but `Zone`, `Squad`, `Creature` and `Item` go on from `Dynamic`.
#[derive(Clone, Copy, PartialEq)]
enum Group {
    /// No object of a script: `cse_abstract`
    None,
    Abstract,
    Alife,
    Dynamic,
    Creature,
    Monster,
    Zone,
    Squad,
    Item,
}

macro_rules! questions {
    ($($name:literal $question:ident)*) => { [$(($name, or_own(
        asks(|me: Me| unsafe { me.it().answer(Question::$question) }),
        |me: Me| unsafe { me.it().own_answer(me.kind, Question::$question) },
    ))),*] };
}

macro_rules! deeds {
    ($($name:literal $deed:ident)*) => { [$(($name, or_own(
        does(|me: Me| unsafe { me.it().does(Deed::$deed); Nothing }),
        |me: Me| unsafe { me.it().own_deed(me.kind, Deed::$deed); Nothing },
    ))),*] };
}

macro_rules! sides {
    ($($name:literal $which:literal $field:ident)*) => { [$(($name, or_own(
        does(|me: Me| unsafe { f64::from(me.it().side($which)) }),
        |me: Me| unsafe { f64::from(me.it().of::<ALifeCreatureAbstractFields>().$field) },
    ))),*] };
}

type Packet = There<Pointer<NetPacket>>;
type Npc = Pointer<Monster>;

impl Table {
    fn group(&mut self, group: Group) {
        use Group::*;
        if group == None {
            return;
        }
        self.add([
            (
                c"STATE_Write",
                or_own(
                    does(|me: Me, to: Packet| unsafe {
                        me.it().state_write(to.0 .0);
                        Nothing
                    }),
                    |me: Me, to: Packet| unsafe {
                        me.it().own_state_write(me.kind, to.0 .0);
                        Nothing
                    },
                ),
            ),
            (
                c"STATE_Read",
                or_own(
                    does(|me: Me, from: Packet, size: u16| unsafe {
                        me.it().state_read(from.0 .0, size);
                        Nothing
                    }),
                    |me: Me, from: Packet, _size: u16| unsafe {
                        me.it().own_state_read(me.kind, from.0 .0);
                        Nothing
                    },
                ),
            ),
            (
                c"init",
                or_own(does(|me: Me| unsafe { shown(me.it().init(), Kind::Abstract) }), |me: Me| unsafe {
                    shown(me.it().own_init(me.kind), Kind::Abstract)
                }),
            ),
        ]);
        if group == Abstract {
            return;
        }
        self.add(questions! {
            c"can_switch_online" CanSwitchOnline
            c"can_switch_offline" CanSwitchOffline
            c"interactive" Interactive
            c"used_ai_locations" UsedAiLocations
            c"can_save" CanSave
        });
        if group == Alife {
            return;
        }
        self.add(deeds! {
            c"on_spawn" Spawn
            c"on_before_register" BeforeRegister
            c"on_register" Register
            c"on_unregister" Unregister
        });
        self.add(questions! { c"keep_saved_data_anyway" KeepSavedDataAnyway });
        self.add(deeds! {
            c"switch_online" SwitchOnline
            c"switch_offline" SwitchOffline
        });
        if matches!(group, Creature | Monster) {
            self.add(sides! {
                c"g_team" 0 team
                c"g_squad" 1 squad
                c"g_group" 2 group
            });
            self.add([(
                c"on_death",
                or_own(
                    does(|me: Me, killer: Pointer<self::Abstract>| unsafe {
                        me.it().on_death(fields_of(killer.0.cast()));
                        Nothing
                    }),
                    |me: Me, _killer: Pointer<self::Abstract>| unsafe {
                        me.it().own_on_death();
                        Nothing
                    },
                ),
            )]);
        }
        if matches!(group, Monster | Zone | Squad) {
            self.add([(
                c"update",
                or_own(
                    does(|me: Me| unsafe {
                        me.it().update();
                        Nothing
                    }),
                    |me: Me| unsafe {
                        me.it().own_update(me.kind);
                        Nothing
                    },
                ),
            )]);
        }
        match group {
            Zone => self.zone(),
            Squad => self.add([(
                c"get_current_task",
                or_own(does(|me: Me| unsafe { Pointer(me.it().current_task().cast_mut()) }), |_me: Me| Pointer(null_mut::<Task>())),
            )]),
            // A rat is a thing when it is dead. The engine never asks.
            Item => {
                let useful = |me: Me| unsafe {
                    let it = me.it();
                    !it.is(Kind::ALifeMonsterRat) || it.of::<ALifeCreatureAbstractFields>().health <= EPS_L
                };
                self.add([(c"bfUseful", or_own(does(useful), useful))]);
            }
            _ => {}
        }
    }

    /// A smart terrain does nothing by itself.
    fn zone(&mut self) {
        let nothing = |_: Me, _: Npc| Nothing;
        self.add([
            (c"smart_touch", or_own(does(nothing), nothing)),
            (
                c"enabled",
                or_own(
                    asks(|me: Me, npc: Npc| unsafe { me.it().is_enabled(fields_of(npc.0.cast())) }),
                    |_: Me, _: Npc| false,
                ),
            ),
            (
                c"suitable",
                or_own(
                    asks(|me: Me, npc: Npc| unsafe { me.it().suitability(fields_of(npc.0.cast())) }),
                    |_: Me, _: Npc| 0.0_f32,
                ),
            ),
            (
                c"register_npc",
                or_own(
                    does(|me: Me, npc: Npc| unsafe {
                        me.it().register_npc(fields_of(npc.0.cast()));
                        Nothing
                    }),
                    nothing,
                ),
            ),
            (c"unregister_npc", or_own(does(nothing), nothing)),
            (c"task", or_own(does(|me: Me, npc: Npc| unsafe { Pointer(me.it().task(fields_of(npc.0.cast())).cast_mut()) }), |_: Me, _: Npc| Pointer::<Task>(null_mut()))),
            (c"detect_probability", or_own(does(|_: Me| 0.0_f32), |_: Me| 0.0_f32)),
        ]);
    }
}

// ---- what single classes have ----

/// `EPS_L`
const EPS_L: f32 = 0.001;

/// `CSE_ALifeObject::flSwitchOnline` and so on
mod flag {
    pub const SWITCH_ONLINE: u32 = 1 << 1;
    pub const SWITCH_OFFLINE: u32 = 1 << 2;
    pub const STAYS_OFFLINE: u32 = 1 << 6;
    pub const USES_AI_LOCATIONS: u32 = 1 << 7;
    pub const ON_MAP: u32 = 1 << 10;
}

unsafe fn has(me: Me, flag: u32) -> bool {
    me.it().of::<ALifeObjectFields>().flags & flag != 0
}

unsafe fn set(me: Me, flag: u32, value: bool) -> Nothing {
    let flags = &mut me.it().of::<ALifeObjectFields>().flags;
    *flags = if value { *flags | flag } else { *flags & !flag };
    Nothing
}

/// `|me| the field`
macro_rules! field {
    ($fields:ident.$field:ident) => {
        |me: Me| unsafe { me.it().of::<$fields>().$field }
    };
    (set $fields:ident.$field:ident: $t:ty) => {
        |me: Me, value: $t| unsafe { me.it().of::<$fields>().$field = value }
    };
}

/// For packets that only objects of the engine read and write
macro_rules! nobody {
    ($name:literal) => {
        |_: Me, _: Pointer<NetPacket>| {
            log(concat!("Attempt to call pure virtual method ", $name, " in CSE_Abstract"));
            Nothing
        }
    };
}

fn cse_abstract(table: &mut Table) {
    table.show([
        (c"id", read(field!(AbstractFields.id)), None),
        (c"parent_id", read(field!(AbstractFields.id_parent)), None),
        (c"script_version", read(field!(AbstractFields.script_version)), None),
        (c"position", read(field!(AbstractFields.position)), Some(write(field!(set AbstractFields.position: Vec3)))),
        (c"angle", read(field!(AbstractFields.angle)), Some(write(field!(set AbstractFields.angle: Vec3)))),
        (c"condition", read(condition), Some(write(set_condition))),
    ]);
    table.add([
        (c"section_name", asks(|me: Me| unsafe { Text((*me.at).name.c_text()) })),
        (c"name", asks(|me: Me| unsafe { Text((*me.at).name_replace) })),
        (c"clsid", asks(|me: Me| unsafe { f64::from((*me.at).script_clsid) })),
        (c"spawn_ini", does(|me: Me| unsafe { Pointer(me.it().own_ini().cast::<Config>()) })),
        (
            c"STATE_Read",
            or_own(
                does(|me: Me, from: Packet, size: u16| unsafe {
                    me.it().state_read(from.0 .0, size);
                    Nothing
                }),
                nobody!("STATE_Read"),
            ),
        ),
        (
            c"STATE_Write",
            or_own(
                does(|me: Me, to: Packet| unsafe {
                    me.it().state_write(to.0 .0);
                    Nothing
                }),
                nobody!("STATE_Write"),
            ),
        ),
        (
            c"UPDATE_Read",
            or_own(
                does(|me: Me, from: Packet| unsafe {
                    me.it().update_read(from.0 .0);
                    Nothing
                }),
                nobody!("UPDATE_Read"),
            ),
        ),
        (
            c"UPDATE_Write",
            or_own(
                does(|me: Me, to: Packet| unsafe {
                    me.it().update_write(to.0 .0);
                    Nothing
                }),
                nobody!("UPDATE_Write"),
            ),
        ),
    ]);
}

/// Minus one for what has no condition
fn condition(me: Me) -> f32 {
    // SAFETY: an object of a script or of the engine
    unsafe {
        let it = me.it();
        if it.is(Kind::ALifeInventoryItem) {
            it.of::<ALifeInventoryItemFields>().condition
        } else {
            -1.0
        }
    }
}

/// In a packet it is a fraction between 0 and 1, and anything else would come back as nonsense.
fn set_condition(me: Me, value: f32) {
    // SAFETY: as above
    unsafe {
        let name = bytes((*me.at).name_replace);
        let it = me.it();
        if !it.is(Kind::ALifeInventoryItem) {
            log(line(&[b"!cse_abstract.condition set on [", name, b"], which has no condition"]));
        } else if value < 0.0 || value > 1.0 {
            log(line(&[format!("!cse_abstract.condition set to {value:.6} on [").as_bytes(), name, b"], must be between 0 and 1"]));
        } else {
            it.of::<ALifeInventoryItemFields>().condition = value;
        }
    }
}

fn alife_object(table: &mut Table) {
    table.show([
        (c"online", read(field!(ALifeObjectFields.online)), None),
        (c"m_level_vertex_id", read(field!(ALifeObjectFields.node_id)), None),
        (c"m_game_vertex_id", read(field!(ALifeObjectFields.graph_id)), None),
        (c"m_story_id", read(field!(ALifeObjectFields.story_id)), None),
    ]);
    table.add([
        (c"move_offline", asks(|me: Me| unsafe { !has(me, flag::STAYS_OFFLINE) })),
        (c"move_offline", does(|me: Me, value: bool| unsafe { set(me, flag::STAYS_OFFLINE, !value) })),
        (c"visible_for_map", asks(|me: Me| unsafe { has(me, flag::ON_MAP) })),
        (c"visible_for_map", does(|me: Me, value: bool| unsafe { set(me, flag::ON_MAP, value) })),
        (c"can_switch_online", does(|me: Me, value: bool| unsafe { set(me, flag::SWITCH_ONLINE, value) })),
        (c"can_switch_offline", does(|me: Me, value: bool| unsafe { set(me, flag::SWITCH_OFFLINE, value) })),
        (c"use_ai_locations", does(|me: Me, value: bool| unsafe { set(me, flag::USES_AI_LOCATIONS, value) })),
        (
            c"draw_level_position",
            asks(|me: Me| unsafe { super::bind::offer::New(me.it().place_on_map()) }),
        ),
    ]);
}

fn level_changer(table: &mut Table) {
    table.show([
        (c"dest_game_vertex_id", read(field!(ALifeLevelChangerFields.next_graph_id)), None),
        (c"dest_level_vertex_id", read(field!(ALifeLevelChangerFields.next_node_id)), None),
        (c"dest_position", read(field!(ALifeLevelChangerFields.next_position)), None),
    ]);
}

fn machine_gun(table: &mut Table) {
    table.add([
        (c"get_ammo_magsize", does(|me: Me| unsafe { f64::from(me.ammo_magsize()) })),
        (
            c"set_ammo_elapsed",
            does(|me: Me, count: u16| unsafe {
                me.it().of::<ALifeStationaryMgunFields>().ammo_elapsed = count;
                Nothing
            }),
        ),
        (c"get_ammo_elapsed", does(|me: Me| unsafe { f64::from(me.it().of::<ALifeStationaryMgunFields>().ammo_elapsed) })),
        (c"get_ammo_type", does(|me: Me| unsafe { f64::from(me.it().of::<ALifeStationaryMgunFields>().ammo_type) })),
        (
            c"set_ammo_type",
            does(|me: Me, kind: u8| unsafe {
                me.it().of::<ALifeStationaryMgunFields>().ammo_type = kind;
                Nothing
            }),
        ),
    ]);
}

unsafe fn weapon(of: There<Pointer<Weapon>>) -> Entity<'static> {
    Entity::new(of.0 .0.cast())
}

fn item_weapon(table: &mut Table) {
    table.add([
        (
            c"clone_addons",
            does(|me: Me, from: There<Pointer<Weapon>>| unsafe {
                let flags = weapon(from).of::<ALifeItemWeaponFields>().addon_flags;
                me.it().of::<ALifeItemWeaponFields>().addon_flags = flags;
                Nothing
            }),
        ),
        (
            c"clone_upgrades",
            does(|me: Me, from: There<Pointer<Weapon>>| unsafe {
                let from = weapon(from);
                if from.address() != me.at {
                    let upgrades = from.of::<ALifeInventoryItemFields>().upgrades.all();
                    let mine = me.it().of::<ALifeInventoryItemFields>().upgrades.resize(upgrades.len());
                    mine.iter_mut().zip(upgrades).for_each(|(to, from)| set_text(to, from.c_text()));
                }
                Nothing
            }),
        ),
        (
            c"set_ammo_elapsed",
            does(|me: Me, count: u16| unsafe {
                me.it().of::<ALifeItemWeaponFields>().ammo_elapsed = count;
                Nothing
            }),
        ),
        (c"get_ammo_elapsed", does(|me: Me| unsafe { f64::from(me.it().of::<ALifeItemWeaponFields>().ammo_elapsed) })),
        (c"get_ammo_magsize", does(|me: Me| unsafe { f64::from(me.ammo_magsize()) })),
    ]);
}

fn creature(table: &mut Table) {
    macro_rules! side {
        ($name:literal $field:ident) => {
            ($name, read(|me: Me| unsafe { u32::from(me.it().of::<ALifeCreatureAbstractFields>().$field) }), Some(write(field!(set ALifeCreatureAbstractFields.$field: u8))))
        };
    }
    table.show([side!(c"team" team), side!(c"squad" squad), side!(c"group" group)]);
    table.add([
        (c"health", asks(|me: Me| unsafe { me.it().of::<ALifeCreatureAbstractFields>().health })),
        (c"alive", asks(|me: Me| unsafe { me.it().of::<ALifeCreatureAbstractFields>().health > 0.0 })),
        (c"o_torso", does(|me: Me| unsafe { Pointer((&raw mut me.it().of::<ALifeCreatureAbstractFields>().torso).cast::<Turned>()) })),
    ]);
}

unsafe fn is_detector(id: u16) -> bool {
    let world = life();
    !world.is_null() && (*world).entity(id).is_some_and(|it| it.is(Kind::ALifeItemDetector))
}

fn monster(table: &mut Table) {
    macro_rules! speed {
        ($name:literal $field:ident) => {
            [
                ($name, does(|me: Me| unsafe { me.it().of::<MovementFields>().$field })),
                (
                    $name,
                    does(|me: Me, speed: f32| unsafe {
                        me.it().of::<MovementFields>().$field = speed;
                        Nothing
                    }),
                ),
            ]
        };
    }
    macro_rules! sets {
        ($field:ident = $value:literal) => {
            does(|me: Me| unsafe {
                me.it().of::<ALifeMonsterAbstractFields>().$field = $value;
                Nothing
            })
        };
    }
    table.show([
        (c"group_id", read(field!(ALifeMonsterAbstractFields.group_id)), None),
        (
            c"m_smart_terrain_id",
            read(field!(ALifeMonsterAbstractFields.smart_terrain_id)),
            Some(write(field!(set ALifeMonsterAbstractFields.smart_terrain_id: u16))),
        ),
    ]);
    table.add([
        (c"smart_terrain_id", does(|me: Me| unsafe { f64::from(me.it().of::<ALifeMonsterAbstractFields>().smart_terrain_id) })),
        (c"clear_smart_terrain", sets!(smart_terrain_id = 0xffff)),
        (c"brain", beside(does(|me: Me| unsafe { Pointer(&raw mut *Brain::of(me.it())) }))),
        (c"rank", does(|me: Me| unsafe { f64::from(me.it().of::<ALifeMonsterAbstractFields>().rank) })),
        (c"smart_terrain_task_activate", sets!(task_reached = 1)),
        (c"smart_terrain_task_deactivate", sets!(task_reached = 0)),
    ]);
    table.add(speed!(c"travel_speed" going_speed));
    table.add(speed!(c"current_level_travel_speed" current_level_going_speed));
    table.add([
        (
            c"kill",
            does(|me: Me| unsafe {
                me.it().kill();
                Nothing
            }),
        ),
        (c"has_detector", does(|me: Me| unsafe { me.it().of::<AbstractFields>().children.all().iter().any(|&id| is_detector(id)) })),
        (
            c"force_set_goodwill",
            does(|me: Me, goodwill: i32, to: u16| unsafe {
                crate::rules::relations::force((*me.at).id, to, goodwill);
                Nothing
            }),
        ),
    ]);
}

type T = *mut ALifeTraderAbstractFields;

unsafe fn rank(trader: T) -> f64 {
    xr_rs_cast_choose(whose(trader));
    f64::from((*trader).rank)
}

unsafe fn set_rank(trader: T, rank: i32) -> Nothing {
    xr_rs_cast_choose(whose(trader));
    (*trader).rank = rank;
    Nothing
}

fn human(table: &mut Table) {
    table.add([
        (c"brain", beside(does(|me: Me| unsafe { Pointer((&raw mut *Brain::of(me.it())).cast::<HumanBrain>()) }))),
        (c"rank", does(|me: Me| unsafe { rank(me.it().of::<ALifeTraderAbstractFields>()) })),
        (c"set_rank", does(|me: Me, to: i32| unsafe { set_rank(me.it().of::<ALifeTraderAbstractFields>(), to) })),
    ]);
}

/// Those of a squad one after the other, for the `for` of a script (`return_stl_iterator`)
struct Members {
    squad: E,
    next: u32,
}

unsafe fn member_at(squad: E, at: u32) -> Option<Member> {
    Brain::of(Entity::new(squad)).members.iter().nth(at as usize).map(|(&id, &it)| Member { id, object: it.cast() })
}

unsafe extern "C-unwind" fn next_member(l: *mut State) -> c_int {
    let members = &mut *(lua().touserdata)(l, GLOBALS - 1).cast::<Members>();
    let Some(member) = member_at(members.squad, members.next) else {
        (lua().pushnil)(l);
        return 1;
    };
    members.next += 1;
    super::bind::offer::New(member).give(l)
}

impl Answer for Members {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().newuserdata)(l, size_of::<Self>()).cast::<Self>().write(self);
        (lua().pushcclosure)(l, next_member, 1);
        1
    }
}

fn squad(table: &mut Table) {
    table.add([
        (
            c"register_member",
            does(|me: Me, id: u16| unsafe {
                me.it().register_member(id);
                Nothing
            }),
        ),
        (
            c"unregister_member",
            does(|me: Me, id: u16| unsafe {
                me.it().unregister_member(id);
                Nothing
            }),
        ),
        (
            c"commander_id",
            does(|me: Me| unsafe { f64::from(me.it().commander().unwrap_or(u16::MAX)) }),
        ),
        (c"squad_members", asks(|me: Me| Members { squad: me.at, next: 0 })),
        (c"npc_count", asks(|me: Me| unsafe { f64::from(me.it().member_count()) })),
        (
            c"add_location_type",
            does(|me: Me, mask: There<Text>| unsafe {
                me.it().add_location_type(mask.0 .0);
                Nothing
            }),
        ),
        (
            c"clear_location_types",
            does(|me: Me| unsafe {
                me.it().clear_location_types();
                Nothing
            }),
        ),
        (
            c"force_change_position",
            does(|me: Me, to: Vec3| unsafe {
                me.it().force_position(to);
                Nothing
            }),
        ),
    ]);
}

/// What a class has that others do not
fn own(kind: Kind) -> Table {
    let mut table = Table::default();
    match kind {
        Kind::Abstract => cse_abstract(&mut table),
        Kind::AbstractVisual => {
            table.add([(c"getStartupAnimation", does(|me: Me| unsafe { Text(me.it().of::<VisualFields>().startup_animation.c_text()) }))])
        }
        Kind::ALifeObject => alife_object(&mut table),
        Kind::ALifeLevelChanger => level_changer(&mut table),
        Kind::ALifeStationaryMgun => machine_gun(&mut table),
        Kind::ALifeObjectPhysic => table.add([(
            c"set_yaw",
            does(|me: Me, yaw: f32| unsafe {
                (*me.at).angle.y = yaw;
                Nothing
            }),
        )]),
        Kind::ALifeItemWeapon => item_weapon(&mut table),
        Kind::ALifeCreatureAbstract => creature(&mut table),
        Kind::ALifeMonsterAbstract => monster(&mut table),
        Kind::ALifeHumanAbstract => human(&mut table),
        Kind::ALifeOnlineOfflineGroup => squad(&mut table),
        Kind::SmartCover => table.add([
            (c"description", asks(|me: Me| unsafe { Text(me.it().of::<SmartCoverFields>().description.c_text()) })),
            (
                c"set_available_loopholes",
                does(|me: Me, table: Any| unsafe {
                    me.it().set_loopholes(Kept::of(table.l, table.at));
                    Nothing
                }),
            ),
        ]),
        _ => {}
    }
    table
}

// ---- parts, which are no objects by themselves ----

// The address of such a part is that of its fields.

unsafe fn trader(at: *mut Trader) -> T {
    at.cast()
}

unsafe fn item<'a>(at: *mut Item) -> &'a mut ALifeInventoryItemFields {
    &mut *at.cast()
}

unsafe fn has_upgrade(at: *mut Item, name: Text) -> bool {
    item(at).upgrades.all().iter().any(|there| !there.c_text().is_null() && CStr::from_ptr(there.c_text()) == CStr::from_ptr(name.0))
}

unsafe fn visual<'a>(at: *mut Visual) -> &'a mut VisualFields {
    &mut *at.cast()
}

unsafe fn offer_visual(l: *mut State, name: &'static CStr) {
    use super::bind::offer::overload;
    Whole::<Visual>::new(name)
        .functions(vec![
            (
                c"visual_name",
                vec![overload(|v: *mut Visual| unsafe {
                    let name = visual(v).visual_name.c_text();
                    Text(if name.is_null() { c"".as_ptr() } else { name })
                })],
            ),
            (
                c"set_visual_name",
                vec![overload(|v: *mut Visual, name: Text| unsafe {
                    if name.0.is_null() || *name.0 == 0 {
                        log("!set_visual_name: empty visual name");
                    } else {
                        visual(v).set(CStr::from_ptr(name.0));
                    }
                    Nothing
                })],
            ),
        ])
        .register(l, None);
}

unsafe fn offer_item(l: *mut State, name: &'static CStr) {
    use super::bind::offer::overload;
    Whole::<Item>::new(name)
        .functions(vec![
            (c"has_upgrade", vec![overload(|i: *mut Item, name: There<Text>| unsafe { has_upgrade(i, name.0) })]),
            (
                c"add_upgrade",
                vec![overload(|i: *mut Item, name: There<Text>| unsafe {
                    if has_upgrade(i, name.0) {
                        return Err(line(&[b"Can`t add existent upgrade (", bytes(name.0 .0), b")!"]));
                    }
                    item(i).upgrades.push(name.0 .0);
                    Ok(Nothing)
                })],
            ),
        ])
        .register(l, None);
}

/// The one of the level with this number, if he has a name there
pub(crate) unsafe fn on_level(id: u16) -> Option<*mut Owner> {
    if !has_level() {
        return None;
    }
    game().find_any(id).and_then(|object| Owner::of(object))
}

unsafe fn offer_trader(l: *mut State, name: &'static CStr) {
    use super::bind::offer::overload;
    type P = *mut Trader;
    Whole::<Trader>::new(name)
        .functions(vec![
            (c"community", vec![overload(|t: *const Trader| unsafe { Text(match (*trader(t.cast_mut())).community_index {
                -1 => c"unknown".as_ptr(),
                index => xr_rs_people_name(By::Community, index),
            }) })]),
            (c"profile_name", vec![overload(|t: P| unsafe { Text((*trader(t)).character_profile.c_text()) })]),
            (
                c"set_profile_name",
                vec![overload(|t: P, name: Text| unsafe {
                    set_text(&mut (*trader(t)).character_profile, name.0);
                    Nothing
                })],
            ),
            (c"character_name", vec![overload(|t: P| unsafe { Text((*trader(t)).shown_name.c_text()) })]),
            (c"character_name_str", vec![overload(|t: P| unsafe { Text((*trader(t)).own_name.c_text()) })]),
            (
                c"set_character_name",
                vec![overload(|t: P, name: There<Text>| unsafe {
                    let it = trader(t);
                    (*it).set_name(name.0 .0);
                    (*it).translate_name();
                    if let Some(owner) = on_level((*whose(it)).id) {
                        Owner::is_called(owner, name.0 .0);
                    }
                    Nothing
                })],
            ),
            (
                c"set_character_display_name",
                vec![overload(|t: P, name: Text| unsafe {
                    let it = trader(t);
                    if name.0.is_null() || CStr::from_ptr(name.0).is_empty() {
                        (*it).translate_name();
                    } else {
                        set_text(&mut (*it).shown_name, name.0);
                    }
                    let object = Entity::new(whose(it));
                    if object.is(Kind::ALifeDynamicObject) && object.of::<ALifeObjectFields>().online {
                        if let Some(owner) = on_level(object.id()) {
                            Owner::is_shown_as(owner, (*it).shown_name.c_text());
                        }
                    }
                    Nothing
                })],
            ),
            (c"rank", vec![marked(mark(1, false), overload(|t: P| unsafe { rank(trader(t)) }))]),
            (c"set_rank", vec![marked(mark(2, false), overload(|t: P, to: i32| unsafe { set_rank(trader(t), to) }))]),
            (
                c"reputation",
                vec![overload(|t: P| unsafe {
                    xr_rs_cast_choose(whose(trader(t)));
                    f64::from((*trader(t)).reputation)
                })],
            ),
            (
                c"character_icon",
                vec![overload(|t: P| unsafe {
                    let it = trader(t);
                    xr_rs_cast_choose(whose(it));
                    if (*it).icon_name.text().is_empty() {
                        set_text(&mut (*it).icon_name, (*character_with(&(*it).specific_character)).icon.c_text());
                    }
                    Text((*it).icon_name.c_text())
                })],
            ),
        ])
        .register(l, None);
}

// ---- all classes ----

/// A class, what it is called, and what it is derived from for scripts, which is not always what it is derived from in the engine
type Row = (Kind, &'static CStr, &'static [Kind], Group);

/// A class comes after its bases.
const SEEN: &[Row] = {
    use Group::*;
    use Kind::*;
    &[
        (Kind::Abstract, c"cse_abstract", &[], None),
        (Shape, c"cse_shape", &[], None),
        (Spectator, c"cse_spectator", &[Kind::Abstract], Group::Abstract),
        (Temporary, c"cse_temporary", &[Kind::Abstract], Group::Abstract),
        (PHSkeleton, c"cse_ph_skeleton", &[], None),
        (Visual, c"cse_visual", &[], None),
        (Motion, c"cse_motion", &[], None),
        (AbstractVisual, c"CSE_AbstractVisual", &[Visual, Kind::Abstract], Group::Abstract),
        (ALifeSchedulable, c"cse_alife_schedulable", &[], None),
        (ALifeGraphPoint, c"cse_alife_graph_point", &[Kind::Abstract], Group::Abstract),
        (ALifeObject, c"cse_alife_object", &[Kind::Abstract], Alife),
        (ALifeGroupAbstract, c"cse_alife_group_abstract", &[], None),
        (ALifeDynamicObject, c"cse_alife_dynamic_object", &[ALifeObject], Dynamic),
        (ALifeDynamicObjectVisual, c"cse_alife_dynamic_object_visual", &[ALifeDynamicObject, Visual], Dynamic),
        (ALifePHSkeletonObject, c"cse_alife_ph_skeleton_object", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeSpaceRestrictor, c"cse_alife_space_restrictor", &[ALifeDynamicObject, Shape], Dynamic),
        (ALifeLevelChanger, c"cse_alife_level_changer", &[ALifeSpaceRestrictor], Dynamic),
        (ALifeSmartZone, c"cse_alife_smart_zone", &[ALifeSpaceRestrictor, ALifeSchedulable], Zone),
        (ALifeObjectPhysic, c"cse_alife_object_physic", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeObjectHangingLamp, c"cse_alife_object_hanging_lamp", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeObjectProjector, c"cse_alife_object_projector", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeHelicopter, c"cse_alife_helicopter", &[ALifeDynamicObjectVisual, Motion, PHSkeleton], Dynamic),
        (ALifeCar, c"cse_alife_car", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeObjectBreakable, c"cse_alife_object_breakable", &[ALifeDynamicObjectVisual], Dynamic),
        (ALifeObjectClimable, c"cse_alife_object_climable", &[Shape, Kind::Abstract], Group::Abstract),
        (ALifeMountedWeapon, c"cse_alife_mounted_weapon", &[ALifeDynamicObjectVisual], Dynamic),
        (ALifeTeamBaseZone, c"cse_alife_team_base_zone", &[ALifeSpaceRestrictor], Dynamic),
        (ALifeInventoryBox, c"cse_alife_inventory_box", &[ALifeDynamicObjectVisual], Dynamic),
        (ALifeInventoryItem, c"cse_alife_inventory_item", &[], None),
        (ALifeItem, c"cse_alife_item", &[ALifeDynamicObjectVisual, ALifeInventoryItem], Group::Item),
        (ALifeItemTorch, c"cse_alife_item_torch", &[ALifeItem], Group::Item),
        (ALifeItemAmmo, c"cse_alife_item_ammo", &[ALifeItem], Group::Item),
        (ALifeItemWeapon, c"cse_alife_item_weapon", &[ALifeItem], Group::Item),
        (ALifeItemWeaponMagazined, c"cse_alife_item_weapon_magazined", &[ALifeItemWeapon], Group::Item),
        (ALifeItemWeaponMagazinedWGL, c"cse_alife_item_weapon_magazined_w_gl", &[ALifeItemWeaponMagazined], Group::Item),
        (ALifeItemWeaponShotGun, c"cse_alife_item_weapon_shotgun", &[ALifeItemWeapon], Group::Item),
        (ALifeItemWeaponAutoShotGun, c"cse_alife_item_weapon_auto_shotgun", &[ALifeItemWeapon], Group::Item),
        (ALifeItemDetector, c"cse_alife_item_detector", &[ALifeItem], Group::Item),
        (ALifeItemArtefact, c"cse_alife_item_artefact", &[ALifeItem], Group::Item),
        (ALifeItemPDA, c"cse_alife_item_pda", &[ALifeItem], Group::Item),
        (ALifeItemDocument, c"cse_alife_item_document", &[ALifeItem], Group::Item),
        (ALifeItemGrenade, c"cse_alife_item_grenade", &[ALifeItem], Group::Item),
        (ALifeItemExplosive, c"cse_alife_item_explosive", &[ALifeItem], Group::Item),
        (ALifeItemBolt, c"cse_alife_item_bolt", &[ALifeItem], Group::Item),
        (ALifeItemHelmet, c"cse_alife_item_helmet", &[ALifeItem], Group::Item),
        (ALifeItemCustomOutfit, c"cse_alife_item_custom_outfit", &[ALifeItem], Group::Item),
        (ALifeStationaryMgun, c"cse_alife_stmgun", &[ALifeDynamicObjectVisual, PHSkeleton], Dynamic),
        (ALifeTraderAbstract, c"cse_alife_trader_abstract", &[], None),
        (ALifeTrader, c"cse_alife_trader", &[ALifeDynamicObjectVisual, ALifeTraderAbstract], Dynamic),
        (ALifeCustomZone, c"cse_custom_zone", &[ALifeDynamicObject, Shape], Dynamic),
        (ALifeAnomalousZone, c"cse_anomalous_zone", &[ALifeCustomZone], Dynamic),
        (ALifeTorridZone, c"cse_torrid_zone", &[ALifeCustomZone, Motion], Dynamic),
        (ALifeZoneVisual, c"cse_zone_visual", &[ALifeAnomalousZone, Visual], Dynamic),
        (ALifeCreatureAbstract, c"cse_alife_creature_abstract", &[ALifeDynamicObjectVisual], Creature),
        (ALifeMonsterAbstract, c"cse_alife_monster_abstract", &[ALifeCreatureAbstract, ALifeSchedulable], Monster),
        (ALifeMonsterBase, c"cse_alife_monster_base", &[ALifeMonsterAbstract, PHSkeleton], Monster),
        (ALifeCreatureActor, c"cse_alife_creature_actor", &[ALifeCreatureAbstract, ALifeTraderAbstract, PHSkeleton], Creature),
        (ALifeCreatureCrow, c"cse_alife_creature_crow", &[ALifeCreatureAbstract], Creature),
        (ALifeCreaturePhantom, c"cse_alife_creature_phantom", &[ALifeCreatureAbstract], Creature),
        (ALifeMonsterRat, c"cse_alife_monster_rat", &[ALifeMonsterAbstract, ALifeInventoryItem], Monster),
        (ALifeMonsterZombie, c"cse_alife_monster_zombie", &[ALifeMonsterAbstract], Monster),
        (ALifePsyDogPhantom, c"cse_alife_psydog_phantom", &[ALifeMonsterBase], Monster),
        (ALifeHumanAbstract, c"cse_alife_human_abstract", &[ALifeTraderAbstract, ALifeMonsterAbstract], Monster),
        (ALifeHumanStalker, c"cse_alife_human_stalker", &[ALifeHumanAbstract, PHSkeleton], Monster),
        (ALifeOnlineOfflineGroup, c"cse_alife_online_offline_group", &[ALifeDynamicObject, ALifeSchedulable], Squad),
        (SmartCover, c"cse_smart_cover", &[ALifeDynamicObject], Dynamic),
    ]
};

/// `IPureLoadableObject` and the others, which only have a name
const PURE: [(&CStr, &[usize]); 6] = [
    (c"ipure_alife_load_object", &[]),
    (c"ipure_alife_save_object", &[]),
    (c"ipure_alife_load_save_object", &[0, 1]),
    (c"ipure_server_object", &[2]),
    (c"cpure_server_object", &[3]),
    (c"ipure_schedulable_object", &[]),
];
const SERVER_OBJECT: usize = 4;
const SCHEDULABLE: usize = 5;
fn pure(which: usize) -> TypeInfo {
    static ALL: [AtomicPtr<c_void>; PURE.len()] = [const { AtomicPtr::new(null_mut()) }; PURE.len()];
    named(&ALL[which], PURE[which].0.to_str().unwrap_or_default())
}
/// What stands for the class of this kind
fn type_of(kind: Kind) -> TypeInfo {
    static ALL: [AtomicPtr<c_void>; COUNT] = [const { AtomicPtr::new(null_mut()) }; COUNT];
    named(&ALL[kind as usize], &format!("CSE_{kind:?}"))
}

/// `make` of a class: its first argument is the section.
unsafe extern "C-unwind" fn make<const KIND: usize>(l: *mut State, me: *const *mut Weak) -> *mut c_void {
    let section = Text::get(l, 2);
    let section = if section.0.is_null() { c"" } else { CStr::from_ptr(section.0) };
    body::make(Kind::ALL[KIND], section, *me).cast()
}

macro_rules! makers {
    ($($n:literal)*) => { [$(make::<$n>),*] };
}
type Make = unsafe extern "C-unwind" fn(*mut State, *const *mut Weak) -> *mut c_void;
/// A constructor knows nothing but its function, so each kind has one.
const MAKERS: [Make; COUNT] = makers! {
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43 44 45 46 47 48 49
    50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66
};

unsafe extern "C-unwind" fn section_fits(l: *mut State, _: *const c_void) -> c_int {
    Text::fits(l, 2)
}

/// Nobody has one of these for himself.
unsafe extern "C-unwind" fn keep(_: *mut c_void) {}

struct Offer {
    name: &'static CStr,
    info: TypeInfo,
    destroy: Option<Destructor>,
    adopt: Option<Destructor>,
    bases: Vec<BaseOf>,
    make: Option<Make>,
    table: Table,
}

impl Offer {
    unsafe fn register(self, l: *mut State, _base_names: &[&str]) {
        #[cfg(test)]
        if l.is_null() {
            use super::roll;
            let name = self.name.to_str().unwrap();
            roll::class_named(name, _base_names, self.make.iter().map(|_| 1), core::iter::empty());
            roll::methods(name, &self.table.functions.iter().map(|&(name, overload)| (name, vec![overload])).collect::<Vec<_>>());
            self.table.fields.iter().for_each(|(field, _, set)| roll::field(name, field, set.is_some()));
            return;
        }
        let methods: Vec<_> = self.table.functions.iter().map(|(name, overload)| Named { name: name.as_ptr(), value: *overload }).collect();
        let getters: Vec<_> = self.table.fields.iter().map(|(name, get, _)| Named { name: name.as_ptr(), value: *get }).collect();
        let setters: Vec<_> = self.table.fields.iter().filter_map(|(name, _, set)| Some(Named { name: name.as_ptr(), value: (*set)? })).collect();
        let constructor = self.make.map(|make| Constructor {
            arity: 1,
            wants_self: 1,
            fits: Callable { run: Some(section_fits as OnStack), data: [0; 4] },
            make,
            make_at: None,
            size: 0,
        });
        let lua = lua();
        (lua.pushvalue)(l, GLOBALS);
        (lua.pushstring)(l, self.name.as_ptr());
        register(
            l,
            &Description {
                name: self.name.as_ptr(),
                type_info: self.info,
                destructor: self.destroy.or(Some(keep)),
                adopt: self.adopt,
                bases: self.bases.as_ptr(),
                base_count: self.bases.len(),
                constructors: constructor.as_ref().map_or(null(), |one| one),
                constructor_count: constructor.iter().len(),
                methods: methods.as_ptr(),
                method_count: methods.len(),
                getters: getters.as_ptr(),
                getter_count: getters.len(),
                setters: setters.as_ptr(),
                setter_count: setters.len(),
                constants: null(),
                constant_count: 0,
            },
        );
        (lua.settable)(l, -3);
        lua.pop(l, 1);
    }
}

unsafe fn offer_pure(l: *mut State, which: core::ops::Range<usize>) {
    for (name, bases) in &PURE[which.clone()] {
        let info = pure(PURE.iter().position(|(other, _)| other == name).unwrap_or(0));
        let of = Offer {
            name,
            info,
            destroy: None,
            adopt: None,
            // They are empty, so all of them begin where the first does.
            bases: bases.iter().map(|&base| BaseOf { type_info: pure(base), offset: 0 }).collect(),
            make: None,
            table: Table::default(),
        };
        of.register(l, &bases.iter().map(|&base| PURE[base].0.to_str().unwrap_or("")).collect::<Vec<_>>());
    }
}

unsafe fn offer_class(l: *mut State, &(kind, name, bases, group): &Row) {
    let class = type_of(kind);
    let mut table = Table::default();
    table.group(group);
    let more = own(kind);
    table.functions.extend(more.functions);
    table.fields.extend(more.fields);
    let told = [class as usize, kind as usize, 0, 0];
    for (_, overload) in &mut table.functions {
        overload.fits.data = [class as usize, 0, overload.is_const as usize, overload.mark()];
        overload.call.data = told;
        overload.call_default.data = told;
    }
    for (_, get, set) in &mut table.fields {
        get.data = told;
        if let Some(set) = set {
            set.data = told;
        }
    }
    // An object begins where each class of its does, but parts lie in it.
    let place_of = |base: Kind| if base.is_part() { body::place_in(kind, base as usize) as isize } else { 0 };
    let mut from: Vec<_> = bases.iter().map(|&base| BaseOf { type_info: type_of(base), offset: place_of(base) }).collect();
    let mut names: Vec<&str> = bases.iter().filter_map(|base| SEEN.iter().find(|row| row.0 == *base)?.1.to_str().ok()).collect();
    match kind {
        Kind::Abstract => {
            from.push(BaseOf { type_info: pure(SERVER_OBJECT), offset: 0 });
            names.push("cpure_server_object");
        }
        Kind::ALifeSchedulable => {
            from.push(BaseOf { type_info: pure(SCHEDULABLE), offset: 0 });
            names.push("ipure_schedulable_object");
        }
        _ => {}
    }
    // Scripts make neither parts of others nor `cse_abstract`.
    let is_made = kind != Kind::Abstract && !kind.is_part();
    let of = Offer {
        name,
        info: class,
        destroy: (!kind.is_part()).then_some(body::destroy as Destructor),
        adopt: is_made.then_some(body::adopt as Destructor),
        bases: from,
        make: is_made.then(|| MAKERS[kind as usize]),
        table,
    };
    of.register(l, &names);
}

/// # Safety
/// The classes of the engine are being offered, and scripts know none of these yet.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_server_classes(l: *mut State) {
    offer_pure(l, 0..SCHEDULABLE);
    for row in SEEN {
        match row.0 {
            Kind::Visual => offer_visual(l, row.1),
            Kind::ALifeInventoryItem => offer_item(l, row.1),
            Kind::ALifeTraderAbstract => offer_trader(l, row.1),
            Kind::ALifeSchedulable => {
                offer_pure(l, SCHEDULABLE..PURE.len());
                offer_class(l, row);
            }
            Kind::ALifeOnlineOfflineGroup => {
                Whole::<Member>::new(c"MEMBERS__value_type")
                    .fields(vec![
                        only_read(c"id", |m: *mut Member| unsafe { f64::from((*m).id) }),
                        only_read(c"object", |m: *mut Member| unsafe {
                            shown((*m).object.cast(), Kind::ALifeMonsterAbstract)
                        }),
                    ])
                    .register(l, None);
                offer_class(l, row);
            }
            _ => offer_class(l, row),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_comes_after_its_bases_and_only_the_pack_is_missing() {
        for (at, (kind, name, bases, _)) in SEEN.iter().enumerate() {
            for base in *bases {
                assert!(SEEN[..at].iter().any(|row| row.0 == *base), "{name:?}");
                assert!(kind.is(*base), "{name:?}");
            }
        }
        for kind in Kind::ALL {
            assert_eq!(SEEN.iter().filter(|row| row.0 == *kind).count(), usize::from(*kind != Kind::ALifeGroupTemplate), "{kind:?}");
        }
    }
}
