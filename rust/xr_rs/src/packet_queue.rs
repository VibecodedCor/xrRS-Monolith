//! Packets that wait for their turn: what the server has sent to the level, and the server's own events. Takes the
//! place of `INetQueue` of `src/xrNetServer/NET_Client.cpp` and `GameEventQueue` of `src/xrGame/game_sv_event_queue.cpp` (gone).
//!
//! Only what a packet holds is kept, not the 16 KB that it has room for. A packet has left the queue before anybody
//! looks at it, so whoever works it off may send, remove or take others. No lock is held meanwhile.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::net_packet::NetPacket;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What goes with a packet
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tag {
    /// How far it has been read
    read: u32,
    /// When it came
    received: u32,
    /// Of an event of the server
    kind: u32,
}

impl Tag {
    pub fn received(received: u32) -> Self {
        Self { received, ..Self::default() }
    }

    pub fn new(p: &NetPacket, kind: u32) -> Self {
        Self { read: p.r_pos, received: p.time_receive, kind }
    }
}

#[derive(Default)]
struct Waiting {
    packets: VecDeque<(Tag, Vec<u8>)>,
    /// Memory of packets that are done
    spare: Vec<Vec<u8>>,
}

#[derive(Default)]
pub struct PacketQueue(Mutex<Waiting>);

impl PacketQueue {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn push(&self, tag: Tag, packet: &[u8]) {
        let mut w = self.waiting();
        let mut own = w.spare.pop().unwrap_or_default();
        own.extend_from_slice(packet);
        w.packets.push_back((tag, own));
    }

    /// The oldest one, cut if there is no room for all of it. Nothing if none waits
    fn pop(&self, to: &mut [u8]) -> Option<(Tag, usize)> {
        const SPARE: usize = 64;
        let mut w = self.waiting();
        let (tag, mut packet) = w.packets.pop_front()?;
        let size = packet.len().min(to.len());
        to[..size].copy_from_slice(&packet[..size]);
        if w.spare.len() < SPARE {
            packet.clear();
            w.spare.push(packet);
        }
        Some((tag, size))
    }

    /// The oldest event as it was. Its kind
    pub fn pop_into(&self, p: &mut NetPacket) -> Option<u32> {
        let (tag, size) = self.pop(&mut p.data)?;
        (p.count, p.r_pos, p.time_receive) = (size as u32, tag.read, tag.received);
        Some(tag.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_out_as_it_went_in() {
        let q = PacketQueue::default();
        for round in 0..3u8 {
            for i in 0..100u8 {
                q.push(Tag { kind: i as u32, ..Tag::default() }, &vec![i ^ round; i as usize]);
            }
            let mut to = [0; 64];
            for i in 0..100u8 {
                let (tag, size) = q.pop(&mut to).unwrap();
                assert_eq!((tag.kind, size), (i as u32, i.min(64) as usize));
                assert!(to[..size].iter().all(|&b| b == i ^ round));
            }
            assert!(q.pop(&mut to).is_none());
        }
    }
}
