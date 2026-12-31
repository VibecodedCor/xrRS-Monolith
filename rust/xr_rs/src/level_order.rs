//! A level of the game from its start to its end: which step of the start comes next and what a failed one leaves
//! out, what happens in a frame and in which order, how all objects are taken out of the world, and what ends
//! when the level is left. Port of `net_Start`, `OnFrame`, `net_Update`, `remove_objects` and `net_Stop` of
//! `src/xrGame/Level.cpp`, `Level_start.cpp`, `Level_network.cpp` and `Level_network_start_client.cpp`.
//!
//! What a step does is asked of the game. Scripts run in many of them, so nothing here is borrowed or locked
//! meanwhile, and an exception or a crash goes through with the whole stack, as in the frame of the engine.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::rules::{questions, Game};

questions! {
    /// What the level is asked: `CLevel::Ask` in `src/xrGame/Level_order.cpp`, which has them in the same order.
    pub enum Ask {
        // ---- a frame ----
        BeginSimulation,
        UpdateMarks,
        FeelDenied,
        PlayBullets,
        Receive,
        PlayEvents,
        HasNewObjects,
        MakeNewObjects,
        TellRemovedSpots,
        IsMapParallel,
        /// 1: while the rest of the frame goes on. So it is with the next ones that are asked about
        UpdateMap,
        AreTasksHere,
        UpdateTasks,
        UpdateWorld,
        SetTimeOfDay,
        AreCallsParallel,
        PlayCalls,
        AreSoundsParallel,
        UpdateSounds,
        IsCleaningParallel,
        CleanScripts,
        UpdateAttachments,
        UpdateLights,
        EndSimulation,

        // ---- between client and server ----
        IsConfigured,
        SendStates,
        HasServer,
        UpdateServer,

        // ---- all objects go ----
        /// Are far objects updated in every frame? The answer goes to `SetNear`
        IsNear,
        SetNear,
        ClearServer,
        /// One more frame in which objects take their leave
        CountFrame,
        UpdateObjects,
        DestroyObjects,
        CountObjects,
        TellLeft,
        ClearWorld,
        /// 1: objects go in the order in which they are told to, as scripts expect it
        DestroyInOrder,

        // ---- the end ----
        TellEnd,
        CloseWindows,
        StopTutorials,
        SetNotReady,
        ForgetConfigured,
        EndEngineLevel,
        EndServer,
        ForgetScripts,

        // ---- the start ----
        IsSingle,
        TellOnlySingle,
        MakeServer,
        HasAlife,
        /// Reads the level's name from the options. Is there such a level?
        NameLevel,
        TellNoLevel,
        StartServer,
        TellNoServer,
        MakeClientOptions,
        BeginLoading,
        ShowLoading,
        JoinServer,
        /// The number of the level and one more, 0 if it is not there
        FindLevel,
        LoadLevel,
        MakePhysics,
        LoadTextures,
        AskForData,
        LoadWindows,
        BeginPrecache,
        EndLoading,
        LoadBullets,
        PlayCommandLine,
        TellWindows,
    }
}

/// `CLevel::OnFrame`
pub(crate) fn frame(game: Game<Ask>) {
    let side = |is_parallel, what| game.act(what, game.number(is_parallel));
    game.act(Ask::BeginSimulation, 0);
    game.act(Ask::UpdateMarks, 0);
    game.act(Ask::FeelDenied, 0);
    game.act(Ask::SetNear, 0);
    game.act(Ask::PlayBullets, 0);
    game.act(Ask::Receive, 0);
    game.act(Ask::PlayEvents, 0);
    if game.is(Ask::HasNewObjects) {
        game.act(Ask::MakeNewObjects, 0);
    }
    // The map can be updated on the other thread, so scripts hear here of the spots that it removed.
    game.act(Ask::TellRemovedSpots, 0);
    side(Ask::IsMapParallel, Ask::UpdateMap);
    if game.is(Ask::AreTasksHere) {
        game.act(Ask::UpdateTasks, 0);
    }
    game.act(Ask::UpdateWorld, 0);
    game.act(Ask::SetTimeOfDay, 0);
    if !game.is(Ask::AreCallsParallel) {
        game.act(Ask::PlayCalls, 0);
    }
    side(Ask::AreSoundsParallel, Ask::UpdateSounds);
    side(Ask::IsCleaningParallel, Ask::CleanScripts);
    game.act(Ask::UpdateAttachments, 0);
    game.act(Ask::UpdateLights, 0);
    game.act(Ask::EndSimulation, 0);
}

