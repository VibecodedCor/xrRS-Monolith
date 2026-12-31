//! The player as a whole: what of them is in Rust, and what the steps of their day ask that Rust can answer by itself. The rest of `CActor`
//! is asked in C++. Port of parts of `src/xrGame/Actor.cpp`, `Actor_order.cpp`, `ActorInput.cpp`, `Actor_Events.cpp` and `ActorNightVision.cpp`.
//!
//! Scripts run in many of the steps and may change everything, so nothing here is borrowed over a question.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_condition::{danger, effort, tired, too_heavy, who, Effort};
use crate::condition::Condition;
use crate::engine_cpp::say;
use crate::game_settings::{flags::*, AllowAccelDuringLookOut, psActorFlags};
use crate::items::bag::{BagKept, Carried};
use crate::items::owner::Owner;
use crate::items::carried::LETS_SPRINT;
use crate::key_bindings;
use crate::object::{Kind, Object};
use crate::player_update::{Hears, Update};
use crate::scripts::calls::{Function, Kept};
use crate::scripts::gear::{put, Table};
use crate::weather_config::Section;
use crate::whole::{config, Deed};
use crate::actor_movement::{self as walk, ANY_MOVE};
use crate::interface::game_windows;
use crate::graphics::scene::Scene;
use crate::items::gun::Arm;
use crate::player_pick_up;
use core::cell::Cell;
use core::ffi::c_void;

pub(crate) use doors::{};
mod day;
mod doors;
pub(crate) mod face;

pub(crate) mod hands;
mod moving;
mod night;
mod shock;
mod whole;

pub(crate) use doors::touched;

pub(crate) use day::controlled;
pub(crate) use moving::{xr_rs_camera_creature as known_creature, xr_rs_camera_known as known_creatures};

pub use whole::Played;

/// The player. They are kept by the object of the game, see [`Played`].
#[derive(Clone, Copy)]
pub struct Player(*mut Played);

/// The effects of the camera and the picture, `src/xrGame/CameraEffector.h`
pub(crate) mod kinds {
    pub const FALL: i32 = 2;
    pub const SHOT: i32 = 4;
    pub const AIMING: i32 = 5;
    pub const BOBBING: i32 = 7;
    pub const OF_USER: i32 = 12;
    pub const MOVING: i32 = 19;
    pub const HIT: i32 = 51;
    pub const ALCOHOL: i32 = 52;
    pub const FIRE_HIT: i32 = 53;
    pub const NIGHT_VISION: i32 = 55;
    pub const MADNESS: i32 = 56;
    pub const DEATH: i32 = 60;
}

/// `GE_TRADER_FLAGS`, and the flag that night vision is on
const TRADER_FLAGS: u16 = 55;
const SEES_AT_NIGHT: u32 = 1 << 1;

#[allow(clippy::mut_from_ref)]
impl Player {
    // SAFETY of all blocks here: the parts live as long as the player, and nobody else has them during such a short time.

    pub(crate) fn update(&self) -> &mut Update {
        unsafe { &mut (*self.0).update }
    }
    pub(crate) fn condition(&self) -> &mut Condition {
        unsafe { &mut *(*self.0).condition }
    }
    pub fn bag(&self) -> &BagKept {
        unsafe { Owner::bag(self.owner()) }
    }
    pub(crate) fn is_alive(&self) -> bool {
        self.condition().health > 0.0
    }
    /// Whether that is the car they are in
    pub(crate) fn drives(&self, car: Object) -> bool {
        car.is(Kind::Car) && self.vehicle() == Some(car)
    }
    /// They sit in something, or stand at a gun.
    pub(crate) fn rides(&self) -> bool {
        unsafe { (*self.0).vehicle.is_some() }
    }
    pub(crate) fn looks_at(&self) -> Option<Object> {
        unsafe { (*self.0).looks_at }
    }
    pub(crate) unsafe fn item(&self, thing: Object) -> Carried {
        Carried::of(thing)
    }
    /// See [`tired`]
    fn is_tired(&self, what: u32) -> bool {
        tired(&mut who(self.condition(), 0), what)
    }
    fn is_down(&self, what: u32) -> bool {
        (0..2).any(|which| key_bindings::bound(what, which).is_some_and(|key| key.number() != 0 && crate::typing::is_down(key.number())))
    }
    /// They hold a body.
    unsafe fn drags(&self) -> bool {
        crate::physics::walker::xr_rs_mover_holds(self.mover())
    }
    fn says(&self, line: &core::ffi::CStr) {
        if let Some(windows) = game_windows::now() {
            unsafe { windows.caption(line, true) };
        }
    }

