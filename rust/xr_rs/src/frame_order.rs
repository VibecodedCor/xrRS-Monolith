//! In which order the main thread goes through a frame. Port of `CRenderDevice::on_idle`.
//!
//! The steps themselves are calls into the engine and the game. A step may answer a question, which decides what
//! follows. After some steps comes a [`Job`]: a task that is started beside the frame, a list of callbacks whose
//! objects are called, or the wait for all tasks. Rust does those itself.
//!
//! Whatever is thrown goes through here as it is, see `frame_calls.rs`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::callback_lists::{self, CallbackList};
use crate::engine_cpp::tell_one;
use crate::frame_calls::{self, Work};
use core::ptr::null_mut;

/// What each does is in `engine_device/frame.rs`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Is the device ready?
    NewFrame,
    NotReady,
    /// Is something to be loaded?
    Count,
    Loading,
    DeferredModels,
    BeforeRender,
    /// Clocks, then everything that the callbacks of a frame do
    World,
    /// Is there a game?
    WorldDone,
    Particles,
    /// From here on tasks run beside the main thread
    StartPreRender,
    Matrices,
    /// Bones beside the frame?
    StartParallelRender,
    StartBones,
    Bones,
    Latency,
    StartGame,
    /// Has a frame a shortest length?
    AllStarted,
    Limiter,
    /// Is the window in front?
    OpenPicture,
    /// Can the device draw?
    BeginPicture,
    Draw,
    /// Are numbers to be shown?
    Drawn,
    ShowNumbers,
    EndPicture,
    ClosePicture,
    Wait,
    /// Is the window in front?
    AfterWait,
    Rest,
}
use Step::*;

#[cfg(test)]
const ALL: [Step; 28] = [
    NewFrame,
    NotReady,
    Count,
    Loading,
    DeferredModels,
    BeforeRender,
    World,
    WorldDone,
    Particles,
    StartPreRender,
    Matrices,
    StartParallelRender,
    StartBones,
    Bones,
    Latency,
    StartGame,
    AllStarted,
    Limiter,
    OpenPicture,
    BeginPicture,
    Draw,
    Drawn,
    ShowNumbers,
    EndPicture,
    ClosePicture,
    Wait,
    AfterWait,
    Rest,
];

/// What follows `last`, which answered `yes` or no. None: the frame is over.
pub fn next(last: Option<Step>, yes: bool) -> Option<Step> {
    let Some(last) = last else { return Some(NewFrame) };
    Some(match last {
        NewFrame if yes => Count,
        NewFrame => NotReady,
        Count if yes => Loading,
        Count => DeferredModels,
        DeferredModels => BeforeRender,
        BeforeRender => World,
        World => WorldDone,
        WorldDone if yes => Particles,
        WorldDone | Particles => StartPreRender,
        StartPreRender => Matrices,
        Matrices => StartParallelRender,
        StartParallelRender if yes => StartBones,
        StartParallelRender => Bones,
        StartBones | Bones => Latency,
        Latency => StartGame,
        StartGame => AllStarted,
        AllStarted if yes => Limiter,
        AllStarted | Limiter => OpenPicture,
        OpenPicture if yes => BeginPicture,
        BeginPicture if yes => Draw,
        Draw => Drawn,
        Drawn if yes => ShowNumbers,
        Drawn | ShowNumbers => EndPicture,
        OpenPicture | BeginPicture | EndPicture => ClosePicture,
        ClosePicture => Wait,
        Wait => AfterWait,
        AfterWait if !yes => Rest,
        NotReady | Loading | AfterWait | Rest => return None,
    })
}

/// What comes after a step
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    /// These four are tasks, and places in [`Calls::tasks`]
    PreRender,
    ParallelRender,
    Bones,
    Game,
    /// The task of the bones, but on the main thread
    BonesHere,
    /// These two are lists of callbacks
    CallFrame,
    CallRender,
    WaitForAll,
}

pub fn job_after(step: Step) -> Option<Job> {
    Some(match step {
        World => Job::CallFrame,
        StartPreRender => Job::PreRender,
        StartParallelRender => Job::ParallelRender,
        StartBones => Job::Bones,
        Bones => Job::BonesHere,
        StartGame => Job::Game,
        Draw => Job::CallRender,
        Wait => Job::WaitForAll,
        _ => return None,
    })
}

/// Goes through one frame. A step can start another frame inside this one, as a loading screen does.
///
/// # Safety
/// `take` does a step and answers its question. `list` has the list of `CallFrame` or `CallRender`.
pub(crate) unsafe fn go(take: &mut dyn FnMut(Step) -> bool, list: &dyn Fn(Job) -> *mut CallbackList, tasks: &[Work; 4]) {
    let (mut last, mut yes) = (None, false);
    while let Some(step) = next(last, yes) {
        yes = take(step);
        last = Some(step);
        match job_after(step) {
            Some(task @ (Job::PreRender | Job::ParallelRender | Job::Bones | Job::Game)) => frame_calls::start_work(tasks[task as usize], null_mut()),
            Some(Job::BonesHere) => tasks[Job::Bones as usize](null_mut()),
            Some(job @ (Job::CallFrame | Job::CallRender)) => {
                callback_lists::xr_rs_callbacks_call_all(list(job), tell_one);
            }
            Some(Job::WaitForAll) => frame_calls::wait(),
            None => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_ends_and_waits_for_its_tasks() {
        assert!(ALL.iter().enumerate().all(|(i, &step)| step as usize == i));
        let mut seen = [false; ALL.len()];
        for answers in 0..1u32 << 13 {
            let (mut steps, mut last, mut answers) = (Vec::new(), None, answers);
            loop {
                let asks = matches!(last, Some(NewFrame | Count | WorldDone | StartParallelRender | AllStarted | OpenPicture | BeginPicture | Drawn | AfterWait));
                last = next(last, asks && answers & 1 != 0);
                answers >>= asks as u32;
                let Some(step) = last else { break };
                seen[step as usize] = true;
                steps.push(step);
            }
            assert!(steps.windows(2).all(|w| (w[0] as i32) < w[1] as i32)); // each at most once
            let jobs: Vec<_> = steps.iter().filter_map(|&s| job_after(s)).collect();
            if let Some(first) = jobs.first() {
                assert_eq!(*first, Job::CallFrame);
                assert_eq!(jobs.last(), Some(&Job::WaitForAll));
                assert!([Job::PreRender, Job::ParallelRender, Job::Game].iter().all(|j| jobs.contains(j)));
                assert_ne!(jobs.contains(&Job::Bones), jobs.contains(&Job::BonesHere));
            }
            assert_eq!(steps.contains(&BeginPicture) && steps.contains(&Draw), steps.contains(&EndPicture));
        }
        assert!(seen.iter().all(|&s| s));
    }
}
