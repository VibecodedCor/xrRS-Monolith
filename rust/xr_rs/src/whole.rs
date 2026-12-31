//! Things of the world that are in Rust as a whole, behind one face of C++: `XrRsWhole` in `src/xrGame/xr_rs_whole.h`. The engine, physics
//! and scripts know objects by classes of C++, so the face stays. Each of its virtual functions is a [`Deed`] that Rust does, and Rust asks
//! for what the class before does with [`Me::usual`].
//!
//! To add a thing: a struct with [`Whole`], a line in [`xr_rs_whole_class`], and in C++ a [`Kind`] and a class with the name for scripts and
//! its `cast_...`. What the thing needs of the game goes into [`Game`], if nothing there does it yet.
//!
//! A deed may come while another one of the same thing is done, so nothing keeps a reference to a thing while it asks the game.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, and the game keeps it as long as it is used.

use crate::anomalies::artefact::Artefact;
use crate::cars::Car;
use crate::configs::xr_rs_config_value;
use crate::creatures::{crow::Crow, phantom::Phantom, trader::Trader};
use crate::engine_core::configs::{self, settings};
use crate::engine_core::streams;
use crate::engine_device::data;
use crate::entities::fields::Entity;
use crate::alife::simulator::xr_rs_alife_time;
use crate::engine_core::program;
use crate::engine_cpp;
use crate::game_server::ffi::xr_rs_server_message;
use crate::the_level::xr_rs_level_spawn_item;
use crate::game_server::events::ev;
use crate::graphics::hands::{self as models, Bones};
use crate::collide_form::xr_rs_form_of_model;
use crate::helicopter::Heli;
use crate::hit::Blow;
use crate::items::canister::Canister;
use crate::items::chest::Kept as Chest;
use crate::items::gun::Gun;
use crate::items::device::Tool;
use crate::items::flare::Flare;
use crate::items::holdable::{self, Held};
use crate::items::stand::Stand;
use crate::items::missile::Missile;
use crate::items::pda::Phone;
use crate::items::rocket::Rocket;
use crate::items::small::{AmmoBox, Document, Dress, Edible};
use crate::items::torch::Torch;
use crate::levels;
use crate::lamps::{hanging::Lamp, projector::Projector};
use crate::math::random::{Random, Shared};
use crate::math::{Matrix, Vec3};
use crate::mutants::beast::Beast;
use crate::mutants::rats::Rat;
use crate::net_packet::NetPacket;
use crate::object::Object;
use crate::physics::hands::{self as bodies, Shell};
use crate::things;
use crate::way_out::WayOut;
use crate::ragdoll::support;
use crate::scheduler::Planned;
use crate::solids::pieces::Pieces;
use crate::solids::skeleton::Skeleton;
use crate::solids::{breakable::Pane, debris::Debris, destroyable::Destroyable, ladder::Ladder, loose::Loose, Solid};
use crate::stalkers::face::Stalker;
use crate::vehicles::seat::Seat;
use crate::weather_config::{Config, Section};
use crate::zones::restrictor::{Plain, ScriptZone, SmartCover};
use crate::zones::Anomaly;
use core::ffi::{c_char, c_void, CStr};
use core::any::TypeId;
use core::mem::size_of;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::ffi::CString;

/// `XrRsWholeKind`
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lamp,
    Projector,
    Chest,
    // the zones, in the order of [`zones::Kind`]
    Zone,
    Mincer,
    Mosquito,
    Torrid,
    Campfire,
    Ameba,
    Hairs,
    Radioactive,
    NoGravity,
    WayOut,

    Crow,
    Phantom,
    Trader,

    Bloodsucker,
    Boar,
    Burer,
    Cat,
    Chimera,
    Controller,
    Dog,
    Flesh,
    Fracture,
    Giant,
    Poltergeist,
    Pseudodog,
    PsyDog,
    PsyDogPhantom,
    Snork,
    Tushkano,
    Zombie,
    Rat,
    // small things to carry
    Food,
    Bottle,
    Medkit,
    Antirad,
    /// `CFoodItem`
    Meal,
    Ammo,
    Outfit,
    Helmet,
    Backpack,
    // of [`crate::solids`]
    Debris,
    Loose,
    Destroyable,
    Pane,
    Ladder,

    Restrictor,
    ScriptZone,
    SmartZone,
    SmartCover,
    // things for the hands, [`crate::items::holdable`]
    Artefact,
    MercuryBall,
    BastArtefact,
    GraviArtefact,
    BlackGraviArtefact,
    ElectricBall,
    /// Every weapon: its own bits say of what kind it is.
    Gun,
    Device,
    SimpleDetector,
    AdvancedDetector,
    EliteDetector,
    ScientificDetector,
    Dosimeter,
    Flashlight,
    // on the head
    Torch,
    // [`crate::items::missile`]
    Bolt,
    Grenade,
    Flare,
    // [`crate::items::canister`], [`crate::items::rocket`]
    Canister,
    Rocket,
    // of [`crate::vehicles`]
    Car,
    Helicopter,
    Seat,
    /// The machine gun on a stand
    Stand,
    /// [`crate::items::pda`]
    Pda,
    Player,
    Document,
    Stalker,
    /// Something to carry without anything of its own, `CInventoryItemObject`
    Thing,
    /// The same, for a weapon
    Scope,
    Silencer,
    Launcher,
    /// `CScriptObject`: only scripts move it.
    Scripted,
}

