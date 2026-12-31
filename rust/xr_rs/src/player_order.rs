//! What the player does in a frame, in an update that is planned, when hit and when they die: which step comes when, and which are
//! left out. Port of `CActor::UpdateCL`, `shedule_Update`, `Hit` and `Die` of `src/xrGame/Actor.cpp`.
//!
//! What a step does is asked of the game. Scripts run in many of them and may change all that is kept, so nothing here is
//! borrowed meanwhile, and an error goes through with the whole stack.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_condition::{makes_sound, slowmo, stops_sprint};
use crate::actor_movement::{Movement, Wish};
use crate::player_cameras::View;
use crate::player_input::{option, toggles, LOOKS_AROUND};
use crate::math::random::Shared;
use crate::player_update::Update;
use crate::player_voice::Voice;
use crate::rules::{questions, Game};

questions! {
    /// What is asked of the game: [`crate::player`] answers.
    pub enum Ask {
        // ---- the player ----
        IsAlive,
        /// The game shows what they see
        IsViewed,
        /// They get the keys
        IsControlled,
        /// The level belongs to them
        IsPlayer,
        /// Seen by the camera of the level
        IsFocused,
        Rides,
        Options,

        // ---- a frame ----
        /// There are windows, and none keeps the player from moving
        MayMove,
        IsUseKeyDown,
        UpdateInventory,
        /// The characters within reach learn how large the player is
        TouchCharacters,
        MoveWithRide,
        MoveObject,
        MoveBody,
        PickUp,
        PickUpNearest,
        MoveCamera,
        MoveLegs,
        HasWeapon,
        IsAiming,
        SwayAim,
        ShowHud,
        ShowWeapon,
        /// At a gun that stands, without its sight
        IsAtGun,
        ShowGun,
        ShowNoWeapon,
        TellNews,
        Step,
        BeHeard,
        IsShocked,
        /// It goes on after this
        UpdateShock,
        EndShock,
        MoveHands,
        TellDiscord,
        TellShaders,

        // ---- an update that is planned ----
        /// What is in the hands is taken there, or not
        TakeInHands,
        IsReady,
        ForgetPrompt,
        UpdateObject,
        Control,
        Turn,
        Go,
        AfterGoing,
        Animate,
        FeelAround,
        /// The option that marks grenades
        MarksGrenades,
        FeelGrenades,
        CanLookAround,
        IsLookKeyDown,
        Bob,
        Breathe,
        Show,
        LookAhead,
        Wear,
        UpdateBody,

        // ---- a hit ----
        BeginShock,
        PlayHitSound,
        MarkHitter,
        ShowHit,
        IsGod,
        HitGod,
        /// Tells the scripts, which can change the hit or refuse it
        ScriptLetsHit,
        HitBody,

        // ---- death ----
        GetOut,
        Die,
        FirstSlot,
        LastSlot,
        ActiveSlot,
        HasItemIn,
        IsOutfitIn,
        DropFromHands,
        PutAway,
        EmptyBelt,
        Scream,
        LookFromOutside,
        EndGame,
    }
}

const SPRINT: u32 = 1 << 12;

/// `ALife::EHitType`
mod kind {
    pub const FIRE_WOUND: u32 = 6;
    pub const STRIKE: u32 = 7;
    pub const EXPLOSION: u32 = 8;
    pub const WOUND_2: u32 = 9;
}

/// What hits them
#[derive(Clone, Copy)]
pub struct Hit {
    kind: u32,
    damage: f32,
    /// By something that a poltergeist threw
    thrown: bool,
    /// By the player, and nowhere in particular
    own: bool,
}

impl Hit {
    pub(crate) fn new(kind: u32, damage: f32, thrown: bool, own: bool) -> Self {
        Hit { kind, damage, thrown, own }
    }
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
    // SAFETY of all blocks here: these live as long as the player, and nobody else has them during such a short time.