/// `CLevel::net_Update`: what the objects have to say goes to the server, and then the server has its turn.
pub(crate) fn exchange(game: Game<Ask>) {
    if game.is(Ask::IsConfigured) {
        game.act(Ask::SendStates, 0);
    }
    if game.is(Ask::HasServer) {
        game.act(Ask::UpdateServer, 0);
    }
}

/// So often the server is asked to clear itself, if objects stay
const TRIES: u32 = 5;
/// So many turns the objects have each time to hear of it, and those that they carry
const TURNS: u32 = 20;

/// `CLevel::remove_objects`
pub(crate) fn remove_objects(game: Game<Ask>) {
    let was_near = game.number(Ask::IsNear);
    game.act(Ask::DestroyInOrder, game.is(Ask::HasServer) as _);
    for _ in 0..TRIES {
        // Without a server the start went wrong before any object came.
        if game.is(Ask::HasServer) {
            game.act(Ask::ClearServer, 0);
        }
        for _ in 0..TURNS {
            game.act(Ask::CountFrame, 0);
            game.act(Ask::SetNear, 1);
            game.act(Ask::Receive, 0);
            game.act(Ask::PlayEvents, 0);
            game.act(Ask::UpdateObjects, 0);
            game.act(Ask::DestroyObjects, 0);
        }
        let left = game.number(Ask::CountObjects);
        if left == 0 {
            break;
        }
        game.act(Ask::TellLeft, left);
    }
    game.act(Ask::DestroyInOrder, 0);
    game.act(Ask::ClearWorld, 0);
    game.act(Ask::SetNear, was_near);
}

/// `CLevel::net_Stop`
pub(crate) fn stop(game: Game<Ask>) {
    game.act(Ask::TellEnd, 0);
    game.act(Ask::CloseWindows, 0);
    game.act(Ask::StopTutorials, 0);
    game.act(Ask::SetNotReady, 0);
    remove_objects(game);
    // Messages that objects take their leave with still need it.
    game.act(Ask::ForgetConfigured, 0);
    game.act(Ask::EndEngineLevel, 0);
    if game.is(Ask::HasServer) {
        game.act(Ask::EndServer, 0);
    }
    game.act(Ask::ForgetScripts, 0);
}

/// The steps of the start. The loading screen is drawn after each. `CLevel::start_step` has their names.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Server,
    ServerBegins,
    Options,
    Client,
    Join,
    Level,
    Physics,
    Textures,
    Interface,
    Ready,
    Bullets,
    Done,
}

/// How far the start is
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start {
    pub step: Step,
    /// Nothing went wrong so far
    pub is_good: bool,
    pub is_connected: bool,
    /// The server was asked for its objects
    pub has_asked: bool,
}

impl Start {
    pub(crate) const NEW: Start = Start { step: Step::Server, is_good: true, is_connected: false, has_asked: false };

    pub(crate) fn is_done(self) -> bool {
        self.step == Step::Done
    }
}

