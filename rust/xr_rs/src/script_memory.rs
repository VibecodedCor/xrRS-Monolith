//! When the memory of the scripts is cleaned up beside the drawing (`XRay::Engine::GameThread` of the C++).
//!
//! The engine began a new round through all of the memory as soon as the last one was done, however little there was
//! to clean. Here a round begins when the scripts use [`GROWTH`] more than the last one left them. Each step is small,
//! because the frame has to wait for the one that is running when the drawing ends. And while a round is under way, the
//! scripts would do a step of their own for each KB they take; they are kept from it as long as the round keeps up.
//!
//! The memory stays limited: beyond [`BEHIND`] everything is as it was, with the scripts' own steps.

use core::ffi::{c_int, c_void};

/// In KB. More would make the rounds rarer, but the one part of a round that cannot be split takes longer the more
/// there is to clean.
const GROWTH: c_int = 4 << 10;
/// How far above the start of a round, in KB, the cleanup does without the scripts' own steps
const BEHIND: c_int = 8 << 10;
/// While resting the scripts do steps of their own only from here, in percent of what the last round left
const RESTING: c_int = 150;
/// KB of one step
const STEP: c_int = 2;

/// `XrRsScriptMemoryCalls`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Calls {
    pub(crate) vm: *mut c_void,
    pub(crate) used: unsafe extern "C-unwind" fn(*mut c_void) -> c_int,
    pub(crate) step: unsafe extern "C-unwind" fn(*mut c_void, c_int) -> c_int,
    pub(crate) leave_alone: unsafe extern "C-unwind" fn(*mut c_void, c_int),
    pub(crate) drawing: unsafe extern "C-unwind" fn(*mut c_void) -> c_int,
    pub(crate) step_kb: c_int,
    pub(crate) steps: c_int,
}

/// For the tests
#[derive(Default)]
#[cfg_attr(not(test), allow(dead_code))]
struct Counts {
    frames: u64,
    resting: u64,
    rounds: u64,
    behind: u64,
    /// KB the scripts took from one frame to the next while resting, and in how many frames
    made: i64,
    made_frames: u64,
    most: c_int,
}

#[derive(Default)]
pub struct Rounds {
    vm: usize,
    /// While resting: the least in use since the last round
    left: Option<c_int>,
    began_at: c_int,
    /// In use when the last frame was done, if resting then
    last: Option<c_int>,
    counts: Counts,
}