    /// Heavy breathing when tired or limping, blood and danger
    fn breathe(&self) {
        let limps = self.is_tired(2);
        let c = self.condition();
        let danger = c.player.as_ref().map_or(0.0, |p| danger(&p.actor));
        let hears = Hears { bleeding: c.bleeding(), danger, alive: c.health > 0.0, limps, god: psActorFlags.get() & AF_GODMODE_RT != 0 };
        unsafe { self.voice().goes_on(self.me().address(), &hears) }
    }

    fn empty_belt(&self) {
        while let Some(thing) = self.bag().first_on_belt() {
            self.bag().to_bag(thing, false);
        }
    }

    // ---- whether they can move ----

    /// `CanMove`. What they are told if they try and cannot
    unsafe fn can_move(&self) -> bool {
        let is_heavy = |p: &Self| {
            let (weight, most) = if is_god() { (0.0, 1.0) } else { (p.bag().weight(), p.most_walk_weight()) };
            too_heavy(&mut who(p.condition(), 0), weight, most)
        };
        let told = if self.is_tired(0) {
            c"cant_walk"
        } else if is_heavy(self) {
            c"cant_walk_weight"
        } else {
            return !(*self.owner()).talks;
        };
        if self.movement().wants(ANY_MOVE) {
            self.says(told);
        }
        false
    }

    unsafe fn can_accelerate(&self) -> bool {
        !self.is_tired(2) && !self.drags() && self.movement().may_hurry(day::clock().global_ms)
    }

    /// Whether what they have in the hands and wear lets them sprint
    fn is_free_to_sprint(&self) -> bool {
        let lets = |thing: Carried| !thing.is_there() || thing.is(LETS_SPRINT);
        lets(self.bag().in_hands()) && self.bag().outfit().is_none_or(|_| lets(self.bag().in_slot(OUTFIT)))
    }

    unsafe fn is_fit_to_jump(&self) -> bool {
        !self.is_tired(1) && !self.drags() && !self.update().is_aiming()
    }

    /// `MaxWalkWeight`
    pub(crate) fn most_walk_weight(&self) -> f32 {
        let c = self.condition();
        let more = who(c, 0).carries_more();
        c.player.as_ref().map_or(0.0, |p| p.actor.max_walk_weight) + self.bag().more_weight(more)
    }

    pub(crate) fn most_weight(&self) -> f32 {
        self.bag().most_weight(who(self.condition(), 0).carries_more())
    }

    pub(crate) fn does_effort(&self, what: Effort) {
        let costs = self.costs();
        effort(&mut who(self.condition(), 0), &costs.with(self.bag().losses()), what);
    }

    unsafe fn has_jumped(&self) {
        if let Some(f) = Function::find_for::<bool>(b"_G.CActor_on_jump") {
            f.call(());
        }
        if !is_god() {
            self.does_effort(Effort::Jump { weight: self.bag().weight() / self.most_weight() });
        }
    }

    /// `HitArtefactsOnBelt`: what of a hit gets through artefacts, or what a script makes of it
    fn soften(&self, power: f32, kind: u32) -> f32 {
        // SAFETY: scripts are open while there is a player.
        let of_script = unsafe {
            Function::find(b"_G.CActor__HitArtefactsOnBelt").and_then(|f| {
                let table = Table(move |l| {
                    put(l, c"override", false);
                    put(l, c"hit_power", power);
                });
                let answer: Kept = f.answer((table, power, f64::from(kind)));
                let is_changed = answer.field(b"override").and_then(|is| is.get::<bool>()) == Some(true);
                is_changed.then(|| answer.field(b"hit_power").and_then(|power| power.get::<f32>()).unwrap_or(0.0))
            })
        };
        of_script.unwrap_or_else(|| crate::items::wearing::xr_rs_wearing_leave(self.bag(), power, kind))
    }

    /// A script can keep the player from eating and using something.
    unsafe fn eats(&self, thing: Object, item: Carried) -> bool {
        let Some(may) = Function::find_for::<bool>(b"_G.CInventory__eat") else { return false };
        may.ask::<bool>((thing.for_scripts(),)) && {
            self.bag().eat(item);
            true
        }
    }
}