impl Kind {
    /// People, mutants and rats: [`Npc`] is what they have in common.
    pub(crate) fn is_npc(self) -> bool {
        use Kind::*;
        matches!(self, Stalker | Rat)
            || matches!(self, Bloodsucker | Boar | Burer | Cat | Chimera | Controller | Dog | Flesh | Fracture)
            || matches!(self, Giant | Poltergeist | Pseudodog | PsyDog | PsyDogPhantom | Snork | Tushkano | Zombie)
    }

    /// Of all that C++ has it as, is it this too? A [`Kind::Gun`] is some more by its own bits, see [`Object::is`].
    pub(crate) fn is(self, other: crate::object::Kind) -> bool {
        use crate::object::Kind as Is;
        use Kind::*;
        let is_zone = matches!(self, Zone | Mincer | Mosquito | Torrid | Campfire | Ameba | Hairs | Radioactive | NoGravity);
        let is_mutant = self.is_npc() && !matches!(self, Stalker | Rat);
        let is_alive = self.is_npc() || matches!(self, Trader | Player);
        match other {
            Is::GameObject => true,
            Is::Restrictor => is_zone || matches!(self, Restrictor | ScriptZone | SmartZone),
            Is::CustomZone => is_zone,
            Is::ScriptZone => self == ScriptZone,
            Is::LevelChanger => self == WayOut,
            Is::InventoryBox => self == Chest,
            Is::PhysicsShellHolder => {
                !is_zone && !matches!(self, Restrictor | ScriptZone | SmartZone | SmartCover | WayOut | Chest | Scripted)
            }

            Is::Entity => is_alive || matches!(self, Crow | Phantom | Car | Helicopter),
            Is::EntityAlive => is_alive,
            Is::Actor => self == Player,
            Is::Stalker => self == Stalker,
            Is::Trader => self == Trader,
            Is::Phantom => self == Phantom,
            Is::CustomMonster => self.is_npc(),
            Is::BaseMonster => is_mutant,
            Is::InventoryOwner => matches!(self, Player | Stalker | Trader),
            Is::ScriptEntity => self.is_npc() || matches!(self, Trader | Car | Scripted),

            Is::Car => self == Car,
            Is::Helicopter => self == Helicopter,
            Is::Holder => matches!(self, Car | Seat | Stand),
            Is::Explosive => matches!(self, Car | Helicopter | Grenade | Canister | Rocket),
            Is::ExplosiveRocket => self == Rocket,
            Is::PhysicObject => matches!(self, Loose | Destroyable),
            Is::HangingLamp => self == Lamp,
            Is::Projector => self == Projector,

            Is::InventoryItem => {
                self.is_for_hands()
                    || matches!(self, Rat | Torch | Canister | Rocket | Document | Thing | Scope | Silencer | Launcher)
                    || matches!(self, Food | Bottle | Medkit | Antirad | Meal | Ammo | Outfit | Helmet | Backpack)
            }
            Is::Weapon => self == Gun,
            Is::Missile => matches!(self, Bolt | Grenade),
            Is::Artefact => matches!(self, Artefact | MercuryBall | BastArtefact | GraviArtefact | BlackGraviArtefact | ElectricBall),
            Is::CustomDevice => {
                matches!(self, Device | SimpleDetector | AdvancedDetector | EliteDetector | ScientificDetector | Dosimeter | Flashlight)
            }
            Is::Flashlight => self == Flashlight,
            Is::Torch => self == Torch,
            Is::Pda => self == Pda,
            Is::EatableItem => matches!(self, Food | Bottle | Medkit | Antirad | Meal),
            Is::WeaponAmmo => self == Ammo,
            Is::Outfit => self == Outfit,
            Is::Helmet => self == Helmet,
            Is::Scope => self == Scope,
            Is::Silencer => self == Silencer,
            Is::GrenadeLauncher => self == Launcher,
        }
    }

    /// [`holdable`] has the rest of what it does.
    pub(crate) fn is_for_hands(self) -> bool {
        use Kind::*;
        matches!(self, Artefact | MercuryBall | BastArtefact | GraviArtefact | BlackGraviArtefact | ElectricBall)
            || matches!(self, Gun | Bolt | Grenade | Flare | Pda)
            || matches!(self, Device | SimpleDetector | AdvancedDetector | EliteDetector | ScientificDetector | Dosimeter | Flashlight)
    }
}