    fn keep(self, change: impl FnOnce(&mut Update)) {
        change(unsafe { &mut *self.update })
    }

    fn does_all(self, steps: &[Ask]) {
        for &step in steps {
            self.game.act(step, 0);
        }
    }

    fn does_if(self, may: bool, step: Ask) {
        if may {
            self.game.act(step, 0);
        }
    }

    /// The option to go on picking up as long as the key is held
    fn takes_all(self) -> bool {
        self.game.number(Ask::Options) & option::TAKES_ALL != 0
    }

    fn frame(self, dt: f32) {
        let game = self.game;
        if game.is(Ask::IsAlive) && game.is(Ask::IsViewed) {
            if !game.is(Ask::MayMove) || game.is(Ask::Rides) {
                self.keep(|u| u.pick_up(false));
            } else if self.takes_all() && game.is(Ask::IsUseKeyDown) {
                self.keep(|u| u.pick_up(true));
            }
        }
        game.act(Ask::UpdateInventory, 0);
        self.does_if(unsafe { (*self.update).is_among_characters() }, Ask::TouchCharacters);
        self.does_if(game.is(Ask::Rides), Ask::MoveWithRide);
        self.keep(|u| u.get_quieter(dt));
        self.does_all(&[Ask::MoveObject, Ask::MoveBody]);
        self.does_if(game.is(Ask::IsAlive), Ask::PickUp);
        game.act(Ask::PickUpNearest, 0);

        self.keep(|u| u.aim(false));
        let armed = game.is(Ask::HasWeapon);
        self.does_all(&[Ask::MoveCamera, Ask::MoveLegs]);
        self.does_if(game.is(Ask::IsPlayer), Ask::ShowHud);
        if armed {
            if game.is(Ask::IsAiming) {
                game.act(Ask::SwayAim, 0);
                self.keep(|u| u.aim(true));
            }
            self.does_if(game.is(Ask::IsPlayer), Ask::ShowWeapon);
        } else if game.is(Ask::IsAtGun) {
            game.act(Ask::ShowGun, 0);
        } else {
            self.does_if(game.is(Ask::IsPlayer), Ask::ShowNoWeapon);
        }

        game.act(Ask::TellNews, 0);
        self.does_if(game.is(Ask::IsAlive), Ask::Step);
        game.act(Ask::BeHeard, 0);
        if game.is(Ask::IsShocked) {
            let goes_on = game.is(Ask::IsViewed) && game.is(Ask::UpdateShock) && game.is(Ask::IsAlive);
            self.does_if(!goes_on, Ask::EndShock);
        }
        self.does_if(game.is(Ask::IsFocused), Ask::MoveHands);
        if self.takes_all() {
            self.keep(|u| u.pick_up(false));
        }
        self.does_all(&[Ask::TellDiscord, Ask::TellShaders]);
    }

    fn update(self, dt: f32) {
        let game = self.game;
        self.does_if(game.is(Ask::IsFocused), Ask::TakeInHands);
        if game.is(Ask::Rides) || !game.is(Ask::IsReady) {
            return self.does_all(&[Ask::ForgetPrompt, Ask::UpdateObject]);
        }
        if game.is(Ask::IsControlled) {
            self.does_all(&[Ask::Control, Ask::Turn, Ask::Go, Ask::AfterGoing, Ask::Animate, Ask::FeelAround]);
            self.does_if(game.is(Ask::MarksGrenades), Ask::FeelGrenades);
            self.keep(|u| u.draw_back(dt));
            unsafe {
                let looks_around = (*self.view).free_look() != 0;
                (*self.movement).wish(Wish::UpdateOver, 0, &toggles(game.number(Ask::Options)), looks_around);
            }
            if unsafe { (*self.view).free_look() } == LOOKS_AROUND {
                let stays = game.number(Ask::Options) & option::LOOK_AROUND != 0;
                if !(game.is(Ask::CanLookAround) && (stays || game.is(Ask::IsLookKeyDown))) {
                    unsafe { (*self.view).look_around(false) };
                }
            }
        } else {
            unsafe { (*self.movement).stays() };
        }
        // At most a tenth of a second, as with everything above
        game.act(Ask::UpdateObject, 1);
        game.act(Ask::Bob, 0);
        self.does_if(game.is(Ask::IsControlled), Ask::Breathe);
        self.does_all(&[Ask::Show, Ask::LookAhead, Ask::Wear, Ask::UpdateBody]);
    }

