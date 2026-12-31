//! Asks the graphics card for the time at the begin and end of each scope, and reads the answers some frames later without
//! ever waiting for them.

use super::numbers::{Answers, CardCounts, Frame, Numbers, Scope, NO_SCOPE};
use super::Look;
use crate::gpu::dx11::context::{Functions, Object};
use crate::gpu::dx11::objects::{Any, Device1, QueryDesc};
use core::ffi::c_void;
use core::ptr::null_mut;

/// So many frames may be under way. The answers for one that takes longer are not read.
const RING: usize = 6;

// D3D11_QUERY_
pub const TIME: u32 = 2;
pub const TICKS: u32 = 3;
const COUNTS: u32 = 4;

/// `D3D11_QUERY_DATA_TIMESTAMP_DISJOINT`: ticks a second, and whether times of this stretch are worth nothing
#[repr(C)]
#[derive(Default)]
pub struct Ticks {
    pub frequency: u64,
    pub disjoint: i32,
}

/// The graphics card. Both must be the engine's.
#[derive(Clone, Copy)]
pub struct Card {
    pub device: Object,
    pub context: Object,
}
impl Card {
    unsafe fn functions(&self) -> &Functions {
        &**self.context.cast::<*const Functions>()
    }
    /// Makes a question, unless there is one already
    pub unsafe fn need(&self, kind: u32, question: &mut Object) -> bool {
        !question.is_null() || Device1(self.device).CreateQuery(&QueryDesc { kind, misc: 0 }, question) >= 0
    }
    pub unsafe fn begin(&self, question: Object) {
        (self.functions().Begin)(self.context, question);
    }
    pub unsafe fn end(&self, question: Object) {
        (self.functions().End)(self.context, question);
    }
    pub unsafe fn flush(&self) {
        (self.functions().Flush)(self.context);
    }
    unsafe fn get<T>(&self, question: Object, to: &mut T, flags: u32) -> i32 {
        (self.functions().GetData)(self.context, question, (to as *mut T).cast::<c_void>(), size_of::<T>() as u32, flags)
    }
    /// The answer, if it is there
    unsafe fn answer<T>(&self, question: Object, to: &mut T) -> bool {
        const DO_NOT_FLUSH: u32 = 1; // D3D11_ASYNC_GETDATA_DONOTFLUSH
        self.get(question, to, DO_NOT_FLUSH) == 0
    }
}

pub unsafe fn release(question: &mut Object) {
    if !question.is_null() {
        Any(*question).Release();
        *question = null_mut();
    }
}

/// A frame and its questions, which are used again
struct Slot {
    frame: Frame,
    ticks: Object,
    /// Begin and end of the frame, after Present, and the begin of the next frame
    bracket: [Object; 4],
    /// Two for each scope
    stamps: Vec<Object>,
    counters: Vec<Object>,
    counters_used: u32,
    /// Its answers are to be read
    is_waiting: bool,
}

pub struct Recorder {
    slots: [Slot; RING],
    index: usize,
    is_open: bool,
    /// The scopes that have not ended yet
    stack: Vec<u32>,
}
impl Default for Recorder {
    fn default() -> Self {
        let slot = |_| Slot {
            frame: Frame::default(),
            ticks: null_mut(),
            bracket: [null_mut(); 4],
            stamps: vec![],
            counters: vec![],
            counters_used: 0,
            is_waiting: false,
        };
        Self { slots: core::array::from_fn(slot), index: 0, is_open: false, stack: vec![] }
    }
}

impl Recorder {
    fn current(&mut self) -> Option<&mut Slot> {
        self.is_open.then_some(&mut self.slots[self.index])
    }
    pub fn is_outside_scopes(&self) -> bool {
        self.stack.is_empty()
    }
    /// Whether this frame is being recorded
    pub fn is_at(&self, frame: u32) -> bool {
        self.is_open && self.slots[self.index].frame.frame == frame
    }

    /// The last frame is over.
    pub unsafe fn close(&mut self, card: &Card, next: u32) {
        let Some(slot) = self.current() else { return };
        if slot.frame.presented {
            card.end(slot.bracket[3]);
            slot.frame.followed = true;
        }
        card.end(slot.ticks);
        // One that was left open while nothing was recorded is too old
        slot.is_waiting = slot.frame.frame.wrapping_add(1) == next;
    }
    /// After `close`. False if Direct3D refuses.
    pub unsafe fn begin(&mut self, card: &Card, all: &mut Numbers, frame: u32) -> bool {
        self.index = (self.index + 1) % RING;
        self.is_open = false;
        let slot = &mut self.slots[self.index];
        if core::mem::take(&mut slot.is_waiting) {
            all.frames_dropped += 1;
            all.log_dropped += 1;
        }
        if !slot.bracket.iter_mut().all(|q| card.need(TIME, q)) || !card.need(TICKS, &mut slot.ticks) {
            return false;
        }
        let mut scopes = core::mem::take(&mut slot.frame.scopes);
        scopes.clear();
        slot.frame = Frame { frame, scopes, ..Frame::default() };
        slot.counters_used = 0;
        card.begin(slot.ticks);
        self.is_open = true;
        true
    }