/// `XrRsWholeDeed`, with what [`Deed::what`] is
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// `net_Spawn`: a `CSE_Abstract`. False if it does not come
    Comes,
    /// `net_Destroy`
    Goes,
    /// `UpdateCL`
    Frame,
    /// `shedule_Update`, with the milliseconds
    Think,
    /// `save`: a packet
    Save,
    /// `load`: an `IReader`
    Load,
    /// `net_Save`: a packet
    SaveState,
    /// `OnEvent`: a packet, with its number
    Event,
    /// `Hit`: an `SHit`
    Hit,

    // ---- of a thing that breaks into parts, `CPHSkeleton`: only Rust asks for it ----
    /// `SpawnInitPhysics`: a `CSE_Abstract`
    Body,

    // ---- only for those that say so in [`Whole::WANTS`] ----
    /// `Load`: the name of its section
    Reads,
    /// `reload`, when it comes into the world: the name of its section
    ReadsAgain,
    /// `reinit`
    BeginsAgain,
    /// `net_Relcase`: another [`Object`] goes, and nobody may remember it.
    Forgets,
    /// `OnChangeVisual`
    LookChanged,
    /// `spatial_move`: it is somewhere else now.
    Moves,
    /// `renderable_Render`, on the thread that draws: an `IDSGraphManager`
    Drawn,
    /// `OnH_B_Chield`, `OnH_A_Chield`: somebody takes it.
    BeforeTaken,
    AfterTaken,
    /// `OnH_B_Independent` (1: it is destroyed then), `OnH_A_Independent`: its parent lets go of it.
    BeforeLetGo,
    AfterLetGo,
    /// `Die` of a `CEntity`: who has killed it, or null
    Dies,
    /// `AlwaysTheCrow`: is it to have frames wherever it is? A question
    Lively,

    // ---- of somebody, `XrRsWholeSomebody` ----
    /// `net_Export`: a packet. The class before does nothing then
    Exports,
    /// `HitSignal`. The class before does nothing then
    Struck,
    // ---- of a thing that somebody can carry, `XrRsWholeItem` ----
    /// `Useful`: whether anybody would take it
    Useful,
    /// `Weight` and `Cost`: an `f32` and a `u32` that are those of the class before until it says something else
    Weighs,
    Costs,
    /// `net_Export`: a packet
    Tells,
    /// `install_upgrade_impl`: the section of an upgrade, with whether this only asks. True if it has something for it
    Upgraded,
    /// `OnMoveToSlot` and `OnMoveToRuck`, with whether it was in a slot
    ToSlot,
    ToBag,
    // ---- of things with a body, only for the classes that have them in C++ ----
    /// `CollisionHit`: a [`world::Struck`], with the bone
    Bumped,
    /// `enable_notificate`: the step of the physics is over that something touched it in
    StepOver,
    /// `net_Export`: a packet
    Export,
    // ---- of a thing for the hands, `XrRsWholeHeld` ----
    /// `Action`: its command, with the flags of the key, a `u32`. True if it was for this one
    Key,
    /// `OnStateSwitch`: the state that begins, with the one before, a `u32`
    StateComes,
    /// `OnAnimationEnd`: the state that it was for
    MotionEnds,
    /// `OnActiveItem`
    Raised,
    /// `Holding`: a [`Holding`](crate::items::motions::Holding) to fill in
    Looks,
    /// `UpdateXForm`: it goes to where others see it.
    FollowsHands,
    /// `CanTake`: a question
    CanTake,
    /// `setup_physic_shell`
    GetsBody,

    // ---- of cars and the helicopter ----
    /// `PHHit`: an `SHit` pushes its body.
    Pushed,
    // ---- of what somebody sits in, `CHolderCustom` ----
    /// `Use`, a question: three [`Vec3`], where the eyes are, where they look and where the feet are
    Used,
    /// `attach_Actor`, a question: the [`Object`] that gets in, and `detach_Actor`
    Boards,
    Alights,
    /// `UpdateEx`: the player who sits there has a frame. Their field of view
    Ridden,
    /// `cam_Update`, with it too
    /// `OnMouseMove`: two `i32`
    Mouse,
    /// `OnKeyboardPress` and so on: four times the action, and 0 if it is let go, 1 if it goes down, 2 as long as it is down
    Steered,
    /// `HUDView` and `allowWeapon`, two questions
    IsInside,
    MayShoot,
    /// `ExitPosition`: a [`Vec3`] for the answer
    WayOut,
    /// `Camera`: a pointer for the answer
    Eyes,
}

impl What {
    /// Its bit in [`Whole::WANTS`]
    pub const fn bit(self) -> u32 {
        1 << (self as u32 - What::Reads as u32)
    }
}

#[derive(Clone, Copy)]
pub struct Deed {
    pub what: What,
    pub which: u32,
    with: *mut c_void,
}

impl Deed {
    pub unsafe fn packet<'a>(self) -> &'a mut NetPacket {
        &mut *self.with.cast()
    }

    /// For what the class before does
    pub fn of<T>(what: What, which: u32, with: *mut T) -> Deed {
        Deed { what, which, with: with.cast() }
    }

    /// [`What::Hit`], that nobody has asked for
    pub fn hit_with(blow: &mut Blow) -> Deed {
        Deed { what: What::Hit, which: 0, with: (blow as *mut Blow).cast() }
    }

