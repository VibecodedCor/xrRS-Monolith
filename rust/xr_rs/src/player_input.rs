//! What the player does with keys, the wheel and the mouse, and with whatever is in front of them: what comes after what, and
//! who gets a key before the player does. Port of `src/xrGame/ActorInput.cpp`.
//!
//! What a step does is asked of the game. Scripts run in many of them and may change all that is kept, so nothing here is
//! borrowed meanwhile, and an error goes through with the whole stack.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_movement::{Movement, Toggles, Wish};
pub use crate::level_input::Input;
use crate::player_cameras::View;
use crate::player_update::Update;
use crate::rules::{questions, Game};

/// The actions that have rules here: `EGameActions`, which xr_rs_player_input.h compares
pub(crate) mod action {
    pub const LEFT: u32 = 0;
    pub const RIGHT: u32 = 1;
    pub const UP: u32 = 2;
    pub const DOWN: u32 = 3;
    pub const CAMERA_1: u32 = 14;
    pub const CAMERA_3: u32 = 16;
    pub const ZOOM_IN: u32 = 17;
    pub const ZOOM_OUT: u32 = 18;
    pub const DETECTOR: u32 = 21;
    /// The knife
    pub const WEAPON_1: u32 = 22;
    pub const ARTEFACT: u32 = 28;
    pub const FIRE: u32 = 30;
    pub const ZOOM: u32 = 31;
    pub const SIGHT_CLOSER: u32 = 32;
    pub const SIGHT_AWAY: u32 = 33;
    pub const DROP: u32 = 39;
    pub const USE: u32 = 40;
    pub const PDA: u32 = 51;
    pub const NEXT_SLOT: u32 = 57;
    pub const LAST_SLOT: u32 = 58;
    pub const QUICK_1: u32 = 61;
    pub const QUICK_4: u32 = 64;
    pub const LOOK_AROUND: u32 = 93;
}

/// What the options say, of `psActorFlags`
pub(crate) mod option {
    pub const CROUCH: u32 = 1 << 10;
    pub const TAKES_ALL: u32 = 1 << 13;
    pub const WALK: u32 = 1 << 14;
    pub const SPRINT: u32 = 1 << 15;
    pub const LOOKOUT: u32 = 1 << 16;
    pub const LOOK_AROUND: u32 = 1 << 17;
}

/// What the wheel does: `XrRsWheel`
mod wheel {
    pub const SIGHT_TURNED: u32 = 1;
    pub const WEAPONS: u32 = 2;
    pub const WEAPONS_TURNED: u32 = 4;
}

questions! {
    /// What is asked of the game: [`crate::player`] answers.
    pub enum Ask {
        // ---- keys ----
        IsTalking,
        /// Whoever controls the player, a monster, lets the key through
        IsAllowed,
        /// Scripts can keep a weapon from firing
        ScriptLetsFire,
        IsAlive,
        /// In a vehicle or at a gun that stands
        Rides,
        RideTakesKey,
        RideTakesMouse,
        /// Weapons can be used there
        RideHasWeapons,
        /// The wheel turns the sight of a car
        SightTakesWheel,
        /// The thing in the hands or the inventory does something with the action
        ItemsTake,
        Options,
        WheelDoes,
        CanLookAround,
        SetCamera,
        /// Keys do not turn the one that goes round the player
        CameraTurns,
        /// With an action, and whether as fast as the mouse
        MoveCamera,
        /// So that the hands do not begin to idle
        HandsAreBusy,
        LookWithMouse,
        ToggleDetector,
        QuickUse,
        IsRunning,
        Drop,

        // ---- other weapons ----
        ActiveSlot,
        SlotBefore,
        HasItemIn,

        // ---- what is in front of the player ----
        /// A script says what it does when used, and it is nothing to take
        IsUsable,
        Use,
        /// The script leaves the rest to the game
        UsesAsUsual,
        HasBox,
        /// Unless it is closed
        OpenBox,
        DragsSomething,
        LetGo,
        /// A body or thing with physics is under the crosshair
        HasBody,
        IsDragKeyDown,
        /// By the configs and a script
        MayDrag,
        Drag,
        IsVehicle,
        GetIn,
        GetOut,
        HasPerson,
        IsPersonAlive,
        Talk,
        /// If they are really dead and not closed
        SearchPerson,
    }
}

/// The places for weapons, in the order in which they come after each other, and the action for each
const PLACES: [(u32, u32); 6] =
    [(1, action::WEAPON_1), (2, action::WEAPON_1 + 1), (3, action::WEAPON_1 + 2), (4, action::WEAPON_1 + 3), (11, action::ARTEFACT), (8, action::PDA)];
