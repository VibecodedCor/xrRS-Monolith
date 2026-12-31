//! Animations one after another (`CAnimationSequencer`), and those of three parts, of which the middle one can repeat
//! until it is told to end (`CAnimationTriple`)

use super::{event, part, Game, Motion, NO_MOTION};
use crate::mutants::control::{Stages, ENDS, KEEPS_PLAYING};
use core::cell::{Cell, RefCell};

#[derive(Default)]
pub(super) struct Sequence {
    pub motions: RefCell<Vec<Motion>>,
    at: Cell<usize>,
}

impl Sequence {
    pub fn clear(&self) {
        self.motions.borrow_mut().clear();
    }
}

/// `SAnimationTripleData`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Motions {
    pub parts: [Motion; 3],
    skips_first: bool,
    /// Or the middle one repeats.
    is_once: bool,
    /// `ControlCom::ECaptureType`
    takes: u32,
}

impl Motions {
    pub const NONE: Motions = Motions { parts: [NO_MOTION; 3], skips_first: false, is_once: false, takes: 0 };

    /// The middle one until it is told to end, and it may move meanwhile
    pub fn looped(parts: [Motion; 3]) -> Motions {
        Motions { parts, ..Motions::NONE }
    }

    /// From the first to the last, while it moves with none of its parts
    pub fn whole(parts: [Motion; 3]) -> Motions {
        Motions { parts, skips_first: false, is_once: true, takes: TAKEN.iter().fold(0, |all, taken| all | taken.0) }
    }
}

pub(super) struct Triple {
    pub motions: Cell<Motions>,
    stages: Cell<Stages>,
}

/// `EStateAnimTriple`
mod stage {
    pub const BEGIN: u32 = 0;
    pub const EXECUTE: u32 = 1;
    pub const FINISH: u32 = 2;
    pub const NONE: u32 = 3;
}

/// `ControlCom::ECaptureType`
const TAKEN: [(u32, u32); 3] = [(1 << 0, part::PATH), (1 << 1, part::MOVEMENT), (1 << 2, part::DIRECTION)];

impl Triple {
    pub fn new() -> Self {
        Triple { motions: Motions::NONE.into(), stages: Stages { now: stage::NONE, before: stage::NONE }.into() }
    }

    pub fn take_nothing(&self) {
        self.motions.set(Motions { takes: 0, ..self.motions.get() });
    }

    /// What it controls besides the animation
    fn taken(&self) -> impl Iterator<Item = u32> + '_ {
        TAKEN.into_iter().filter(|taken| self.motions.get().takes & taken.0 != 0).map(|taken| taken.1)
    }

    pub fn is_over(stage: u32) -> bool {
        stage == stage::NONE
    }
}

impl Game<'_> {
    pub(super) fn take_sequence(self) {
        self.capture_body(part::SEQUENCER);
        self.listen(part::SEQUENCER, event::ANIMATION_END);
        self.go(part::SEQUENCER, false);
        self.stand(part::SEQUENCER);
        self.stop_turning(part::SEQUENCER);
    }

    pub(super) fn leave_sequence(self) {
        self.release_body(part::SEQUENCER);
        self.stop_listening(part::SEQUENCER, event::ANIMATION_END);
    }

    /// `seq_init`
    pub(super) fn begin_sequence(self) {
        self.capture(part::ABILITIES, part::SEQUENCER);
        self.own.sequence.clear();
    }

    fn play_selected(self) {
        let sequence = &self.own.sequence;
        let motion = sequence.motions.borrow().get(sequence.at.get()).copied();
        if let Some(motion) = motion {
            self.play(part::SEQUENCER, motion);
        }
    }

    pub(super) fn play_first(self) {
        self.own.sequence.at.set(0);
        self.play_selected();
    }

    pub(super) fn play_next(self, event: u32) {
        if event != event::ANIMATION_END {
            return;
        }
        let sequence = &self.own.sequence;
        let next = sequence.at.get() + 1;
        if next < sequence.motions.borrow().len() {
            sequence.at.set(next);
            self.play_selected();
        } else {
            self.tell(event::SEQUENCE_ENDS);
        }
    }

    pub(super) fn take_triple(self) {
        let before = self.own.triple.stages.get().before;
        self.own.triple.stages.set(Stages { now: stage::NONE, before });
        self.capture(part::TRIPLE, part::ANIMATION);
        self.listen(part::TRIPLE, event::ANIMATION_END);
    }

    pub(super) fn leave_triple(self) {
        self.release(part::TRIPLE, part::ANIMATION);
        self.stop_listening(part::TRIPLE, event::ANIMATION_END);
        self.own.triple.taken().for_each(|kind| self.release(part::TRIPLE, kind));
    }

    pub(super) fn play_triple(self) {
        const WHO: u32 = part::TRIPLE;
        for kind in self.own.triple.taken() {
            self.capture(WHO, kind);
            match kind {
                part::PATH => self.go(WHO, false),
                part::MOVEMENT => self.stand(WHO),
                _ => self.stop_turning(WHO),
            }
        }
        let skips = self.own.triple.motions.get().skips_first;
        let (now, before) = if skips { (stage::EXECUTE, stage::BEGIN) } else { (stage::BEGIN, stage::NONE) };
        self.own.triple.stages.set(Stages { now, before });
        self.play_next_of_triple();
    }

    /// `pointbreak`: now comes the last part.
    pub fn finish_triple(self) {
        let before = self.own.triple.stages.get().before;
        self.own.triple.stages.set(Stages { now: stage::FINISH, before });
        self.play_next_of_triple();
    }

    pub(super) fn play_next_of_triple(self) {
        let triple = &self.own.triple;
        let motions = triple.motions.get();
        let next = triple.stages.get().next_of_triple(motions.is_once);
        if next == ENDS {
            self.tell_stage();
        } else if next != KEEPS_PLAYING {
            if let Some(&motion) = motions.parts.get(triple.stages.get().now as usize) {
                self.play(part::TRIPLE, motion);
            }
            if !triple.stages.get().repeats() {
                self.tell_stage();
            }
            // Whoever heard of it may have changed them.
            let mut stages = triple.stages.get();
            stages.triple_played();
            triple.stages.set(stages);
        }
    }

    fn tell_stage(self) {
        // `STripleAnimEventData`
        let stage = self.own.triple.stages.get().now;
        unsafe { self.tell_with(event::TRIPLE_CHANGED, (&raw const stage).cast()) };
    }
}
