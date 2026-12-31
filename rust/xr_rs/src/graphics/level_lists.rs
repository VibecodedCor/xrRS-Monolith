//! The lists of the parts of the level that are drawn: goes through a sector as [`super::draw_list`]
//! does, chooses the lists as [`super::choice`] does, and keeps what it found here. [`LevelLists::finish`]
//! sorts what the graphics card gets first, and puts everything into the lists of the picture.
//! Ported from `r__dsgraph_build.cpp`.

use super::choice::{level, Element, List, Lists, Pass, Place, Wanted, DISTORTED};
use super::draw_list::{Sink, VisualPtr};
use super::hom::Hom;
use super::thing_lists::{LevelFrame, Thing};
use crate::math::Matrix;
use core::cell::RefCell;

/// Becomes a packet.
#[derive(Clone, Copy, Debug)]
struct Packet {
    visual: VisualPtr,
    pass: *const Pass,
    ssa: f32,
    /// Number of the pass, among those that can be in the same queue
    id: u32,
}
/// Becomes an entry of one of the other lists.
#[derive(Clone, Copy, Debug)]
struct Entry {
    visual: VisualPtr,
    ssa: f32,
    place: Place,
}
/// The picture of a tree
#[derive(Clone, Copy, Debug)]
struct Tree {
    visual: VisualPtr,
    dist_sqr: f32,
    ssa: f32,
}

/// `m_static_seen`: a set of addresses that is quick to empty.
struct Seen {
    /// Address, and above it the round in which it was put here. Always a power of two.
    slots: Vec<u64>,
    round: u64,
    count: usize,
}
const ROUND: u32 = 48;
impl Default for Seen {
    fn default() -> Self {
        Seen { slots: Vec::new(), round: 1, count: 0 }
    }
}
impl Seen {
    fn clear(&mut self) {
        self.count = 0;
        self.round += 1;
        if self.round >> (64 - ROUND) != 0 {
            self.round = 1;
            self.slots.fill(0);
        }
    }
    /// Whether it is new
    #[inline(always)]
    fn insert(&mut self, visual: VisualPtr) -> bool {
        if self.count * 2 >= self.slots.len() {
            self.grow();
        }
        let value = visual as u64 & ((1 << ROUND) - 1) | self.round << ROUND;
        let new = self.place(value);
        self.count += new as usize;
        new
    }
    #[inline(always)]
    fn place(&mut self, value: u64) -> bool {
        let mask = self.slots.len() - 1;
        let mut i = (value << (64 - ROUND)).wrapping_mul(0x9E37_79B9_7F4A_7C15) as usize >> 32 & mask;
        loop {
            let found = self.slots[i];
            if found == value {
                return false;
            }
            if found >> ROUND != self.round {
                self.slots[i] = value;
                return true;
            }
            i = (i + 1) & mask;
        }
    }
    #[cold]
    fn grow(&mut self) {
        let size = (self.slots.len() * 2).max(16);
        let round = self.round;
        let old = std::mem::replace(&mut self.slots, vec![0; size]);
        for value in old.into_iter().filter(|v| v >> ROUND == round) {
            self.place(value);
        }
    }
}

impl Drawn for Packet {
    #[inline(always)]
    fn pass(&self) -> (*const Pass, u32) {
        (self.pass, self.id)
    }
}

/// Four queues: first those drawn with the first things, with their first and their second pass.
pub(super) const QUEUES: usize = 4;

/// What was found since the last `finish`, for one picture.
#[derive(Default)]
pub struct LevelLists {
    seen: Seen,
    queues: [Vec<Packet>; QUEUES],
    items: Vec<Entry>,
    trees: Vec<Tree>,
    /// Parts that were found again
    again: u32,
    /// Parts of the level, without those
    found: u32,
}
#[derive(Default)]
pub struct Counts {
    pub(super) packets: u32,
    pub(super) found: u32,
    pub(super) again: u32,
}