    /// Nothing is borrowed of the voice while the game is asked either.
    fn hit(self, hit: Hit, voice: *mut Voice, random: &Shared) {
        let game = self.game;
        let mut sounds = game.is(Ask::IsAlive);
        if unsafe { (*voice).has_hits(hit.kind) } && makes_sound(hit.kind, hit.damage) {
            let plays = unsafe { (*voice).choose_hit(hit.kind, random) };
            if hit.kind == kind::EXPLOSION {
                if game.is(Ask::IsControlled) {
                    game.act(Ask::BeginShock, 0);
                } else {
                    sounds = false;
                }
            }
            self.does_if(sounds && !plays, Ask::PlayHitSound);
        }
        self.keep(|u| u.slow_by_hit(slowmo(hit.kind, hit.damage)));
        self.does_if(hit.kind == kind::FIRE_WOUND && game.is(Ask::IsViewed), Ask::MarkHitter);
        if unsafe { (*self.movement).goes(SPRINT) } && !hit.own && stops_sprint(hit.kind) && game.is(Ask::IsControlled) {
            unsafe { (*self.movement).forget(SPRINT) };
        }
        let marks = matches!(hit.kind, kind::FIRE_WOUND | kind::WOUND_2) || hit.thrown && hit.kind == kind::STRIKE;
        self.does_if(marks && unsafe { (*self.update).shows_hits() }, Ask::ShowHit);
        if game.is(Ask::IsGod) {
            game.act(Ask::HitGod, 0);
        } else if !game.is(Ask::IsAlive) || game.is(Ask::ScriptLetsHit) {
            game.act(Ask::HitBody, 0);
        }
    }

    fn die(self) {
        let game = self.game;
        self.does_all(&[Ask::GetOut, Ask::Die]);
        // Everything but the outfit goes into the bag, and what is in the hands to the ground.
        for slot in game.number(Ask::FirstSlot)..=game.number(Ask::LastSlot) {
            if !game.of(Ask::HasItemIn, slot) {
                continue;
            }
            if slot == game.number(Ask::ActiveSlot) {
                game.act(Ask::DropFromHands, slot);
            } else if !game.of(Ask::IsOutfitIn, slot) {
                game.act(Ask::PutAway, slot);
            }
        }
        self.does_all(&[Ask::EmptyBelt, Ask::Scream, Ask::LookFromOutside, Ask::EndGame]);
        unsafe { (*self.movement).stops() };
        game.act(Ask::EndShock, 0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Moment {
    Frame,
    Update,
    Death,
}

/// `dt`: seconds since the last frame or update
///
/// # Safety
/// The player has the three others.
pub(crate) unsafe fn plays(
    game: Game<Ask>, movement: *mut Movement, view: *mut View, update: *mut Update, moment: Moment, dt: f32,
) {
    let player = Player { game, movement, view, update };
    match moment {
        Moment::Frame => player.frame(dt),
        Moment::Update => player.update(dt),
        Moment::Death => player.die(),
    }
}

/// # Safety
/// As for [`plays`]
pub(crate) unsafe fn is_hit(
    game: Game<Ask>, movement: *mut Movement, view: *mut View, update: *mut Update, hit: Hit, voice: *mut Voice,
    random: &Shared,
) {
    Player { game, movement, view, update }.hit(hit, voice, random)
}