    /// `CSE_Abstract`, `IReader`, `SHit` or another one, as [`What`] tells
    pub fn with(self) -> *mut c_void {
        self.with
    }

    /// Where the answer to a question goes
    pub fn answer<T>(self) -> *mut T {
        self.with.cast()
    }

    pub unsafe fn text<'a>(self) -> &'a CStr {
        CStr::from_ptr(self.with.cast())
    }

    /// Of [`What::Hit`]. Scripts may change it whenever they are asked something.
    pub unsafe fn blow<'a>(self) -> &'a mut Blow {
        &mut *self.with.cast()
    }
}

/// What there is to ask about objects
pub struct Game;

const _: () = assert!(size_of::<Struck>() == 24);

/// `XrRsBodyBlow`: what a hit does to somebody
#[repr(C)]
pub struct Struck {
    pub hit: *mut Blow,
    /// Where it comes from, as he sees it
    pub from: Vec3,
    /// Of his health
    pub lost: f32,
}

/// What every object lives with. [`Object`] has functions for most of it, below.
pub struct Everybody;

impl Game {
    /// The object with this number, which may be about to go
    pub unsafe fn find_any(&self, id: u16) -> Option<Object> {
        find(id)
    }

    /// `H_SetParent`: the holder has a thing now, or lets go of it.
    pub unsafe fn hold(&self, thing: Object, holder: Option<Object>, just_before_destroy: bool) {
        things::change_parent(thing, holder, just_before_destroy);
    }

    /// Whether the configs of the game have this section
    pub unsafe fn has_section(&self, name: &CStr) -> bool {
        settings().section(name.to_bytes()).is_some()
    }
}

impl Everybody {
    /// Any of the ball is on the screen: `ViewBase.testSphere_dirty`
    pub fn is_ball_seen(&self, at: Vec3, radius: f32) -> bool {
        crate::environment::seen().test_sphere_dirty(at, radius)
    }

    /// The dice of the engine, `::Random`
    pub fn random(&self) -> &'static Shared {
        program::random()
    }

    /// `timeServer`
    pub unsafe fn server_time(&self) -> u32 {
        engine_cpp::time(engine_cpp::Which::Game)
    }

    /// The same as [`Self::random`] for what draws as C++ does, without looking whether another thread does so too
    pub fn random_unlocked(&self) -> *mut Random {
        core::ptr::from_ref(self.random()).cast_mut().cast()
    }

    /// The time of the game's world, or that of the level without A-Life
    pub fn world_time(&self) -> u64 {
        // SAFETY: there is a level.
        unsafe { xr_rs_alife_time() }
    }

    /// `Actor()`
    pub fn player(&self) -> Option<Object> {
        crate::creatures::player()
    }

    /// To the server, which reads it at once
    pub fn send(&self, packet: &mut NetPacket) {
        xr_rs_server_message(packet)
    }

}

pub fn game() -> &'static Game {
    &Game
}

pub fn everybody() -> &'static Everybody {
    &Everybody
}

/// What C++ does for every object of the game, a `CGameObject`
impl Object {
    /// `processing_activate`, `processing_deactivate`: whether it has frames
    pub unsafe fn work(self, on: bool) {
        things::has_frames(self, on);
    }

    /// Whether the tree of the level finds it as one of these: `STYPE_...`
    pub unsafe fn has_in_tree(self, kinds: u32) -> bool {
        self.sorts() & kinds != 0
    }

    /// What the tree of the level finds it as: `STYPE_...`
    pub unsafe fn set_in_tree(self, kinds: u32, on: bool) {
        let known_as = (*self.in_tree()).kind_mut();
        *known_as = if on { *known_as | kinds } else { *known_as & !kinds };
    }

    /// [`send_event`] for it
    pub unsafe fn send_event(self, event: u16, write: impl FnOnce(&mut NetPacket)) {
        send_event(event, self.id(), write);
    }
    /// A record of a thing that it is to get, for [`crate::entities::for_game::send`]
    pub unsafe fn make_supply<'a>(self, section: &CStr) -> Option<Entity<'a>> {
        let place = self.position();
        let record = xr_rs_level_spawn_item(section.as_ptr(), &[place.x, place.y, place.z], (*self.stands_on()).cell, self.id(), true);
        (!record.is_null()).then(|| Entity::new(record))
    }

    /// What others think of who has hit it. `None`: he has killed it.
    pub unsafe fn blame(self, who: Option<Object>, damage: Option<f32>) {
        crate::rules::relations::blame(self, who, damage.is_none())
    }
}

/// `u_EventGen` and `u_EventSend`: an event with this number (`GE_...`) for the object with that one. `write` adds the rest.
pub unsafe fn send_event(event: u16, to: u16, write: impl FnOnce(&mut NetPacket)) {
    const M_EVENT: u16 = 8;
    let mut packet = NetPacket::new();
    let head = packet.w_begin(M_EVENT).and_then(|()| packet.w_u32(everybody().server_time())).and_then(|()| packet.w_u16(event)).and_then(|()| packet.w_u16(to));
    head.expect("an empty packet has room");
    write(&mut packet);
    everybody().send(&mut packet);
}

