//! Turning round in a jump (`CControlRotationJump`), and jumping at somebody beside it (`CControlMeleeJump`)

use super::host::Ask;
use super::{event, part, velocity, Game, Motion};
use crate::math::{Vec3, PI};
use crate::mutants::control::{heading_aside, in_reach, on_the_right, run_up, way_to};
use core::cell::{Cell, RefCell};

/// `SControlRotationJumpData`. Motions to stop and to run on, to the left and then to the right
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Way {
    motions: [[Motion; 2]; 2],
    angle: f32,
    flags: u32,
}

/// `SControlRotationJumpData::EFlags`
mod flag {
    pub const STOP_AT_ONCE: u32 = 1 << 0;
    pub const TURN_ONCE: u32 = 1 << 1;
}

/// `CControlRotationJump::EStage`
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Stage {
    #[default]
    Stop,
    Run,
}

impl Way {
    /// `is_whole`: with the first motion alone, and it goes on at once where it looks then.
    pub fn new(motions: [[Motion; 2]; 2], angle: f32, is_whole: bool) -> Way {
        Way { motions, angle, flags: if is_whole { flag::STOP_AT_ONCE | flag::TURN_ONCE } else { 0 } }
    }

    fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

#[derive(Default)]
pub(super) struct Turn {
    /// All that it can do
    pub ways: RefCell<Vec<Way>>,
    /// The one it does
    pub way: Cell<Option<Way>>,
    /// When it may do that again
    pub next: Cell<u32>,
    is_right: Cell<bool>,
    stage: Cell<Stage>,
    /// How fast it is again when it runs on
    velocity: Cell<f32>,
}

/// In ms
const TURN_DELAY: [u32; 2] = [3000, 5000];
const MELEE_JUMP_DELAY: [u32; 2] = [500, 1000];
/// `MAX_DISTANCE_TO_ENEMY`
const REACH: f32 = 4.0;
/// `CHECK_YAW`
const BEHIND: f32 = 150.0 * PI / 180.0;

impl Game<'_> {
    /// Its enemy, if it is free for a jump and the enemy is so far aside
    fn enemy_aside(self, kind: u32, next: u32, angle: impl FnOnce() -> f32) -> Option<Vec3> {
        if self.is_active(kind) || self.is_body_taken() {
            return None;
        }
        let enemy = self.enemy_place()?;
        (next <= self.host.now && !self.faces(enemy, angle())).then_some(enemy)
    }

    fn wait(self, [least, most]: [u32; 2]) -> u32 {
        self.host.now.wrapping_add(self.host.number(Ask::RollBetween, least, most))
    }

    // ---- turning round

    pub(super) fn may_turn(self) -> bool {
        self.enemy_aside(part::TURN, self.own.turn.next.get(), || BEHIND).is_some() && self.runs()
    }

    pub(super) fn begin_turn(self) {
        const WHO: u32 = part::TURN;
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_END);
        self.go(WHO, false);
        self.stand(WHO);