const KNIFE: u32 = PLACES[0].0;

/// `eflDisabled` and those after it
const LOOKS_AHEAD: u8 = 0;
pub(crate) const LOOKS_AROUND: u8 = 1;

/// Which keys of moving switch their state on and off
pub(crate) fn toggles(options: u32) -> Toggles {
    let has = |option| options & option != 0;
    Toggles { sprint: has(option::SPRINT), walk: has(option::WALK), crouch: has(option::CROUCH), lookout: has(option::LOOKOUT) }
}

/// The player, and what is kept about them. C++ and scripts have these too.
#[derive(Clone, Copy)]
struct Player<'a> {
    game: Game<'a, Ask>,
    movement: *mut Movement,
    view: *mut View,
    update: *mut Update,
}

impl Player<'_> {
    fn has(self, option: u32) -> bool {
        self.game.number(Ask::Options) & option != 0
    }

    // SAFETY of all these: they live as long as the player, and nobody else has them during such a short time.
    fn free_look(self) -> u8 {
        unsafe { (*self.view).free_look() }
    }
    fn look_around(self, begins: bool) {
        unsafe { (*self.view).look_around(begins) }
    }
    fn picks_up(self, does: bool) {
        unsafe { (*self.update).pick_up(does) }
    }
    fn wish(self, what: Wish, action: u32) {
        let toggles = toggles(self.game.number(Ask::Options));
        let looks_around = self.free_look() != LOOKS_AHEAD;
        unsafe { (*self.movement).wish(what, action, &toggles, looks_around) }
    }

    fn press(self, a: u32) {
        let game = self.game;
        if game.is(Ask::IsTalking) || !game.of(Ask::IsAllowed, a) {
            return;
        }
        if a == action::FIRE && !game.is(Ask::ScriptLetsFire) || !game.is(Ask::IsAlive) {
            return;
        }
        if a != action::USE && game.is(Ask::Rides) {
            return self.ride_takes(Input::Press, a);
        }
        if game.about(Ask::ItemsTake, a, 1) {
            return;
        }
        match a {
            action::LOOK_AROUND if self.has(option::LOOK_AROUND) => match self.free_look() {
                LOOKS_AHEAD if game.is(Ask::CanLookAround) => self.look_around(true),
                LOOKS_AROUND => self.look_around(false),
                _ => {}
            },
            action::LOOK_AROUND => {}
            action::CAMERA_1..=action::CAMERA_3 => game.act(Ask::SetCamera, a - action::CAMERA_1),
            action::DETECTOR => game.act(Ask::ToggleDetector, 0),
            action::USE => self.use_it(),
            action::DROP => unsafe { (*self.update).draw_back_begins() },
            action::NEXT_SLOT => self.other_weapon(false),
            action::LAST_SLOT => self.other_weapon(true),
            action::QUICK_1..=action::QUICK_4 => game.act(Ask::QuickUse, a - action::QUICK_1),
            _ => self.wish(Wish::Press, a),
        }
    }

    fn release(self, a: u32) {
        let game = self.game;
        if !game.of(Ask::IsAllowed, a) || !game.is(Ask::IsAlive) {
            return;
        }
        if a == action::USE && !self.has(option::TAKES_ALL) {
            self.picks_up(false);
        }
        if game.is(Ask::Rides) {
            return self.ride_takes(Input::Release, a);
        }
        if game.about(Ask::ItemsTake, a, 0) {
            return;
        }
        match a {
            action::DROP if game.is(Ask::IsRunning) => game.act(Ask::Drop, 0),
            action::DROP => {}
            _ => self.wish(Wish::Release, a),
        }
    }

    fn hold(self, a: u32) {
        let game = self.game;
        if !game.is(Ask::IsAlive) || !game.of(Ask::IsAllowed, a) || game.is(Ask::IsTalking) {
            return;
        }
        if game.is(Ask::Rides) {
            return game.act_on(Ask::RideTakesKey, Input::Hold as u32, a);
        }
        match a {
            // Up and down are the other way round for cameras.
            action::UP | action::DOWN if self.looks_steadily() => {
                game.act_on(Ask::MoveCamera, if a == action::UP { action::DOWN } else { action::UP }, 1)
            }
            action::LEFT | action::RIGHT if self.looks_steadily() && game.is(Ask::CameraTurns) => game.act_on(Ask::MoveCamera, a, 1),
            action::UP | action::DOWN | action::LEFT | action::RIGHT => {}
            action::ZOOM_IN | action::ZOOM_OUT => game.act_on(Ask::MoveCamera, a, 0),
            action::LOOK_AROUND => {
                if !self.has(option::LOOK_AROUND) && self.free_look() == LOOKS_AHEAD && game.is(Ask::CanLookAround) {
                    self.look_around(true);
                }
            }
            _ => self.wish(Wish::Hold, a),
        }
    }

    fn wheel(self, forwards: bool, back: bool) {
        let game = self.game;
        if game.is(Ask::Rides) && game.is(Ask::SightTakesWheel) {
            return;
        }
        let closer = forwards != (game.number(Ask::WheelDoes) & wheel::SIGHT_TURNED != 0);
        if game.about(Ask::ItemsTake, if closer { action::SIGHT_CLOSER } else { action::SIGHT_AWAY }, 1) {
            return;
        }
        let does = game.number(Ask::WheelDoes);
        if does & wheel::WEAPONS != 0 {
            let next = if does & wheel::WEAPONS_TURNED != 0 { back } else { forwards };
            self.other_weapon(!next);
        }
    }

    fn mouse(self) {
        let game = self.game;
        game.act(Ask::HandsAreBusy, 0);
        if game.is(Ask::Rides) {
            game.act(Ask::RideTakesMouse, 0);
        } else if self.looks_steadily() {
            game.act(Ask::LookWithMouse, 0);
        }
    }

    /// It does not begin or end to look around just now.
    fn looks_steadily(self) -> bool {
        self.free_look() <= LOOKS_AROUND
    }

    fn ride_takes(self, what: Input, a: u32) {
        self.game.act_on(Ask::RideTakesKey, what as u32, a);
        if self.game.is(Ask::RideHasWeapons) {
            self.game.act_on(Ask::ItemsTake, a, (what == Input::Press) as u32);
        }
    }

    /// The next weapon that there is, or the one before, as if its key was pressed
    fn other_weapon(self, back: bool) {
        let slot = [Ask::ActiveSlot, Ask::SlotBefore].map(|which| self.game.number(which)).into_iter().find(|&slot| slot != 0).unwrap_or(KNIFE);
        let there = |&&(slot, _): &&(u32, u32)| self.game.of(Ask::HasItemIn, slot);
        let place = PLACES.iter().position(|&(of, _)| of == slot);
        let found = match back {
            false => place.and_then(|i| PLACES[i + 1..].iter().find(there)),
            // A slot that is none of these counts as behind them, and the last place is left out as it always was.
            true => PLACES[..place.unwrap_or(PLACES.len() - 1)].iter().rev().find(there),
        };
        if let Some(&(_, key)) = found {
            self.press(key);
        }
    }

    /// `ActorUse`
    fn use_it(self) {
        let game = self.game;
        if game.is(Ask::Rides) {
            return game.act(Ask::GetOut, 0);
        }
        if !self.has(option::TAKES_ALL) {
            self.picks_up(true);
        }
        if game.is(Ask::DragsSomething) {
            game.act(Ask::LetGo, 0);
        }
        if game.is(Ask::IsUsable) {
            game.act(Ask::Use, 0);
        }
        if game.is(Ask::HasBox) {
            return game.act(Ask::OpenBox, 0);
        }
        if !game.is(Ask::UsesAsUsual) {
            return;
        }
        let mut drags = false;
        if game.is(Ask::HasBody) {
            if game.is(Ask::IsDragKeyDown) {
                drags = game.is(Ask::MayDrag) && !game.is(Ask::DragsSomething);
                if drags {
                    game.act(Ask::Drag, 0);
                }
            } else if game.is(Ask::IsVehicle) {
                return game.act(Ask::GetIn, 0);
            }
        }
        if game.is(Ask::HasPerson) {
            if game.is(Ask::IsPersonAlive) {
                game.act(Ask::Talk, 0);
            } else if !drags {
                game.act(Ask::SearchPerson, 0);
            }
        }
    }
}

/// `what` happens. `key`: the action, or how the wheel turns.
///
/// # Safety
/// The player has the three others.
pub(crate) unsafe fn gets(
    game: Game<Ask>, movement: *mut Movement, view: *mut View, update: *mut Update, what: Input, key: i32,
) {
    let player = Player { game, movement, view, update };
    match what {
        Input::Press => player.press(key as u32),
        Input::Release => player.release(key as u32),
        Input::Hold => player.hold(key as u32),
        Input::Wheel => player.wheel(key > 0, key < 0),
        Input::Move => player.mouse(),
    }
}
