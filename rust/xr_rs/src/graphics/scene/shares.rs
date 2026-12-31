//! What of the level other threads draw, see [`recorder`](crate::graphics::backend::recorder): which packets they can, and how these
//! are shared out. What they have written down stays with the scene until its solid parts are drawn.

use super::super::backend::recorder::{Onto, Recorder, Recording, SeenFrom};
use super::super::backend::Renderer;
use super::super::draw_list::{sort_items, Order};
use super::super::drawing::{Drawing, Packet};
use super::super::model::kind;
use super::super::shaders::TextureList;
use super::Scene;
use crate::gpu::dx11::binding;
use core::mem::take;
use core::ops::Range;

/// Some packets of one of the two queues
pub type Part = (usize, Range<usize>);

/// What others have drawn of the solid level
#[derive(Default)]
pub(super) struct Drawn {
    pub(super) lists: Vec<Recording>,
    /// What they could not
    pub(super) rest: [Vec<Packet>; 2],
}
/// The solid parts of the level, taken out of the scene while others draw them
pub(in crate::graphics) struct Queues {
    packets: [Vec<Packet>; 2],
    parts: Vec<Part>,
    rest: [Vec<Packet>; 2],
}
// SAFETY: what the packets name stays until the end of the picture, and is only read.
unsafe impl Sync for Queues {}
unsafe impl Send for Queues {}

/// The places in a queue where all packets `fit`, one after another. `other` gets the rest.
fn runs<T>(all: &[T], mut fits: impl FnMut(&T) -> bool, mut other: impl FnMut(&T)) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for (i, one) in all.iter().enumerate() {
        if !fits(one) {
            other(one);
        } else if let Some(last) = found.last_mut().filter(|last| last.end == i) {
            last.end = i + 1;
        } else {
            found.push(i..i + 1);
        }
    }
    found
}
/// `into` shares of about the same size, in the same order. None of them is empty.
pub fn share_out(parts: &[Part], into: usize) -> Vec<Vec<Part>> {
    let all: usize = parts.iter().map(|p| p.1.len()).sum();
    let into = into.clamp(1, all.max(1));
    let mut shares: Vec<Vec<Part>> = Vec::with_capacity(into);
    let (mut done, mut share) = (0, Vec::new());
    for (queue, part) in parts {
        let mut part = part.clone();
        while !part.is_empty() {
            let end = all * (shares.len() + 1) / into;
            let some = part.start..part.end.min(part.start + end - done);
            (done, part.start) = (done + some.len(), some.end);
            share.push((*queue, some));
            if done == end {
                shares.push(take(&mut share));
            }
        }
    }
    shares
}

/// Whether any thread can draw it: it has no bones, sprites or films, and all of its textures are there.
unsafe fn fits(p: &Packet, frame: u32, last: &mut (*mut core::ffi::c_void, bool)) -> bool {
    if p.item.fov != 0.0 || !matches!((*p.item.visual).kind, kind::PLAIN | kind::LEVELS | kind::TREE | kind::TREE_LEVELS) {
        return false;
    }
    if last.0 != p.textures {
        let list = p.textures.cast::<TextureList>();
        let plain = list.is_null() || {
            let (first, count) = (*list).stages();
            binding::all_plain(binding::list(first.cast(), count), frame)
        };
        *last = (p.textures, plain);
    }
    last.1
}

