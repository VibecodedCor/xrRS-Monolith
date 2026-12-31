//! What people, mutants and rats do in a frame, in an update that is planned and when they die: which step comes when, and
//! which are left out. Port of `UpdateCL`, `shedule_Update`, `Think`, `Exec_Visibility` and `Die` of `CCustomMonster`,
//! `CAI_Stalker`, `CBaseMonster` and `CAI_Rat`.
//!
//! What a step does is asked of the game. Scripts run in many of them and may change all that is kept, so nothing here is
//! borrowed meanwhile, and an error goes through with the whole stack.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::{Matrix, Vec3};
use crate::rules::living::{Found, Moment, Moments, Present, Sort};
use crate::rules::sight::Turn;
use crate::rules::voices::is_running_in_danger;
use crate::rules::{questions, AskFn, Game};
use core::ffi::c_void;

questions! {
    /// What the game is asked: `XrRsNpcStep` in `src/xrGame/xr_rs_npc_order.h`, which has them in the same order. Fractions are the
    /// bits of an `f32`.
    pub enum Ask {
        // ---- everybody ----
        IsAlive,
        Health,
        /// What the server says, in ms
        ServerTime,
        Animate,
        UpdateBody,
        /// Makes the noise of steps
        Step,
        /// (seconds) Turns the head and the body
        Look,

        // ---- a frame ----
        UpdateObject,
        PlaySounds,
        /// An animation may move everybody
        MoveByAnimation,
        IsMovedByAnimation,
        /// Along the path
        Go,
        IsAnimatedByScript,
        TurnEyes,

        // ---- an update that is planned ----
        TellSoundsEnd,
        /// What may be there to be seen
        LookAround,
        /// What of that nothing hides
        SeeThings,
        /// (seconds)
        Remember,
        /// (ms)
        UpdateEntity,
        /// (1: begins, 0: ends) Measures how long that takes.
        MeasureThinking,
        IsLedByScript,
        /// Does what the script wants
        ObeyScript,
        /// Not in this frame
        HasSpawned,
        Think,
        /// (ms) In an update that is planned
        MoveBody,

        // ---- death ----
        Die,
        /// Nobody is seen by the dead
        SeeNobody,
        Scream,

        // ---- a person ----
        HasThingsToDo,
        /// (1: the error is somebody else's) Uses what is in the hands. No: there was an error
        UseHands,
        EmptyHands,
        Speed,
        Gait,
        Mood,
        Posture,
        Pant,
        /// (1: the error is somebody else's) No: there was an error
        ChooseSight,
        LookAhead,
        /// The view goes back after a shot
        Recoil,
        EndAnimations,
        /// May the head turn to the player?
        AskAboutPlayer,
        UpdateSquad,
        LearnFromFriends,
        NotePlayer,
        FeelAround,
        /// (ms) What he has, sells and says
        UpdateOwner,
        /// (ms since the last time)
        Plan,
        /// (ms since the last time)
        ChoosePath,
        Stop,
        /// (his killer)
        TellFriends,
        ScreamsWhenDead,
        MayHoldTrigger,
        HasStrapped,
        /// (below this) A number out of the engine's random ones
        Random,
        HoldTrigger,
        LeaveVehicle,
        CloseSlots,
        HasWeapon,
        ThingCount,
        /// (thing) For the weapon in his hands
        IsAmmo,
        DestroyThing,

        // ---- a mutant ----
        CheckCorpse,
        WatchEnemy,
        KeepApart,
        UpdateControls,
        ShowEyes,
        UpdatePowers,
        PlanControls,
        /// (ms)
        ChangeMorale,
        FeelAnomalies,
        EndState,
        EndPowers,
        LeaveSquad,

        // ---- a rat ----
        IsBody,
        MakeBody,
        /// Is it something to be carried?
        IsThing,
        LieAbout,
        FrameSeconds,
        MoveRat,
        LeadSquad,
        FindLeader,
        /// (seconds)
        Bite,
        BecomeThing,
        LeaveGroup,
    }
}

/// `NET_Latency`
const LATENCY: u32 = 50;
/// Who has not been updated for so many seconds does not think.
const TOO_LONG: f32 = 3.0;

/// `XrRsNpcBody`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Body {
    pub(crate) present: *const Present,
    pub(crate) moments: *mut Moments,
    pub(crate) form: *mut Matrix,
    pub(crate) body: *const Turn,
    /// What the server hears of: the head of a person, the body of everybody else
    pub(crate) seen: *const Turn,
    pub(crate) sort: Sort,
    pub(crate) now: u32,
}

#[derive(Clone, Copy)]
struct Npc<'a> {
    game: Game<'a, Ask>,
    own: Body,
}