/// A hit for the object with this number. Who hits and with what is in the blow.
pub unsafe fn send_hit(to: u16, blow: &Blow) {
    send_event(ev::HIT, to, |packet| blow.tell(packet).expect("a hit is short"));
}

/// Any of them, by the numbers of the game: `GET_RANDOM`. There has to be one.
pub fn any<T>(all: &[T]) -> &T {
    &all[everybody().random().rand_i_range(0, all.len() as i32) as usize]
}

/// The object with this number, `net_Find`. It may be about to go.
pub fn find(id: u16) -> Option<Object> {
    crate::object_lists::of_level()?.numbered(id).and_then(|object| Object::new(object.address()))
}

/// The configs of the game
pub unsafe fn config() -> Config {
    config_of(game_config())
}

/// The same as `CInifile`
pub(crate) fn game_config() -> *mut c_void {
    configs::settings_for_cpp().cast_mut().cast()
}

/// The same with all its lines
pub fn lines_of_config() -> &'static crate::configs::Config {
    settings()
}

/// A line of a `CInifile`, or of none
///
/// # Safety
/// `ini` is one or null.
pub unsafe extern "C" fn line_of_config(ini: *mut c_void, section: *const c_char, line: *const c_char, needed: i32) -> *const c_char {
    let config = if ini.is_null() { null() } else { configs::config_of(ini.cast()) };
    xr_rs_config_value(config, section, line, needed)
}

/// Those of a model or of a spawned thing, a `CInifile`
pub unsafe fn config_of(ini: *mut c_void) -> Config {
    Config::new(ini, line_of_config)
}

/// The same with all its lines. None if there is no `CInifile`
pub(crate) unsafe fn own_lines(ini: *mut c_void) -> Option<&'static crate::configs::Config> {
    if ini.is_null() { None } else { configs::config_of(ini.cast()).as_ref() }
}

pub unsafe fn has_section_in(ini: *mut c_void, name: &CStr) -> bool {
    !ini.is_null() && configs::config_of(ini.cast()).as_ref().is_some_and(|config| config.section(name.to_bytes()).is_some())
}

/// What a thing is in the game
#[derive(Clone, Copy)]
pub struct Me {
    pub object: Object,
    /// `CPhysicsShellHolder`. Null if it is none
    pub solid: *mut Solid,
    pub game: &'static Game,
    pub kind: Kind,
}

impl Me {
    // ---- deeds ----

    /// What the class before does then
    pub unsafe fn usual(self, deed: Deed) -> bool {
        if self.kind.is_for_hands() { holdable::usual(self, deed) } else { self.before(deed) }
    }

    /// What [`levels`] has for it
    pub(crate) unsafe fn before(self, deed: Deed) -> bool {
        levels::usual(self.object, self.kind, deed)
    }

    /// Another deed of a class before, with the same things as this one
    pub unsafe fn also(self, what: What, deed: Deed) -> bool {
        self.usual(Deed { what, ..deed })
    }

    /// What the server knows of it
    pub unsafe fn record<'a>(self, deed: Deed) -> Entity<'a> {
        Entity::new(deed.with.cast())
    }

    /// The next byte of a saved game
    pub unsafe fn byte(self, deed: Deed) -> u8 {
        streams::read(deed.with, |saved| saved.r_u8()).unwrap_or(0)
    }

    /// The next text of a saved game, `r_stringZ`
    pub unsafe fn text(self, deed: Deed) -> CString {
        const MOST: usize = 4096;
        let mut text = Vec::new();
        while text.len() < MOST {
            match self.byte(deed) {
                0 => break,
                letter => text.push(letter),
            }
        }
        CString::new(text).expect("without a zero")
    }

    /// The bone that was hit and how badly. Scripts and the body know then.
    pub unsafe fn struck(self, deed: Deed) -> (u16, f32) {
        self.object.tell_hit(deed.blow());
        let blow = &*deed.blow();
        if let Some(body) = self.object.body() {
            bodies::take_hit(body, &{ blow.place.0 }, &blow.dir, blow.impulse, blow.bone, blow.kind == crate::hit::kind::EXPLOSION);
        }
        (blow.bone, blow.power)
    }

    /// `Die` of the class before, by nobody
    pub unsafe fn die(self) {
        self.usual(Deed { what: What::Dies, which: 0, with: null_mut() });
    }

    /// `shedule_Update` of the class before
    pub unsafe fn think(self, milliseconds: u32) {
        self.usual(Deed { what: What::Think, which: milliseconds, with: null_mut() });
    }

    // ---- itself ----

    /// `setVisible` and `setEnabled`
    pub unsafe fn show(self, is_seen: bool, is_enabled: bool) {
        self.show_other(self.object, is_seen, is_enabled);
    }