impl Queues {
    /// None if others can draw fewer than `least`. Then the scene has all of them, as before.
    pub unsafe fn take(s: *mut Scene, least: usize) -> Option<Queues> {
        let level = &mut (*(*s).own).level;
        if level.frame.queues[..2].iter().map(Vec::len).sum::<usize>() < least {
            return None;
        }
        let mut all = Queues { packets: [take(&mut level.frame.queues[0]), take(&mut level.frame.queues[1])], parts: Vec::new(), rest: Default::default() };
        let frame = *Scene::finder(s).frame;
        for (i, packets) in all.packets.iter_mut().enumerate() {
            if !packets.is_empty() && !core::mem::replace(&mut level.sorted[i], true) {
                sort_items::<128>(packets.as_mut_ptr().cast(), packets.len(), Order::State);
            }
            let (rest, mut last) = (&mut all.rest[i], (core::ptr::null_mut(), true));
            all.parts.extend(runs(packets, |p| unsafe { fits(p, frame, &mut last) }, |p| rest.push(*p)).into_iter().map(|run| (i, run)));
        }
        if all.count() < least {
            all.give_back(s);
            return None;
        }
        Some(all)
    }
    pub fn count(&self) -> usize {
        self.parts.iter().map(|p| p.1.len()).sum()
    }
    /// About the same for each of so many threads
    pub fn share_out(&self, into: usize) -> Vec<Vec<Part>> {
        share_out(&self.parts, into)
    }
    /// Has this thread draw some of them with a recorder. `drawing`: what is the same for all models, asked for on this thread while it
    /// records
    pub unsafe fn record(&self, s: *mut Scene, share: &[Part], by: &mut Recorder, onto: &Onto, from: &SeenFrom, drawing: unsafe fn() -> Drawing) -> Option<Recording> {
        by.record(onto, from, || super::draw::packets(s, &drawing(), share.iter().map(|(queue, some)| &self.packets[*queue][some.clone()])))
    }
    /// The scene has them as before.
    pub unsafe fn give_back(self, s: *mut Scene) {
        let level = &mut (*(*s).own).level;
        [level.frame.queues[0], level.frame.queues[1]] = self.packets;
    }
    /// The scene has all of them again, and draws them with `lists`: those of the shares that were asked for, in their order.
    /// None is one that nobody could draw.
    pub unsafe fn drawn(mut self, s: *mut Scene, shares: Vec<Vec<Part>>, lists: Vec<Option<Recording>>) {
        for (share, list) in shares.into_iter().zip(&lists) {
            if list.is_none() {
                for (queue, some) in share {
                    self.rest[queue].extend_from_slice(&self.packets[queue][some]);
                }
            }
        }
        (*(*s).own).level.drawn = Some(Drawn { lists: lists.into_iter().flatten().collect(), rest: take(&mut self.rest) });
        self.give_back(s);
    }
}

impl Scene {
    /// Nobody draws what others have written down for this scene.
    pub(in crate::graphics) unsafe fn forget_drawn(s: *mut Scene) {
        if let Some(own) = s.as_ref().and_then(|s| s.own.as_mut()) {
            own.level.drawn = None;
        }
    }
}
impl Drawn {
    /// Has the graphics card do it. What is left has to be drawn after that.
    pub(super) unsafe fn replay(&self) {
        for list in &self.lists {
            Renderer::game().replay(list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_is_left_out() {
        let mut other = Vec::new();
        assert_eq!(runs(&[1, 2, 0, 3, 0, 0, 4], |&n| n != 0, |&n| other.push(n)), [0..2, 3..4, 6..7]);
        assert_eq!(other, [0, 0, 0]);
        assert!(runs(&[0u8; 0], |_| true, |_| ()).is_empty());
    }
    #[test]
    fn everybody_gets_about_the_same() {
        let parts = [(0, 0..5), (0, 7..8), (1, 2..8)];
        assert_eq!(share_out(&parts, 1), [parts.to_vec()]);
        assert_eq!(share_out(&parts, 3), [vec![(0, 0..4)], vec![(0, 4..5), (0, 7..8), (1, 2..4)], vec![(1, 4..8)]]);
        for into in 1..20 {
            let shares = share_out(&parts, into);
            assert_eq!(shares.len(), into.min(12));
            let sizes: Vec<usize> = shares.iter().map(|s| s.iter().map(|p| p.1.len()).sum()).collect();
            assert!(sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= 1 && !sizes.contains(&0));
            // Each packet once, and in the same order
            let each = |p: &[Part]| p.iter().flat_map(|(queue, some)| some.clone().map(|i| (*queue, i))).collect::<Vec<_>>();
            assert_eq!(each(&shares.concat()), each(&parts));
        }
        assert!(share_out(&[], 4).is_empty());
    }
}