    /// Reads all frames whose answers are there, the oldest first.
    pub unsafe fn poll(&mut self, card: &Card, all: &mut Numbers, look: &Look, now: impl Fn() -> u64) {
        for k in 1..=RING {
            let slot = &mut self.slots[(self.index + k) % RING];
            let mut ticks = Ticks::default();
            if !slot.is_waiting || !card.answer(slot.ticks, &mut ticks) {
                continue;
            }
            slot.is_waiting = false;
            if ticks.disjoint != 0 || ticks.frequency == 0 {
                all.frames_disjoint += 1;
                continue;
            }
            let frame = &mut slot.frame;
            let mut stamps = vec![0u64; frame.scopes.len() * 2];
            let mut bracket = [0u64; 4];
            let mut counts = vec![CardCounts::default(); slot.counters_used as usize];
            let was_asked = [frame.started, frame.ended, frame.presented, frame.followed];
            let are_there = stamps.iter_mut().zip(&slot.stamps).all(|(to, &q)| card.answer(q, to))
                && (0..4).filter(|&i| was_asked[i]).all(|i| card.answer(slot.bracket[i], &mut bracket[i]))
                && counts.iter_mut().zip(&slot.counters).all(|(to, &q)| card.answer(q, to));
            if !are_there {
                all.frames_dropped += 1;
                all.log_dropped += 1;
                continue;
            }
            if !frame.scopes.is_empty() || frame.started && frame.ended {
                let answers = Answers { stamps: &stamps, bracket, counts: &counts, tick: 1000.0 / ticks.frequency as f64 };
                all.publish(frame, &answers, look, now());
            }
        }
    }

    pub unsafe fn frame_started(&mut self, card: &Card, now: impl Fn() -> u64) {
        if let Some(slot) = self.current().filter(|s| !s.frame.started) {
            card.end(slot.bracket[0]);
            slot.frame.cpu_begin = now();
            slot.frame.started = true;
        }
    }
    pub unsafe fn frame_ended(&mut self, card: &Card, now: impl Fn() -> u64) {
        if let Some(slot) = self.current().filter(|s| s.frame.started && !s.frame.ended) {
            slot.frame.cpu_end = now();
            card.end(slot.bracket[1]);
            slot.frame.ended = true;
        }
    }
    pub unsafe fn frame_presented(&mut self, card: &Card) {
        if let Some(slot) = self.current().filter(|s| s.frame.ended && !s.frame.presented) {
            card.end(slot.bracket[2]);
            slot.frame.presented = true;
            // So that the time after Present is taken before the wait for the next frame
            card.flush();
        }
    }

    /// Gives its number, or [`NO_SCOPE`] if it is not recorded.
    pub unsafe fn scope_begin(&mut self, card: &Card, all: &mut Numbers, look: &Look, place: usize, now: impl Fn() -> u64) -> u32 {
        if !self.is_open {
            return NO_SCOPE;
        }
        let slot = &mut self.slots[self.index];
        let index = slot.frame.scopes.len();
        while slot.stamps.len() < 2 * index + 2 {
            let mut question = null_mut();
            if !card.need(TIME, &mut question) {
                all.scopes_dropped += 1;
                return NO_SCOPE;
            }
            slot.stamps.push(question);
        }
        card.end(slot.stamps[2 * index]);
        // Those one level below the top never overlap, so one question for counts is asked at a time.
        let mut counted = NO_SCOPE;
        if self.stack.len() == 1 {
            let used = slot.counters_used as usize;
            let mut question = slot.counters.get(used).copied().unwrap_or(null_mut());
            if card.need(COUNTS, &mut question) {
                if used == slot.counters.len() {
                    slot.counters.push(question);
                }
                card.begin(question);
                counted = slot.counters_used;
                slot.counters_used += 1;
            }
        }
        let parent = self.stack.last().copied().unwrap_or(NO_SCOPE);
        let (draws, polys, verts) = (look.draws, look.polys, look.verts);
        slot.frame.scopes.push(Scope { place, name: 0, parent, cpu_begin: now(), cpu_end: 0, draws, polys, verts, counted });
        let index = index as u32;
        self.stack.push(index);
        all.most_scopes = all.most_scopes.max(index + 1);
        index
    }
    pub unsafe fn scope_end(&mut self, card: &Card, look: &Look, number: u32, now: u64) {
        let Some(slot) = self.current() else { return };
        let Some(scope) = slot.frame.scopes.get_mut(number as usize) else { return };
        scope.cpu_end = now;
        if let Some(&question) = slot.counters.get(scope.counted as usize) {
            card.end(question);
        }
        card.end(slot.stamps[2 * number as usize + 1]);
        scope.draws = look.draws.wrapping_sub(scope.draws);
        scope.polys = look.polys.wrapping_sub(scope.polys);
        scope.verts = look.verts.wrapping_sub(scope.verts);
        while self.stack.pop().is_some_and(|top| top != number) {}
    }

    pub unsafe fn forget(&mut self) {
        for slot in &mut self.slots {
            release(&mut slot.ticks);
            slot.bracket.iter_mut().chain(&mut slot.stamps).chain(&mut slot.counters).for_each(|q| release(q));
        }
        let index = self.index;
        *self = Self { index, ..Self::default() };
    }
}
