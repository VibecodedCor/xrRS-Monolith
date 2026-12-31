//! What the shader bus remembers: why a name was refused, who writes to old commands, when each pass ran, which
//! passes read the pictures of the engine, who holds the bits of the object masks, and the values of all who
//! share a lane. Port of the state of `src/xrEngine/shader_bus.cpp`. The lanes themselves are in
//! [`crate::shader_bus_lanes`], targets and passes in [`crate::shader_bus_specs`], the lock and what C++ calls in
//! [`crate::shader_bus_ffi`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::null;

use crate::shader_bus::{BITS_END, FIRST_BIT, Masks, next_nonce};
use crate::shader_bus_lanes::Lanes;
use crate::shader_bus_specs::Specs;

pub(crate) type Value = [f32; 4];
pub(crate) type Lane = u16;
/// A thing that is drawn. It is only told apart from others.
pub(crate) type Object = *const c_void;

/// How many refusals are remembered
const REFUSALS: usize = 64;
/// How many can share a lane
const WRITERS: usize = 256;

/// When a pass ran last, and what of that everybody has seen since the last frame
struct Clock {
    pass: CString,
    last: (Value, u32),
    seen: Option<(Value, u32)>,
}

/// One of those who share a lane
pub(crate) struct Writer {
    pub(crate) owner: CString,
    nonce: u16,
    value: Option<Value>,
}

/// The value that one of those who share a lane gave to an object
struct ObjectValue {
    lane: Lane,
    writer: usize,
    value: Value,
}

/// The bus, behind its lock
#[derive(Default)]
pub struct Bus {
    /// The oldest first. The reasons are texts of the engine that never go.
    refusals: VecDeque<(CString, *const c_char)>,
    /// Names in shaders that a line in the log was written about
    told: HashSet<CString>,
    /// Who wrote to a command that a lane should be used for
    old_commands: HashMap<CString, CString>,
    old_commands_told: HashSet<(CString, CString)>,
    clocks: Vec<Clock>,
    clock_frame: u32,
    /// How many passes read each of [`ENGINE_PICTURES`]
    readers: [u32; ENGINE_PICTURES.len()],
    pub(crate) masks: Masks,
    writers: HashMap<Lane, Vec<Writer>>,
    /// Shared lanes with a new value
    changed: VecDeque<Lane>,
    objects: HashMap<Object, Vec<ObjectValue>>,
    pub(crate) specs: Specs,
    pub(crate) lanes: Lanes,
    /// Lines for the log. They are written once the bus is unlocked.
    pub(crate) lines: Vec<CString>,
}

/// Pictures of the engine that are only drawn if a pass reads them. The order is that of the bits of
/// `ShaderBus::samples_cover`, then `XrRsBusReadIds` and `XrRsBusReadParticles`.
const ENGINE_PICTURES: [&[u8]; 5] = [
    b"bus_engine_cover_mask",
    b"bus_engine_cover_object_id",
    b"bus_engine_cover_layer",
    b"bus_engine_object_id",
    b"bus_engine_particle_mask",
];

/// The largest of each number, as `std::max` has it
fn most(values: impl Iterator<Item = Value>) -> Option<Value> {
    let max = |a: f32, b: f32| if a < b { b } else { a }; // of 0 and -0 the first
    values.reduce(|a, b| std::array::from_fn(|i| max(a[i], b[i])))
}

impl Bus {
    pub(crate) fn refused(&mut self, id: &CStr, reason: *const c_char) {
        self.refusals.retain(|(of, _)| **of != *id);
        if self.refusals.len() >= REFUSALS {
            self.refusals.pop_front();
        }
        self.refusals.push_back((id.into(), reason));
    }

    /// Somebody writes to an old command. True if the log should tell so.
    pub(crate) fn old_command(&mut self, command: &CStr, writer: &CStr, ready: bool) -> bool {
        if self.old_commands.get(command).is_some_and(|w| **w == *writer) {
            return false;
        }
        self.old_commands.insert(command.into(), writer.into());
        ready && self.old_commands_told.insert((command.into(), writer.into()))
    }

    pub(crate) fn pass_ran(&mut self, pass: &CStr, time: Value, frame: u32) {
        match self.clocks.iter_mut().find(|c| *c.pass == *pass) {
            Some(clock) => clock.last = (time, frame),
            None => self.clocks.push(Clock { pass: pass.into(), last: (time, frame), seen: None }),
        }
    }

    /// A pass that is registered again has not run yet.
    pub(crate) fn pass_new(&mut self, pass: &CStr) {
        self.clocks.retain(|c| *c.pass != *pass);
    }

    /// The bit of a token, or a free one. None: all are taken.
    pub(crate) fn room_for_mask(&self, token: u32) -> Option<usize> {
        let held = |by| (FIRST_BIT..BITS_END).find(|&bit| self.masks.tokens[bit] == by);
        (token != 0).then(|| held(token)).flatten().or_else(|| held(0))
    }