/// `Render_Last`: the hands of whoever is seen through, which only the player has
pub(crate) unsafe fn draws_hands(who: Object, graph: *mut c_void) {
    let scene = graph.cast::<Scene>();
    (*scene).set_of_hands(true);
    crate::graphics::scene::draws_as(scene, who.root());
    if let Some(player) = Player::of(who) {
        player.draws_hands(graph);
    }
    (*scene).set_of_hands(false);
}

// ---- who answers ----

/// A step that asks, and what it is about
struct Asking {
    player: Player,
    /// What the object was told, if it was told something
    deed: Option<Deed>,
    /// Seconds since the last step
    dt: f32,
    /// The key or how far the mouse went
    input: (i32, i32),
    /// What an event is about
    object: Cell<Option<Object>>,
    /// What they may still pick up in this frame
    may_pick_up: Cell<player_pick_up::Allowed>,
    arm: Cell<Option<Arm>>,
    /// How high they jump
    jump: Cell<f32>,
    /// What does harm to them near by
    monster: Cell<Option<Object>>,
}

/// None: what it is about is not there.
type Answer = Option<u32>;
const DONE: Answer = Some(0);
fn yes(is: bool) -> Answer {
    Some(is.into())
}

impl Asking {
    fn new(player: Player) -> Self {
        Asking {
            player,
            deed: None,
            dt: 0.0,
            input: (0, 0),
            object: Cell::new(None),
            may_pick_up: Cell::new(player_pick_up::ANYTHING),
            arm: Cell::new(None),
            jump: Cell::new(0.0),
            monster: Cell::new(None),
        }
    }
    fn slot(&self, slot: u32) -> Carried {
        self.player.bag().in_slot(slot as u16)
    }
}

/// What moving asks
struct Moving {
    player: Player,
}

unsafe extern "C-unwind" fn moves(ctx: *mut c_void, what: walk::Ask, which: u32, number: f32) -> i32 {
    use walk::Ask;
    let now = &*ctx.cast::<Moving>();
    let p = now.player;
    match what {
        Ask::CanMove => p.can_move().into(),
        Ask::Aim => i32::from(p.update().is_aiming()) | if AllowAccelDuringLookOut.get() != 0 { 2 } else { 0 },
        Ask::FitToJump => p.is_fit_to_jump().into(),
        Ask::FitToSprint => (p.can_accelerate() && !p.is_tired(1) && p.is_free_to_sprint()).into(),
        Ask::CanAccelerate => p.can_accelerate().into(),
        Ask::Jumped => {
            p.has_jumped();
            0
        }
        Ask::Landed => {
            if let Some(f) = Function::find_for::<bool>(b"_G.CActor_on_land") {
                f.call((number,));
            }
            0
        }
        _ => p.answers_moving(what, which, number),
    }
}

/// `OUTFIT_SLOT`
const OUTFIT: u16 = 7;

/// What scripts are told when something goes wrong with the player
const CRITICAL: [&[u8]; 8] = [
    b"_G.on_actor_critical_power",
    b"_G.on_actor_critical_max_power",
    b"_G.on_actor_bleeding",
    b"_G.on_actor_satiety",
    b"_G.on_actor_radiation",
    b"_G.on_actor_psy",
    b"_G.on_actor_cant_walk_weight",
    b"_G.on_actor_weapon_jammed",
];

/// `STYPE_REACTTOSOUND`
const REACTS_TO_SOUND: u32 = 1 << 4;
/// `LatencyFlash`
const FLASH: u32 = 7;
/// `GE_OWNERSHIP_REJECT`
const REJECTED: u16 = 3;
/// `GEG_PLAYER_ATTACH_HOLDER`
const GETS_IN: u16 = 46;

/// The configs list the models of bodies that can be dragged.
unsafe fn may_be_dragged(body: Object) -> bool {
    body.visual_name().c_str().is_some_and(|model| Section::new(&config(), c"ph_capture_visuals").ask_text(model, false).is_some())
}

/// `GodMode`
pub fn is_god() -> bool {
    psActorFlags.get() & (AF_GODMODE | AF_GODMODE_RT) != 0
}

/// `CActor::throw_force`: what a script makes of the force of a throw
unsafe fn xr_rs_player_throws(missile: Object, force: f32) -> f32 {
    let Some(f) = Function::find_for::<f32>(b"_G.CActor__GetMissileThrowForce") else { return force };
    let new: f32 = f.ask((missile.for_scripts(), force));
    if new.is_finite() && new > 0.0 {
        return new;
    }
    say(format!("! [LUA] CActor: _G.CActor__GetMissileThrowForce returned invalid value {new} (must be > 0), ignoring"));
    force
}