/// One step of the start. Returns how far it is then. A step that has to wait comes again.
pub(crate) fn start(game: Game<Ask>, mut now: Start) -> Start {
    match now.step {
        Step::Server => {
            now.is_good = game.is(Ask::IsSingle);
            if !now.is_good {
                game.act(Ask::TellOnlySingle, 0);
            } else {
                game.act(Ask::MakeServer, 0);
                if !game.is(Ask::HasAlife) && !game.is(Ask::NameLevel) {
                    game.act(Ask::TellNoLevel, 0);
                    now.is_good = false;
                }
            }
            now.step = Step::ServerBegins;
        }
        Step::ServerBegins => {
            if now.is_good && !game.is(Ask::StartServer) {
                now.is_good = false;
                game.act(Ask::TellNoServer, 0);
            }
            now.step = Step::Options;
        }
        Step::Options => {
            if now.is_good {
                game.act(Ask::MakeClientOptions, 0);
            }
            now.step = if now.is_good { Step::Client } else { Step::Ready };
        }
        Step::Client => {
            game.act(Ask::BeginLoading, 0);
            game.act(Ask::ShowLoading, 0);
            now.step = Step::Join;
        }
        Step::Join => {
            now.is_connected = game.is(Ask::JoinServer);
            now.step = Step::Level;
        }
        Step::Level => {
            if now.is_connected {
                match game.number(Ask::FindLevel) {
                    0 => now.is_connected = false,
                    number => game.act(Ask::LoadLevel, number - 1),
                }
            }
            now.step = Step::Physics;
        }
        Step::Physics => {
            if now.is_connected {
                game.act(Ask::ShowLoading, 0);
                game.act(Ask::MakePhysics, 0);
            }
            now.step = Step::Textures;
        }
        Step::Textures => {
            if now.is_connected {
                game.act(Ask::ShowLoading, 0);
                game.act(Ask::LoadTextures, 0);
            }
            now.has_asked = false;
            now.step = Step::Interface;
        }
        Step::Interface => {
            if now.is_connected {
                if !now.has_asked {
                    game.act(Ask::AskForData, 0);
                    now.has_asked = true;
                }
                if !game.is(Ask::IsConfigured) {
                    game.act(Ask::Receive, 0);
                    game.act(Ask::UpdateServer, 0);
                    if !game.is(Ask::IsConfigured) {
                        return now;
                    }
                }
                game.act(Ask::LoadWindows, 0);
                game.act(Ask::ShowLoading, 0);
                game.act(Ask::BeginPrecache, 0);
            }
            now.is_good = now.is_connected;
            game.act(Ask::EndLoading, 0);
            now.step = Step::Ready;
        }
        Step::Ready => {
            if now.is_good {
            }
            now.step = Step::Bullets;
        }
        Step::Bullets => {
            game.act(Ask::LoadBullets, 0);
            game.act(Ask::EndLoading, 0);
            if now.is_good {
                game.act(Ask::PlayCommandLine, 0);
                game.act(Ask::TellWindows, 0);
            }
            now.step = Step::Done;
        }
        Step::Done => {}
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What was done, by a level that answers these questions with yes
    fn play(yes: &[Ask], rule: impl Fn(Game<Ask>)) -> Vec<(Ask, u32)> {
        let done = RefCell::new(Vec::new());
        let answer = |what, a, _| {
            done.borrow_mut().push((what, a));
            yes.contains(&what) as u32
        };
        rule(Game(&answer));
        done.into_inner()
    }

    fn count(done: &[(Ask, u32)], what: Ask) -> usize {
        done.iter().filter(|d| d.0 == what).count()
    }

    fn whole(yes: &[Ask]) -> Start {
        let answer = |what, _, _| yes.contains(&what) as u32;
        let end = (0..50).fold(Start::NEW, |now, _| start(Game(&answer), now));
        assert!(end.is_done());
        end
    }

    fn whole_start(yes: &[Ask]) -> Vec<(Ask, u32)> {
        play(yes, |game| {
            let mut now = Start::NEW;
            for _ in 0..50 {
                now = start(game, now);
            }
        })
    }

    #[test]
    fn what_goes_on_at_the_same_time_is_told_so() {
        let done = play(&[Ask::IsMapParallel, Ask::AreCallsParallel], frame);
        assert!(done.contains(&(Ask::UpdateMap, 1)) && done.contains(&(Ask::UpdateSounds, 0)));
        assert_eq!(count(&done, Ask::PlayCalls), 0);
    }

    #[test]
    fn objects_that_stay_are_asked_five_times() {
        assert_eq!(count(&play(&[Ask::CountObjects, Ask::HasServer], remove_objects), Ask::ClearServer), 5);
        let done = play(&[Ask::HasServer, Ask::IsNear], remove_objects);
        assert_eq!((count(&done, Ask::ClearServer), count(&done, Ask::UpdateObjects)), (1, 20));
        assert_eq!(done.last(), Some(&(Ask::SetNear, 1)));
    }

    #[test]
    fn a_good_start() {
        let done = whole_start(&[Ask::IsSingle, Ask::HasAlife, Ask::StartServer, Ask::JoinServer, Ask::FindLevel, Ask::IsConfigured]);
        for what in [Ask::LoadLevel, Ask::AskForData, Ask::LoadWindows, Ask::TellWindows] {
            assert_eq!(count(&done, what), 1, "{what:?}");
        }
        assert_eq!(count(&done, Ask::PlayCommandLine), 1);
    }

    #[test]
    fn a_failed_start_ends_the_level_once() {
        for yes in [&[][..], &[Ask::IsSingle], &[Ask::IsSingle, Ask::HasAlife], &[Ask::IsSingle, Ask::HasAlife, Ask::StartServer, Ask::JoinServer]] {
            let done = whole_start(yes);
            assert_eq!(done.last().unwrap().0, Ask::EndLoading, "{yes:?}");
            assert_eq!(count(&done, Ask::LoadLevel), 0);
            assert!(!whole(yes).is_good);
        }
    }
}