impl Npc<'_> {
    // SAFETY of all blocks here: these live as long as the NPC, and nobody else has them during such a short time.

    fn present(&self) -> &Present {
        unsafe { &*self.own.present }
    }

    fn place(self) -> Vec3 {
        unsafe { (*self.own.form).c }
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

    fn is_alive(self) -> bool {
        self.game.is(Ask::IsAlive)
    }

    // ---- a frame ----

    fn frame(self) {
        match self.own.sort {
            Sort::Person => self.frame_of_person(),
            Sort::Mutant => self.frame_of_mutant(),
            Sort::Other => self.frame_of_rat(),
        }
    }

    fn frame_of_all(self) {
        let game = self.game;
        self.present().is_drawn(self.own.now);
        self.does_all(&[Ask::UpdateObject, Ask::PlaySounds]);
        if unsafe { (*self.own.moments).0.is_empty() } {
            return game.act(Ask::MoveByAnimation, 0);
        }
        self.present().now.set(self.own.now);
        let time = game.number(Ask::ServerTime).wrapping_sub(LATENCY);
        let stands = &self.present().stands;
        let mut moment = stands.get();
        // Of the last one, there is only an extrapolation. Between two, only how it is turned is that of then.
        if unsafe { (*self.own.moments).find(time, &mut moment) } == Found::Between {
            moment.place = self.place();
        }
        stands.set(moment);
        if self.is_alive() {
            self.goes();
        }
        if self.is_alive() && !game.is(Ask::IsMovedByAnimation) {
            let form = self.own.form;
            self.present().stand(unsafe { &mut *form });
        }
        game.act(Ask::MoveByAnimation, 0);
    }

    fn goes(self) {
        let game = self.game;
        if self.own.sort == Sort::Other {
            // It moves at once, and is then put where it was, to be moved with everybody else.
            let before = unsafe { *self.own.form };
            self.present().thinks_for.set(game.float(Ask::FrameSeconds));
            game.act(Ask::MoveRat, 0);
            let form = unsafe { *self.own.form };
            let (yaw, _) = self.present().faces(&form);
            let stands = &self.present().stands;
            stands.set(Moment { yaw, place: form.c, ..stands.get() });
            unsafe { *self.own.form = before };
        } else {
            game.act(Ask::Go, 0);
        }
        self.does_if(!game.is(Ask::IsAnimatedByScript), Ask::Animate);
        self.does_if(self.own.sort != Sort::Other, Ask::TurnEyes);
    }

    fn uses_hands(self) {
        if self.is_alive() && !self.game.of(Ask::UseHands, 0) {
            self.game.act(Ask::EmptyHands, 0);
            self.game.act(Ask::UseHands, 1);
        }
    }

    fn frame_of_person(self) {
        let game = self.game;
        if self.is_alive() {
            if game.is(Ask::HasThingsToDo) {
                self.uses_hands();
            }
            let pants = is_running_in_danger(
                game.float(Ask::Speed),
                game.number(Ask::Gait),
                game.number(Ask::Mood),
                game.number(Ask::Posture),
            );
            self.does_if(pants, Ask::Pant);
        }
        self.frame_of_all();
        game.act(Ask::UpdateBody, 0);
        if self.is_alive() {
            if !game.of(Ask::ChooseSight, 0) {
                game.act(Ask::LookAhead, 0);
                game.act(Ask::ChooseSight, 1);
            }
            game.act(Ask::Look, (self.present().since_drawn.get() as f32 / 1000.0).to_bits());
            self.does_all(&[Ask::Step, Ask::Recoil]);
        }
    }

    fn frame_of_mutant(self) {
        self.game.act(Ask::CheckCorpse, 0);
        self.frame_of_all();
        if self.is_alive() {
            self.does_all(&[Ask::WatchEnemy, Ask::Step, Ask::KeepApart]);
        }
        self.does_all(&[Ask::UpdateControls, Ask::UpdateBody]);
    }

    fn frame_of_rat(self) {
        let game = self.game;
        if !game.is(Ask::IsBody) && !self.is_alive() {
            game.act(Ask::MakeBody, 0);
        }
        if game.is(Ask::IsThing) {
            return game.act(Ask::LieAbout, 0);
        }
        self.frame_of_all();
        game.act(Ask::Look, game.number(Ask::FrameSeconds));
        game.act(Ask::LeadSquad, 0);
    }

    // ---- an update that is planned ----

    fn update(self, ms: u32) {
        match self.own.sort {
            Sort::Person => self.update_of_person(ms),
            Sort::Mutant => {
                self.update_of_all(ms);
                self.does_all(&[Ask::ShowEyes, Ask::UpdatePowers, Ask::PlanControls]);
                self.game.act(Ask::ChangeMorale, ms);
                self.game.act(Ask::FeelAnomalies, 0);
                self.game.act(Ask::MoveBody, ms);
            }
            Sort::Other => {
                self.game.act(Ask::FindLeader, 0);
                self.update_of_all(ms);
            }
        }
    }

    fn forgets_moments(self) {
        let before = self.game.number(Ask::ServerTime).wrapping_sub(LATENCY);
        unsafe { (*self.own.moments).forget(before) };
    }

    /// `Exec_Visibility`: looks and thinks about it in turns.
    fn sees(self) {
        if !self.is_alive() {
            return;
        }
        let stage = &self.present().eye_stage;
        self.game.act(if stage.get() % 2 == 0 { Ask::LookAround } else { Ask::SeeThings }, 0);
        stage.set(stage.get().wrapping_add(1));
    }

    /// How it is now, for the server
    fn notes_moment(self, place: Vec3) {
        let time = self.game.number(Ask::ServerTime);
        let health = self.game.float(Ask::Health);
        unsafe {
            let model_yaw = (*self.own.body).current.yaw;
            let seen = (*self.own.seen).current;
            let moment = Moment { time, model_yaw, yaw: seen.yaw, pitch: seen.pitch, roll: seen.roll, place, health };
            (*self.own.moments).0.push_back(moment);
        }
    }

    fn update_of_all(self, ms: u32) {
        let (game, dt) = (self.game, ms as f32 / 1000.0);
        self.forgets_moments();
        game.act(Ask::TellSoundsEnd, 0);
        if self.is_alive() {
            self.sees();
            game.act(Ask::Remember, dt.to_bits());
        }
        game.act(Ask::UpdateEntity, ms);
        if dt > TOO_LONG {
            return;
        }
        self.present().now.set(self.own.now);
        self.present().thinks_for.set(dt);
        game.act(Ask::MeasureThinking, 1);
        if game.is(Ask::IsLedByScript) {
            game.act(Ask::ObeyScript, 0);
        } else if game.is(Ask::HasSpawned) {
            game.act(Ask::Think, 0);
        }
        self.present().thought_at.set(self.own.now);
        game.act(Ask::MeasureThinking, 0);
        if self.own.sort == Sort::Other && game.float(Ask::Health) > 0.0 {
            game.act(Ask::Bite, dt.to_bits());
        }
        self.notes_moment(self.place());
    }

    fn update_of_person(self, ms: u32) {
        let (game, dt) = (self.game, ms as f32 / 1000.0);
        if !game.is(Ask::HasThingsToDo) {
            self.uses_hands();
        }
        self.forgets_moments();
        let place = self.place();
        game.act(Ask::TellSoundsEnd, 0);
        if self.is_alive() {
            self.does_all(&[Ask::EndAnimations, Ask::AskAboutPlayer, Ask::UpdateSquad]);
            self.sees();
            game.act(Ask::LearnFromFriends, 0);
            game.act(Ask::Remember, dt.to_bits());
            game.act(Ask::NotePlayer, 0);
        }
        game.act(Ask::UpdateEntity, ms);

        self.present().thinks_for.set(dt);
        game.act(Ask::MeasureThinking, 1);
        if game.is(Ask::IsLedByScript) {
            game.act(Ask::ObeyScript, 0);
        } else {
            let passed = self.own.now.wrapping_sub(self.present().thought_at.get());
            game.act(Ask::Plan, passed);
            if self.is_alive() {
                game.act(Ask::ChoosePath, passed);
            }
        }
        self.present().thought_at.set(self.own.now);
        game.act(Ask::MeasureThinking, 0);
        self.does_if(game.float(Ask::Health) > 0.0, Ask::FeelAround);
        self.notes_moment(place);
        game.act(Ask::UpdateOwner, ms);
        game.act(Ask::MoveBody, ms);
    }

    // ---- death ----

    fn dies(self) {
        const DEATH: [Ask; 2] = [Ask::Die, Ask::SeeNobody];
        match self.own.sort {
            Sort::Person => self.person_dies(&DEATH),
            Sort::Mutant => {
                self.does_all(&[Ask::EndState, Ask::EndPowers]);
                self.does_all(&DEATH);
                self.does_all(&[Ask::Scream, Ask::LeaveSquad]);
            }
            Sort::Other => {
                self.does_all(&DEATH);
                self.does_all(&[Ask::BecomeThing, Ask::Animate, Ask::Scream, Ask::LeaveGroup]);
            }
        }
    }

    fn person_dies(self, death: &[Ask]) {
        let game = self.game;
        self.does_all(&[Ask::Stop, Ask::TellFriends, Ask::Animate]);
        self.does_if(game.is(Ask::ScreamsWhenDead), Ask::Scream);
        // One of two goes on shooting.
        let holds = game.is(Ask::MayHoldTrigger) && !game.is(Ask::HasStrapped) && game.number_of(Ask::Random, 2) == 0;
        game.act(Ask::HoldTrigger, holds.into());
        self.does_all(death);
        self.does_all(&[Ask::LeaveVehicle, Ask::CloseSlots]);
        // Nobody finds ammo for the weapon that he had in his hands.
        if game.is(Ask::HasWeapon) {
            for thing in 0..game.number(Ask::ThingCount) {
                if game.of(Ask::IsAmmo, thing) {
                    game.act(Ask::DestroyThing, thing);
                }
            }
        }
    }
}

/// `XrRsNpcMoment`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Occasion {
    Frame,
    Update,
    Death,
}

/// `ms`: since the last update that was planned
///
/// # Safety
/// `ask` answers for `game`, and the NPC has all that `body` says.
pub(crate) unsafe fn order(game: *mut c_void, ask: AskFn, body: &Body, occasion: Occasion, ms: u32) {
    let npc = Npc { game: unsafe { Game::of_host(game, ask) }, own: *body };
    match occasion {
        Occasion::Frame => npc.frame(),
        Occasion::Update => npc.update(ms),
        Occasion::Death => npc.dies(),
    }
}