    /// The bit of a token that was not given back
    pub(crate) fn mask_bit(&self, token: u32) -> Option<usize> {
        self.masks.bit(token).filter(|bit| self.masks.parked & 1 << bit == 0)
    }

    pub(crate) fn writers(&self, lane: Lane) -> &[Writer] {
        self.writers.get(&lane).map_or(&[], |w| w)
    }

    pub(crate) fn writer(&self, lane: Lane, nonce: u16) -> Option<usize> {
        self.writers(lane).iter().position(|w| w.nonce == nonce)
    }

    /// The token's half of one who shares a lane, and if they are new. None: there are too many.
    pub(crate) fn join(&mut self, lane: Lane, owner: &CStr, random: &mut u32) -> Option<(u16, bool)> {
        let writers = self.writers.entry(lane).or_default();
        if let Some(known) = writers.iter().find(|w| *w.owner == *owner) {
            return Some((known.nonce, false));
        }
        if writers.len() >= WRITERS {
            return None;
        }
        let nonce = loop {
            let nonce = next_nonce(random);
            if writers.iter().all(|w| w.nonce != nonce) {
                break nonce;
            }
        };
        writers.push(Writer { owner: owner.into(), nonce, value: None });
        Some((nonce, true))
    }

    pub(crate) fn write(&mut self, lane: Lane, nonce: u16, value: Value) {
        let Some(at) = self.writer(lane, nonce) else { return };
        if let Some(writers) = self.writers.get_mut(&lane) {
            writers[at].value = Some(value);
        }
        if !self.changed.contains(&lane) {
            self.changed.push_back(lane);
        }
    }

    /// A value for one object, or None to take it back
    pub(crate) fn write_object(&mut self, lane: Lane, nonce: u16, object: Object, value: Option<Value>) {
        let Some(writer) = self.writer(lane, nonce) else { return };
        let values = self.objects.entry(object).or_default();
        let at = values.iter().position(|v| v.lane == lane && v.writer == writer);
        match (at, value) {
            (Some(at), Some(value)) => values[at].value = value,
            (None, Some(value)) => values.push(ObjectValue { lane, writer, value }),
            (Some(at), None) => drop(values.remove(at)),
            (None, None) => {}
        }
        if values.is_empty() {
            self.objects.remove(&object);
        }
    }

    fn of_object(&self, lane: Lane, object: Object) -> impl Iterator<Item = &ObjectValue> {
        self.objects.get(&object).into_iter().flatten().filter(move |v| v.lane == lane)
    }

    /// Who gave a value, to the lane or to an object
    pub(crate) fn given(&self, lane: Lane, object: Object, at: usize) -> Option<(&CStr, Value)> {
        let writers = self.writers(lane);
        if object.is_null() {
            writers.iter().filter_map(|w| Some((&*w.owner, w.value?))).nth(at)
        } else {
            self.of_object(lane, object).nth(at).map(|v| (&*writers[v.writer].owner, v.value))
        }
    }

    /// The last reason, null for none
    pub(crate) fn refusal(&self, id: &CStr) -> *const c_char {
        self.refusals.iter().find(|(of, _)| **of == *id).map_or(null(), |r| r.1)
    }

    /// Is this the first time that the log tells about this name?
    pub(crate) fn first_time(&mut self, name: &CStr) -> bool {
        self.told.insert(name.into())
    }

    /// Who wrote to an old command last
    pub(crate) fn old_writer(&self, command: &CStr) -> Option<&CStr> {
        self.old_commands.get(command).map(|w| &**w)
    }

    /// The time of the last run and how many frames ago it was
    pub(crate) fn pass_time(&self, pass: &CStr) -> Option<(Value, u32)> {
        let (time, frame) = self.clocks.iter().find(|c| *c.pass == *pass)?.seen?;
        Some((time, self.clock_frame.wrapping_sub(frame)))
    }

    /// Everybody sees the passes as they are now.
    pub(crate) fn passes_seen(&mut self, frame: u32) {
        self.clock_frame = frame;
        self.clocks.iter_mut().for_each(|c| c.seen = Some(c.last));
    }

    /// A pass that reads a picture comes or goes.
    pub(crate) fn reads(&mut self, picture: &CStr, comes: bool) {
        if let Some(at) = ENGINE_PICTURES.iter().position(|p| *p == picture.to_bytes()) {
            let count = &mut self.readers[at];
            *count = if comes { count.wrapping_add(1) } else { count.wrapping_sub(1) };
        }
    }

    /// Which pictures of the engine are read, as bits in the order of [`ENGINE_PICTURES`]
    pub(crate) fn read(&self) -> u32 {
        self.readers.iter().rev().fold(0, |all, &count| all << 1 | (count != 0) as u32)
    }

    /// Gives a bit to a token.
    pub(crate) fn take_mask(&mut self, bit: usize, token: u32) {
        self.masks.tokens[bit] = token;
        self.masks.parked &= !(1 << bit);
    }

    /// Gives the bit of a token back in the next frame. False if it has none any more.
    pub(crate) fn release_mask(&mut self, token: u32) -> bool {
        let bit = self.mask_bit(token);
        self.masks.parked |= bit.map_or(0, |bit| 1 << bit);
        bit.is_some()
    }