    pub unsafe fn show_other(self, thing: Object, is_seen: bool, is_enabled: bool) {
        thing.show(is_seen);
        thing.enable(is_enabled);
    }

    /// Whether it has frames: `processing_activate`, `processing_deactivate`
    pub unsafe fn work(self, on: bool) {
        self.object.work(on);
    }

    pub unsafe fn wake_up_always(self, on: bool) {
        let planned = self.object.planned();
        if on {
            Planned::set_pace(planned, 1, 1);
        }
        Planned::plan(planned, on, true);
    }

    pub unsafe fn set_tip(self, text: *const c_char) {
        self.object.set_tip(text);
    }

    /// Calls the function that its section names there, if it does.
    pub unsafe fn tell_script(self, line: &CStr) {
        if let Some(function) = self.with_section(|from| from.ask_text(line, false).map(CStr::to_owned)) {
            self.object.tell_scripts(&function);
        }
    }

    /// Null if it has none
    pub unsafe fn model(self) -> Bones {
        let look = self.object.visual();
        if look.is_null() { null_mut() } else { models::bones(look.cast()) }
    }

    /// The bones of its model are what can be hit, if it has one.
    pub unsafe fn be_hit_by_bones(self) {
        self.object.set_shape(null_mut());
        if !self.object.visual().is_null() {
            self.object.set_shape(xr_rs_form_of_model(self.object.address(), false));
        }
    }

    // ---- its body ----

    /// Null if it has none
    pub unsafe fn shell(self) -> Shell {
        (*self.solid).shell()
    }

    /// `P_build_Shell`: a shell of the bones, at its place in the world
    pub unsafe fn make_shell(self, is_asleep: bool) -> Shell {
        let shell = crate::physics::making::build_only(self.object);
        (*self.solid).set_shell(shell);
        *bodies::frame(shell) = self.object.place();
        bodies::activate_here(shell, is_asleep, true);
        bodies::resist_air_as_usual(shell);
        shell
    }

    /// `active_ignore_collision`, if somebody wants that
    pub unsafe fn ignore_some(self) {
        if !self.shell().is_null() && (*self.solid).ignores_some() {
            self.object.passes_some();
        }
    }

    /// It goes to where its shell is, if it has one.
    pub unsafe fn follow_shell(self) -> bool {
        let shell = self.shell();
        if !shell.is_null() {
            let mut place = Matrix::IDENTITY;
            bodies::shown(shell, &mut place);
            self.object.set_place(place);
        }
        !shell.is_null()
    }

    // ---- the game ----

    /// Seconds since the start, and since the last frame
    pub unsafe fn now(self) -> (f32, f32) {
        let time = &(*data()).time;
        (time.global, time.delta)
    }

    pub unsafe fn find(self, id: u16) -> Option<Object> {
        find(id)
    }

    /// `H_SetParent`: it has a thing now, or lets go of it.
    pub unsafe fn hold(self, thing: Object, has: bool, just_before_destroy: bool) {
        self.game.hold(thing, has.then_some(self.object), just_before_destroy);
    }

    pub unsafe fn config_at(self, ini: *mut c_void) -> Config {
        config_of(ini)
    }

    pub unsafe fn has_section(self, ini: *mut c_void, name: &CStr) -> bool {
        has_section_in(ini, name)
    }

    /// Reads a section of what the level says of it, if there is one.
    pub unsafe fn with_own_section<R>(self, name: &CStr, read: impl FnOnce(&Section) -> R) -> Option<R> {
        let ini = (*self.object.life()).ini;
        self.has_section(ini, name).then(|| read(&Section::new(&self.config_at(ini), name)))
    }

    /// Reads its section in the configs of the game.
    pub unsafe fn with_section<R>(self, read: impl FnOnce(&Section) -> R) -> R {
        self.with_section_of_game(self.object.section().c_str().unwrap_or_default(), read)
    }

    pub unsafe fn with_section_of_game<R>(self, name: &CStr, read: impl FnOnce(&Section) -> R) -> R {
        read(&Section::new(&config(), name))
    }
}

/// What the face says of itself: [`Whole::IS`]
pub mod is {
    /// `AlwaysTheCrow`: it has frames also where nobody looks.
    pub const LIVELY: u32 = 1;
    /// `is_ai_obstacle`
    pub const OBSTACLE: u32 = 2;
    /// Not `UsedAI_Locations`
    pub const WITHOUT_CELLS: u32 = 4;
    /// `net_SaveRelevant`
    pub const SAVED: u32 = 8;
    /// Not `renderable_ShadowGenerate`
    pub const WITHOUT_SHADOW: u32 = 16;
    /// Not `register_schedule`: it never thinks.
    pub const THOUGHTLESS: u32 = 32;
}