impl LevelLists {
    /// For the next picture
    pub(super) fn clear(&mut self) {
        self.seen.clear();
        self.forget();
    }
    fn forget(&mut self) {
        self.queues.iter_mut().for_each(Vec::clear);
        self.items.clear();
        self.trees.clear();
        (self.again, self.found) = (0, 0);
    }
    /// Puts what was found behind what is in the lists of the picture. `sorted`: whether a queue of the level is, so far as it is not empty.
    ///
    /// # Safety
    /// The shaders are still there.
    pub(super) unsafe fn finish(&mut self, frame: &mut LevelFrame, world: *const Matrix, sorted: &mut [bool; QUEUES]) -> Counts {
        let mut counts = Counts { packets: 0, found: self.found, again: self.again };
        SORTER.with_borrow_mut(|s| {
            for (i, found) in self.queues.iter().enumerate() {
                let queue = &mut frame.queues[i];
                sorted[i] = queue.is_empty() || sorted[i] && found.is_empty();
                counts.packets += found.len() as u32;
                s.sort(i, found);
                queue.extend(s.sorted[i].iter().map(|p| Thing::LEVEL.packet(p.visual, p.ssa, 0, &*p.pass)));
            }
        });
        let level = Thing { xform: world, ..Thing::LEVEL };
        for i in &self.items {
            frame.list(i.place.list).push(level.item(i.visual, i.ssa, &i.place));
        }
        frame.trees.extend(self.trees.iter().map(|t| {
            let place = Place { element: 0, key: t.dist_sqr, fov: 0.0, tag: 0, list: List::Water };
            Thing::LEVEL.item(t.visual, t.ssa, &place)
        }));
        self.forget();
        counts
    }
}

/// One part of the level, on its way into the lists.
struct Part<'a> {
    lists: &'a mut LevelLists,
    visual: VisualPtr,
    ssa: f32,
}
impl Lists for Part<'_> {
    #[inline(always)]
    fn put(&mut self, p: Place) {
        self.lists.items.push(Entry { visual: self.visual, ssa: self.ssa, place: p });
    }
    #[inline(always)]
    fn queue(&mut self, element: &Element) {
        let first = element.queue() as usize * 2;
        element.each_pass(|i, id, pass| self.lists.queues[first + i].push(Packet { visual: self.visual, pass, ssa: self.ssa, id }));
    }
}

/// One sector on its way
pub(super) struct Level<'a> {
    pub(super) hom: &'a Hom<'static>,
    pub(super) frame: u32,
    /// Without the numbers of the part
    pub(super) wanted: Wanted,
    pub(super) lists: &'a mut LevelLists,
}
impl Sink for Level<'_> {
    unsafe fn visible(&self, visual: VisualPtr) -> bool {
        self.hom.object_visible(&mut (*visual.cast_mut()).vis, self.frame)
    }
    unsafe fn emissive(&self, visual: VisualPtr) -> bool {
        (*visual).shader().element(DISTORTED).is_some_and(Element::shines)
    }
    unsafe fn lod(&mut self, visual: VisualPtr, dist_sqr: f32, ssa: f32) {
        self.lists.trees.push(Tree { visual, dist_sqr, ssa });
    }
    #[inline(always)]
    unsafe fn insert(&mut self, visual: VisualPtr, dist_sqr: f32, radius: f32, ssa: f32) {
        if !self.lists.seen.insert(visual) {
            self.lists.again += 1;
            return;
        }
        self.lists.found += 1;
        let wanted = Wanted { dist_sqr, radius, ..self.wanted };
        let shader = (*visual).shader();
        level(&wanted, shader, &mut Part { lists: self.lists, visual, ssa });
    }
}