impl Rounds {
    /// Returns how many steps were done.
    ///
    /// # Safety
    /// The calls must be good for `vm`, and nothing else may use it meanwhile.
    pub(crate) unsafe fn frame(&mut self, calls: &Calls) -> c_int {
        if self.vm != calls.vm.addr() {
            // The scripts were started anew
            *self = Self { vm: calls.vm.addr(), began_at: (calls.used)(calls.vm), counts: core::mem::take(&mut self.counts), ..Self::default() };
        }
        let used = (calls.used)(calls.vm);
        self.counts.frames += 1;
        self.counts.most = self.counts.most.max(used);
        if let Some(last) = self.last.replace(used) {
            self.counts.made += i64::from(used - last).max(0);
            self.counts.made_frames += 1;
        }
        if let Some(left) = self.left {
            let left = left.min(used);
            self.left = Some(left);
            if used < left + GROWTH {
                self.counts.resting += 1;
                return 0;
            }
            self.left = None;
            self.began_at = used;
        }
        self.last = None;

        let limit = self.began_at + BEHIND;
        let behind = used >= limit;
        self.counts.behind += u64::from(behind);
        // At least what the engine did in a frame without any drawing, if the round does not keep up
        let least = if behind { calls.step_kb } else { STEP };
        let most = calls.step_kb.saturating_mul(calls.steps);
        let (mut done, mut steps) = (0, 0);
        loop {
            steps += 1;
            done += STEP;
            if (calls.step)(calls.vm, STEP) == 1 {
                self.counts.rounds += 1;
                self.left = Some((calls.used)(calls.vm));
                (calls.leave_alone)(calls.vm, RESTING);
                return steps;
            }
            if done >= least && (done >= most || (calls.drawing)(calls.vm) == 0) {
                break;
            }
        }
        let used = (calls.used)(calls.vm).max(1);
        let percent = i64::from(limit) * 100 / i64::from(used);
        if percent > 100 {
            (calls.leave_alone)(calls.vm, percent.min(200) as c_int);
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scripts whose rounds take `work` steps, and what they were told
    struct Vm {
        used: c_int,
        dead: c_int,
        work: c_int,
        at: c_int,
        draws: c_int,
        alone_until: c_int,
    }

    unsafe fn vm<'a>(vm: *mut c_void) -> &'a mut Vm {
        &mut *vm.cast::<Vm>()
    }
    unsafe extern "C-unwind" fn used(p: *mut c_void) -> c_int {
        vm(p).used
    }
    unsafe extern "C-unwind" fn step(p: *mut c_void, kb: c_int) -> c_int {
        let vm = vm(p);
        assert_eq!(kb, STEP);
        vm.at += 1;
        if vm.at < vm.work {
            return 0;
        }
        vm.at = 0;
        vm.used -= vm.dead;
        vm.dead = 0;
        1
    }
    unsafe extern "C-unwind" fn leave_alone(p: *mut c_void, percent: c_int) {
        assert!((101..=200).contains(&percent));
        vm(p).alone_until = vm(p).used / 100 * percent;
    }
    unsafe extern "C-unwind" fn drawing(p: *mut c_void) -> c_int {
        vm(p).draws -= 1;
        (vm(p).draws > 0).into()
    }

    /// `frames` in which the scripts leave `made` KB and the drawing leaves time for `room` steps
    fn play(rounds: &mut Rounds, vm: &mut Vm, frames: usize, made: c_int, room: c_int) -> Vec<c_int> {
        let p: *mut Vm = vm;
        let calls = Calls { vm: p.cast(), used, step, leave_alone, drawing, step_kb: 75, steps: 25 };
        (0..frames)
            .map(|_| unsafe {
                (*p).used += made;
                (*p).dead += made;
                (*p).draws = room;
                rounds.frame(&calls)
            })
            .collect()
    }

    fn scripts() -> Vm {
        Vm { used: 50_000, dead: 0, work: 1000, at: 0, draws: 0, alone_until: 0 }
    }

    #[test]
    fn layout_matches_the_engine() {
        assert_eq!(size_of::<Calls>(), 48);
    }

    #[test]
    fn rests_until_there_is_something_to_clean() {
        let (mut rounds, mut vm) = (Rounds::default(), scripts());
        let steps = play(&mut rounds, &mut vm, 1000, 10, 100);
        assert_eq!(steps[..10], [100; 10]); // the first round, 1000 steps
        assert!(steps[10..419].iter().all(|&s| s == 0));
        assert_eq!(steps[419..430], [100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 0]);
        assert_eq!(rounds.counts.rounds, 3);
        assert!(rounds.counts.most < 50_000 + GROWTH + 200);
        assert_eq!(rounds.counts.made / rounds.counts.made_frames as i64, 10);
    }

    #[test]
    fn the_scripts_get_a_limit() {
        let (mut rounds, mut vm) = (Rounds::default(), scripts());
        play(&mut rounds, &mut vm, 1, 0, 10);
        assert!((57_500..=58_192).contains(&vm.alone_until), "{}", vm.alone_until);
        // No time while drawing, and a lot of garbage: at least the engine's step once the limit is reached
        vm.work = 1_000_000;
        let steps = play(&mut rounds, &mut vm, 100, 100, 0);
        assert_eq!((steps[0], steps[80], steps[81], steps[99]), (1, 1, 38, 38));
        assert!(vm.alone_until <= 50_000 + BEHIND);
        assert!(rounds.counts.behind == 19);
    }

    #[test]
    fn no_more_than_the_player_allows() {
        let (mut rounds, mut vm) = (Rounds::default(), scripts());
        vm.work = 1_000_000;
        assert_eq!(play(&mut rounds, &mut vm, 1, 0, 1_000_000), [938]); // 25 times 75 KB
    }

    #[test]
    fn new_scripts_and_less_in_use() {
        let (mut rounds, mut vm) = (Rounds::default(), scripts());
        play(&mut rounds, &mut vm, 10, 0, 100);
        assert_eq!(rounds.left, Some(50_000));
        vm.used = 20_000; // a full cleanup by the engine
        assert_eq!(play(&mut rounds, &mut vm, 1, 0, 100), [0]);
        assert_eq!(play(&mut rounds, &mut vm, 1, GROWTH, 100), [100]);
        play(&mut rounds, &mut vm, 9, 0, 100);
        assert!(rounds.left.is_some());
        let mut other = scripts();
        assert_eq!(play(&mut rounds, &mut other, 1, 0, 100), [100]);
    }
}