pub trait Whole: Sized + 'static {
    /// Of [`is`]
    const IS: u32;
    /// The deeds from [`What::Reads`] on that it does itself: `What::Reads.bit() | ...`. The others go past Rust.
    const WANTS: u32 = 0;

    unsafe fn new(me: Me) -> Self;

    /// Does a deed. What a thing does not know it leaves to [`Me::usual`].
    unsafe fn does(it: *mut Self, deed: Deed) -> bool;

    /// What it has if parts can come off it, or if it can be destroyed
    unsafe fn skeleton(_: *mut Self) -> Option<*mut Skeleton> {
        None
    }
    unsafe fn pieces(_: *mut Self) -> Option<*mut Pieces> {
        None
    }
    /// What it is in the hands, if it can be there. It ends with the thing.
    unsafe fn held(_: *mut Self) -> Option<Held> {
        None
    }
}

/// `XrRsWholeClass`
#[repr(C)]
pub struct Class {
    // C++ knows the first five.
    pub(crate) make: unsafe extern "C-unwind" fn(Object, *mut Solid, Kind) -> *mut c_void,
    pub(crate) drop: unsafe extern "C-unwind" fn(*mut c_void),
    does: unsafe extern "C-unwind" fn(*mut c_void, What, u32, *mut c_void) -> bool,
    traits: u32,
    wants: u32,
    of: fn() -> TypeId,
    skeleton: unsafe fn(*mut c_void) -> Option<*mut Skeleton>,
    pieces: unsafe fn(*mut c_void) -> Option<*mut Pieces>,
    held: unsafe fn(*mut c_void) -> Option<Held>,
}

impl Class {
    /// Of [`is`]
    pub(crate) fn is(&self, which: u32) -> bool {
        self.traits & which != 0
    }

    /// Whether it hears of this deed: of those that only some want, only if it has said so
    pub(crate) fn wants(&self, what: What) -> bool {
        let at = what as u32;
        !(What::Reads as u32..=What::Lively as u32).contains(&at) || self.wants & what.bit() != 0
    }

    const fn of<T: Whole>() -> Class {
        Class {
            make: make::<T>,
            drop: drop_it::<T>,
            does: does::<T>,
            traits: T::IS,
            wants: T::WANTS,
            of: TypeId::of::<T>,
            skeleton: |it| unsafe { T::skeleton(it.cast()) },
            pieces: |it| unsafe { T::pieces(it.cast()) },
            held: |it| unsafe { T::held(it.cast()) },
        }
    }
}

unsafe extern "C-unwind" fn make<T: Whole>(object: Object, solid: *mut Solid, kind: Kind) -> *mut c_void {
    (*object.life()).whole_kind = kind as u32;
    let it = Box::into_raw(Box::new(T::new(Me { object, solid, game: game(), kind }))).cast();
    (*object.life()).whole = it;
    it
}

/// What Rust has of an object, for all that did not make it
impl Object {
    /// Which of these it is. None for one whose class is still in C++
    pub fn whole_kind(self) -> Option<Kind> {
        // SAFETY: only `make` writes there.
        unsafe {
            let life = self.life();
            (!(*life).whole.is_null()).then(|| core::mem::transmute::<u32, Kind>((*life).whole_kind))
        }
    }

    /// Does a deed as its class says. False too if its class is still in C++
    pub(crate) unsafe fn does<T>(self, what: What, which: u32, with: *mut T) -> bool {
        self.deed(Deed::of(what, which, with)).unwrap_or(false)
    }

    /// It does a deed. None for one whose class is still in C++
    ///
    /// # Safety
    /// What goes with the deed is what [`What`] says.
    pub(crate) unsafe fn deed(self, deed: Deed) -> Option<bool> {
        let class = xr_rs_whole_class(self.whole_kind()?);
        Some((class.does)((*self.life()).whole, deed.what, deed.which, deed.with))
    }

    /// Whether its class says this of itself: one of [`is`]
    pub(crate) fn is_always(self, what: u32) -> bool {
        self.whole_kind().is_some_and(|kind| xr_rs_whole_class(kind).traits & what != 0)
    }

    /// Itself, if its class is `T`. As with [`Me`], nothing of it may be borrowed while the game is asked.
    pub fn whole<T: Whole>(self) -> Option<*mut T> {
        let kind = self.whole_kind()?;
        // SAFETY: as above. The class says what `make` has made.
        ((xr_rs_whole_class(kind).of)() == TypeId::of::<T>()).then(|| unsafe { (*self.life()).whole.cast() })
    }

    /// Its own, not that of the body of a creature: `PHSkeleton`
    pub(crate) fn skeleton(self) -> Option<*mut Skeleton> {
        let class = xr_rs_whole_class(self.whole_kind()?);
        // SAFETY: as above
        unsafe { (class.skeleton)((*self.life()).whole) }
    }

    pub(crate) fn pieces(self) -> Option<*mut Pieces> {
        let class = xr_rs_whole_class(self.whole_kind()?);
        // SAFETY: as above
        unsafe { (class.pieces)((*self.life()).whole) }
    }

    /// What it is in the hands. None for what cannot be there
    pub(crate) fn held(self) -> Option<Held> {
        let class = xr_rs_whole_class(self.whole_kind()?);
        // SAFETY: as above
        unsafe { (class.held)((*self.life()).whole) }
    }
}