    /// Opens or closes one of the `XrRsBusWay` to the bit of a token. False if it has none any more.
    pub(crate) fn mask_way(&mut self, token: u32, way: u32, on: bool) -> bool {
        let (Some(bit), Some(ways)) = (self.mask_bit(token), self.masks.ways.get_mut(way as usize)) else { return false };
        if on { *ways |= 1 << bit } else { *ways &= !(1 << bit) }
        true
    }

    /// The largest of the values on a shared lane
    pub(crate) fn shared(&self, lane: Lane) -> Option<Value> {
        most(self.writers(lane).iter().filter_map(|w| w.value))
    }

    /// Takes the next shared lane with a new value from the list.
    pub(crate) fn next_changed(&mut self) -> Option<(Lane, Value)> {
        let next = self.changed.pop_front()?;
        Some((next, self.shared(next)?))
    }

    /// The largest of the values that an object got on a shared lane
    pub(crate) fn shared_object(&self, lane: Lane, object: Object) -> Option<Value> {
        most(self.of_object(lane, object).map(|v| v.value))
    }

    /// Forgets an object.
    pub(crate) fn object_gone(&mut self, object: Object) {
        self.objects.remove(&object);
    }
}

/// # Safety
/// `text` is null or ends with a 0.
pub(crate) unsafe fn text<'a>(text: *const c_char) -> &'a CStr {
    if text.is_null() { c"" } else { unsafe { CStr::from_ptr(text) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Object = 16 as Object;

    #[test]
    fn those_who_share_a_lane() {
        let (mut bus, mut random) = (Bus::default(), 7);
        let (one, new) = bus.join(3, c"one", &mut random).unwrap();
        let (two, _) = bus.join(3, c"two", &mut random).unwrap();
        assert!(new && one != two);
        assert_eq!(bus.join(3, c"one", &mut random), Some((one, false)));
        bus.write(3, one, [1.0, -2.0, 0.0, 0.0]);
        bus.write(3, two, [0.0, 5.0, 0.0, -1.0]);
        assert_eq!(bus.next_changed(), Some((3, [1.0, 5.0, 0.0, 0.0])));
        assert_eq!(bus.next_changed(), None);

        bus.write_object(3, two, HERE, Some([4.0; 4]));
        bus.write_object(3, one, HERE, Some([9.0; 4]));
        assert_eq!(bus.given(3, HERE, 0), Some((c"two", [4.0; 4])));
        bus.write_object(3, two, HERE, None);
        assert_eq!(bus.shared_object(3, HERE), Some([9.0; 4]));
        bus.write_object(3, one, HERE, None);
        assert!(bus.objects.is_empty());
        for i in 2..WRITERS {
            assert!(bus.join(3, &CString::new(i.to_string()).unwrap(), &mut random).is_some());
        }
        assert_eq!(bus.join(3, c"too many", &mut random), None);
    }

    #[test]
    fn the_first_of_two_zeros() {
        assert!(most([[0.0; 4], [-0.0; 4]].into_iter()).unwrap()[0].is_sign_positive());
        assert!(most([[-0.0; 4], [0.0; 4]].into_iter()).unwrap()[0].is_sign_negative());
    }

    #[test]
    fn refusals_and_old_commands() {
        let mut bus = Bus::default();
        for i in 0..=REFUSALS {
            bus.refused(&CString::new(i.to_string()).unwrap(), c"why".as_ptr());
        }
        let why = |bus: &Bus, id: &CStr| !bus.refusal(id).is_null();
        assert!(!why(&bus, c"0") && why(&bus, c"1") && why(&bus, c"64"));
        assert!(bus.old_command(c"r_x", c"a", true) && !bus.old_command(c"r_x", c"a", true) && bus.old_command(c"r_x", c"b", true));
        assert!(!bus.old_command(c"r_x", c"a", true) && !bus.old_command(c"r_y", c"a", false));
    }

    #[test]
    fn times_of_passes() {
        let mut bus = Bus::default();
        bus.pass_ran(c"blur", [1.0; 4], 5);
        assert_eq!(bus.pass_time(c"blur"), None);
        bus.passes_seen(7);
        bus.pass_ran(c"blur", [2.0; 4], 7);
        assert_eq!(bus.pass_time(c"blur"), Some(([1.0; 4], 2)));
    }

    #[test]
    fn bits_of_masks() {
        let mut bus = Bus::default();
        assert_eq!(bus.room_for_mask(0), Some(10));
        bus.take_mask(10, 5);
        assert_eq!((bus.room_for_mask(0), bus.room_for_mask(5)), (Some(11), Some(10)));
        assert!(bus.mask_way(5, 1, true) && bus.release_mask(5) && !bus.release_mask(5));
        assert!(!bus.mask_way(5, 1, true));
        assert_eq!((bus.masks.bit(5), bus.mask_bit(5)), (Some(10), None));
        bus.reads(c"bus_engine_object_id", true);
        assert_eq!(bus.read(), 8);
    }
}