/// Something that is sorted by its pass.
pub(super) trait Drawn: Copy {
    /// And its number among those that can be in the same queue
    fn pass(&self) -> (*const Pass, u32);
}
/// Sorts packets by the keys of their passes. There are far fewer passes than packets.
pub(super) struct Sorter<P> {
    /// For the number of a pass: the round, and its place in `kinds`
    kind_of: Vec<(u32, u32)>,
    round: u32,
    /// Key, its place in `counts`, and how many
    kinds: Vec<([u64; 2], u32, u32)>,
    /// For each kind, by its first place: where its next packet goes
    next: Vec<u32>,
    pub(super) sorted: [Vec<P>; QUEUES],
}
impl<P> Default for Sorter<P> {
    fn default() -> Self {
        Sorter { kind_of: Vec::new(), round: 0, kinds: Vec::new(), next: Vec::new(), sorted: [const { Vec::new() }; QUEUES] }
    }
}
impl<P: Drawn> Sorter<P> {
    /// Packets with the same key stay in order.
    ///
    /// # Safety
    /// Their passes are there.
    pub(super) unsafe fn sort(&mut self, queue: usize, packets: &[P]) {
        let out = &mut self.sorted[queue];
        out.clear();
        self.kinds.clear();
        self.round = self.round.wrapping_add(1);
        if self.round == 0 {
            self.kind_of.clear();
            self.round = 1;
        }
        for p in packets {
            let (pass, id) = (p.pass().0, p.pass().1 as usize);
            if id >= self.kind_of.len() {
                self.kind_of.resize((id + 1).next_power_of_two(), (0, 0));
            }
            let slot = &mut self.kind_of[id];
            if slot.0 != self.round {
                *slot = (self.round, self.kinds.len() as u32);
                self.kinds.push(((*pass).key, slot.1, 0));
            }
            self.kinds[slot.1 as usize].2 += 1;
        }
        let many = self.kinds.len();
        self.kinds.sort_unstable_by_key(|k| (k.0, k.1));
        // Different passes can have the same key. Those share a place, to stay in order.
        self.next.clear();
        self.next.resize(many * 2, 0);
        let (group_of, next) = self.next.split_at_mut(many);
        let mut start = 0;
        for (i, k) in self.kinds.iter().enumerate() {
            let group = if i > 0 && self.kinds[i - 1].0 == k.0 {
                group_of[self.kinds[i - 1].1 as usize]
            } else {
                next[i] = start;
                i as u32
            };
            group_of[k.1 as usize] = group;
            start += k.2;
        }
        out.reserve(packets.len());
        let to = out.as_mut_ptr();
        for p in packets {
            let place = &mut next[group_of[self.kind_of[p.pass().1 as usize].1 as usize] as usize];
            // SAFETY: every packet was counted, and so each gets its own place among them.
            to.add(*place as usize).write(*p);
            *place += 1;
        }
        out.set_len(packets.len());
    }
}
thread_local! {
    static SORTER: RefCell<Sorter<Packet>> = RefCell::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seen_once_in_each_round() {
        let mut seen = Seen::default();
        for round in 0..3 {
            for i in 1..2000usize {
                assert!(seen.insert((i * 64) as VisualPtr), "{round} {i}");
            }
            assert!((1..2000usize).all(|i| !seen.insert((i * 64) as VisualPtr)));
            seen.clear();
        }
        seen.round = (1 << 16) - 1;
        assert!(seen.insert(64 as VisualPtr));
        seen.clear();
        assert!(seen.round == 1 && seen.insert(64 as VisualPtr));
    }

    #[test]
    fn same_keys_stay_in_order() {
        let passes = [3u64, 1, 3, 2].map(|k| Pass { key: [k, 0], ..Default::default() });
        let packets: Vec<Packet> = (0..40).map(|i| Packet { visual: i as VisualPtr, pass: &passes[i * 7 % 4], ssa: 0.0, id: (i * 7 % 4) as u32 }).collect();
        let mut s = Sorter::default();
        unsafe { s.sort(1, &packets) };
        let mut expected = packets.clone();
        expected.sort_by_key(|p| unsafe { (*p.pass).key });
        assert!(s.sorted[1].iter().map(|p| p.visual).eq(expected.iter().map(|p| p.visual)));
    }
}