/// A thing that has nothing of its own: what [`levels`] knows of its [`Kind`] is all that it does.
struct Common(Me);

impl Whole for Common {
    const IS: u32 = 0;

    unsafe fn new(me: Me) -> Self {
        Common(me)
    }
    unsafe fn does(it: *mut Self, deed: Deed) -> bool {
        (*it).0.usual(deed)
    }
}

/// Its class goes, and those it is made of come next. From here on nobody finds what Rust has of it, and [`drop_it`] ends that.
pub(crate) unsafe extern "C-unwind" fn xr_rs_whole_ends(it: Object) {
    let beast = it.whole::<Beast>();
    if let Some(beast) = beast {
        (*beast).ends();
    }
    if beast.is_some() || it.whole::<Stalker>().is_some() {
        support::xr_rs_support_delete(support::of(it));
    }
    (*it.life()).whole = null_mut();
}

unsafe extern "C-unwind" fn drop_it<T: Whole>(it: *mut c_void) {
    let held = T::held(it.cast());
    drop(Box::from_raw(it.cast::<T>()));
    if let Some(held) = held {
        held.ends();
    }
}

unsafe extern "C-unwind" fn does<T: Whole>(it: *mut c_void, what: What, which: u32, with: *mut c_void) -> bool {
    T::does(it.cast(), Deed { what, which, with })
}

#[no_mangle]
pub extern "C" fn xr_rs_whole_class(kind: Kind) -> &'static Class {
    match kind {
        Kind::Lamp => const { &Class::of::<Lamp>() },
        Kind::Projector => const { &Class::of::<Projector>() },
        Kind::Chest => const { &Class::of::<Chest>() },
        Kind::WayOut => const { &Class::of::<WayOut>() },
        Kind::Crow => const { &Class::of::<Crow>() },
        Kind::Phantom => const { &Class::of::<Phantom>() },
        Kind::Trader => const { &Class::of::<Trader>() },
        Kind::Bloodsucker | Kind::Boar | Kind::Burer | Kind::Cat | Kind::Chimera | Kind::Controller | Kind::Dog | Kind::Flesh | Kind::Fracture => {
            const { &Class::of::<Beast>() }
        }
        Kind::Giant | Kind::Poltergeist | Kind::Pseudodog | Kind::PsyDog | Kind::PsyDogPhantom | Kind::Snork | Kind::Tushkano | Kind::Zombie => {
            const { &Class::of::<Beast>() }
        }
        Kind::Rat => const { &Class::of::<Rat>() },
        Kind::Food | Kind::Bottle | Kind::Medkit | Kind::Antirad | Kind::Meal => const { &Class::of::<Edible>() },
        Kind::Ammo => const { &Class::of::<AmmoBox>() },
        Kind::Outfit | Kind::Helmet | Kind::Backpack => const { &Class::of::<Dress>() },
        Kind::Debris => const { &Class::of::<Debris>() },
        Kind::Loose => const { &Class::of::<Loose>() },
        Kind::Destroyable => const { &Class::of::<Destroyable>() },
        Kind::Pane => const { &Class::of::<Pane>() },
        Kind::Ladder => const { &Class::of::<Ladder>() },
        Kind::Restrictor | Kind::SmartZone => const { &Class::of::<Plain>() },
        Kind::ScriptZone => const { &Class::of::<ScriptZone>() },
        Kind::SmartCover => const { &Class::of::<SmartCover>() },
        Kind::Artefact | Kind::MercuryBall | Kind::BastArtefact | Kind::GraviArtefact | Kind::BlackGraviArtefact | Kind::ElectricBall => {
            const { &Class::of::<Artefact>() }
        }
        Kind::Gun => const { &Class::of::<Gun>() },
        Kind::Device | Kind::SimpleDetector | Kind::AdvancedDetector | Kind::EliteDetector | Kind::ScientificDetector | Kind::Dosimeter | Kind::Flashlight => {
            const { &Class::of::<Tool>() }
        }
        Kind::Bolt | Kind::Grenade => const { &Class::of::<Missile>() },
        Kind::Flare => const { &Class::of::<Flare>() },
        Kind::Torch => const { &Class::of::<Torch>() },
        Kind::Car => const { &Class::of::<Car>() },
        Kind::Helicopter => const { &Class::of::<Heli>() },
        Kind::Canister => const { &Class::of::<Canister>() },
        Kind::Rocket => const { &Class::of::<Rocket>() },
        Kind::Seat => const { &Class::of::<Seat>() },
        Kind::Stand => const { &Class::of::<Stand>() },
        Kind::Document => const { &Class::of::<Document>() },
        Kind::Pda => const { &Class::of::<Phone>() },
        Kind::Stalker => const { &Class::of::<Stalker>() },
        Kind::Thing | Kind::Scope | Kind::Silencer | Kind::Launcher | Kind::Scripted => const { &Class::of::<Common>() },
        Kind::Player => const { &Class::of::<crate::player::Played>() },
        _ => const { &Class::of::<Anomaly>() },
    }
}