        let turn = &self.own.turn;
        if let Some(enemy) = self.enemy_place() {
            turn.is_right.set(on_the_right(self.heading_to(enemy), self.heading()));
        }
        let Some(way) = turn.way.get() else { return };
        if way.has(flag::STOP_AT_ONCE) {
            self.turn_at_once(way);
        } else {
            self.turn_on_way(way, Stage::Stop);
        }
    }

    pub(super) fn turn_goes_on(self, event: u32) {
        if event != event::ANIMATION_END {
            return;
        }
        let turn = &self.own.turn;
        match turn.way.get() {
            Some(way) if turn.stage.get() == Stage::Stop && !way.has(flag::TURN_ONCE) => self.turn_on_way(way, Stage::Run),
            _ => self.tell(event::TURN_ENDS),
        }
    }

    /// `stop_at_once`
    fn turn_at_once(self, way: Way) {
        const WHO: u32 = part::TURN;
        let turn = &self.own.turn;
        let motion = way.motions[turn.is_right.get() as usize][0];
        let time = self.host.float(Ask::MotionTime, motion);
        // It has to face its enemy if it turns only once.
        let enemy = if way.has(flag::TURN_ONCE) { self.enemy_place() } else { None };
        let heading = match enemy {
            Some(enemy) => way_to(self.host.place(), enemy).heading,
            None => heading_aside(self.host.dir(), turn.is_right.get(), way.angle),
        };
        self.turn_to(WHO, heading, time);
        turn.stage.set(Stage::Stop);
        self.play(WHO, motion);
    }

    fn turn_to(self, who: u32, heading: f32, time: f32) {
        if let Some(direction) = self.direction(who) {
            direction.heading.set(heading);
        }
        self.turn_within(who, time);
    }

    /// `build_line_first`: it slows down and turns aside. `build_line_second`: it runs at the enemy.
    fn turn_on_way(self, way: Way, stage: Stage) {
        const WHO: u32 = part::TURN;
        let turn = &self.own.turn;
        let runs = stage == Stage::Run;
        let enemy = if runs { self.enemy_place() } else { None };
        if runs && enemy.is_none() {
            self.tell(event::TURN_ENDS);
            return;
        }

        if !runs {
            turn.velocity.set(self.velocity());
        }
        let usual = turn.velocity.replace(if runs { 0.0 } else { turn.velocity.get() });
        let (from, to) = if runs { (0.0, usual) } else { (usual, 0.0) };
        let motion = way.motions[turn.is_right.get() as usize][runs as usize];
        let time = self.host.float(Ask::MotionTime, motion);
        let run = run_up(from, to, time);

        let place = self.host.place();
        let (dir, heading) = match enemy {
            Some(enemy) => {
                let way = way_to(place, enemy);
                (way.dir, way.heading)
            }
            None => (self.host.dir(), heading_aside(self.host.dir(), turn.is_right.get(), way.angle)),
        };
        self.turn_to(WHO, heading, time);
        turn.stage.set(stage);

        if self.finds_way(place.mad(dir, run.distance), velocity::STAND | velocity::RUN) {
            self.go_there(WHO);
            self.run(WHO, to, if runs { run.acceleration } else { run.acceleration.abs() });
            self.play(WHO, motion);
        } else {
            self.tell(event::TURN_ENDS);
        }
    }

    pub(super) fn leave_turn(self) {
        const WHO: u32 = part::TURN;
        self.lock(part::PATH, false);
        self.turn_with_speed(WHO);
        self.release_body(WHO);
        self.stop_listening(WHO, event::ANIMATION_END);
        self.own.turn.next.set(self.wait(TURN_DELAY));
    }

    // ---- jumping at somebody beside it

    pub(super) fn may_jump_aside(self) -> bool {
        let next = self.own.next_melee_jump.get();
        let enemy = self.enemy_aside(part::MELEE_JUMP, next, || self.host.mutant().melee_angle.get());
        enemy.is_some_and(|enemy| in_reach(self.host.place(), enemy, 0.0, REACH))
    }

    pub(super) fn jump_aside(self) {
        const WHO: u32 = part::MELEE_JUMP;
        self.capture_body(WHO);
        self.listen(WHO, event::ANIMATION_END);
        self.go(WHO, false);
        self.stand(WHO);

        let Some(enemy) = self.enemy_place() else { return };
        let heading = way_to(self.host.place(), enemy).heading;
        let motion = self.own.strikes[on_the_right(heading, self.heading()) as usize].get();
        let time = self.host.float(Ask::MotionTime, motion);
        self.turn_to(WHO, heading, time);
        self.play(WHO, motion);
    }

    pub(super) fn leave_melee_jump(self) {
        const WHO: u32 = part::MELEE_JUMP;
        self.turn_with_speed(WHO);
        self.release_body(WHO);
        self.stop_listening(WHO, event::ANIMATION_END);
        self.own.next_melee_jump.set(self.wait(MELEE_JUMP_DELAY));
    }
}
