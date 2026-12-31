//! Keyboard and mouse: the devices, what is down, and which receiver is told what. Port of
//! `src/xrEngine/Xr_input.cpp`. This file has the rules, `input/devices.rs` DirectInput and the
//! functions of Windows, `input/owner.rs` the whole with its C interface. The receivers stay C++.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.
//!
//! A receiver may capture or release the input while it is told of an event, which handles new events
//! in the middle of the walk over the old ones. The state is therefore in cells of their own, and read again after
//! every event, as the C++ does it.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) mod devices;
pub mod owner;
pub(crate) mod receivers;

const DIK_TAB: usize = 0x0f;
const DIK_LMENU: usize = 0x38;
const DIK_F4: usize = 0x3e;
const DIK_RMENU: usize = 0xb8;
const DIK_PAUSE: u32 = 0xc5;
/// `MOUSE_1`: buttons of the mouse as keys
pub(crate) const FIRST_BUTTON: i32 = 0xed + 100;
/// Marks an event of the pause key that nobody is told of
const IGNORED: usize = 666;
const DOWN: u32 = 0x80;

/// `DIDEVICEOBJECTDATA`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Event {
    /// Key, button or axis
    pub what: u32,
    pub data: u32,
    pub time: u32,
    pub sequence: u32,
    pub mark: usize,
}

/// What a receiver is told.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    KeyPress,
    KeyRelease,
    KeyHold,
    ButtonPress,
    ButtonRelease,
    ButtonHold,
    Move,
    Wheel,
    Stop,
    Activate,
    Deactivate,
}

/// A number that only the main thread changes and every thread may read
#[derive(Default)]
pub struct Noted(AtomicU32);
impl Noted {
    pub fn get(&self) -> i32 {
        self.0.load(Relaxed) as i32
    }
    pub fn set(&self, to: i32) {
        self.0.store(to as u32, Relaxed);
    }
}

/// What is down and how the mouse moved
pub struct State {
    /// When an axis last moved
    pub moved: [Noted; 3],
    pub offsets: [Noted; 3],
    pub buttons: [Noted; 8],
    pub keys: [Noted; 256],
}

impl Default for State {
    fn default() -> Self {
        Self { moved: Default::default(), offsets: Default::default(), buttons: Default::default(), keys: [const { Noted(AtomicU32::new(0)) }; 256] }
    }
}

impl State {
    pub fn forget_buttons(&self) {
        self.buttons.iter().for_each(|b| b.set(0));
    }

    pub fn forget_moves(&self) {
        self.moved.iter().for_each(|m| m.set(0));
        self.offsets.iter().for_each(|o| o.set(0));
    }

    pub fn forget(&self) {
        self.forget_buttons();
        self.keys.iter().for_each(|k| k.set(0));
        self.forget_moves();
    }

    fn key(&self, key: usize) -> bool {
        self.keys[key].get() != 0
    }

    fn alt(&self) -> bool {
        self.key(DIK_RMENU) || self.key(DIK_LMENU)
    }

    /// The first half of `KeyUpdate`: notes which keys are down. A pause key that was pressed and
    /// released since the last frame stays down and its release is marked. True for Alt+F4.
    pub fn note_keys(&self, events: &mut [Event]) -> bool {
        let mut pause = false;
        for e in events {
            let down = e.data & DOWN;
            if e.what == DIK_PAUSE {
                pause |= down != 0;
                if pause && down == 0 {
                    e.mark = IGNORED;
                    continue;
                }
            }
            if let Some(key) = self.keys.get(e.what as usize) {
                key.set(down as i32);
            }
        }
        self.key(DIK_F4) && self.alt()
    }

    /// The second half: tells what was pressed and released and which keys are down. True if Tab was
    /// released while Alt is down.
    pub fn tell_keys(&self, events: &[Event], mut tell: impl FnMut(Kind, i32, i32)) -> bool {
        let mut alt_tab = false;
        for e in events.iter().filter(|e| e.mark != IGNORED) {
            if e.data & DOWN != 0 {
                tell(Kind::KeyPress, e.what as i32, 0);
            } else {
                tell(Kind::KeyRelease, e.what as i32, 0);
                alt_tab |= e.what as usize == DIK_TAB && self.alt();
            }
        }
        for key in 0..self.keys.len() {
            if self.key(key) {
                tell(Kind::KeyHold, key as i32, 0);
            }
        }
        alt_tab
    }

    /// `MouseUpdate`. `swapped`: Windows has the left and the right button swapped. An axis that has
    /// not moved for `stop_after` milliseconds has stopped.
    pub fn mouse(&self, events: &[Event], swapped: bool, now: u32, stop_after: u32, mut tell: impl FnMut(Kind, i32, i32)) {
        let before: [bool; 8] = core::array::from_fn(|i| self.buttons[i].get() != 0);
        let name = |button: usize| if swapped && button < 2 { 1 - button as i32 } else { button as i32 };
        self.offsets.iter().for_each(|o| o.set(0));
        for e in events {
            match e.what {
                0 | 4 | 8 => {
                    let axis = e.what as usize / 4;
                    self.offsets[axis].set(self.offsets[axis].get().wrapping_add(e.data as i32));
                    self.moved[axis].set(e.time as i32);
                }
                12..=19 => {
                    let button = e.what as usize - 12;
                    let down = e.data & DOWN != 0;
                    self.buttons[button].set(down as i32);
                    tell(if down { Kind::ButtonPress } else { Kind::ButtonRelease }, name(button), 0);
                }
                _ => {}
            }
        }
        for (button, before) in before.into_iter().enumerate() {
            if before && self.buttons[button].get() != 0 {
                tell(Kind::ButtonHold, name(button), 0);
            }
        }
        if !events.is_empty() {
            let (x, y) = (self.offsets[0].get(), self.offsets[1].get());
            if x != 0 || y != 0 {
                tell(Kind::Move, x, y);
            }
            let wheel = self.offsets[2].get();
            if wheel != 0 {
                tell(Kind::Wheel, wheel, 0);
            }
        } else {
            for axis in [1, 0] {
                let moved = self.moved[axis].get() as u32;
                if moved != 0 && now.wrapping_sub(moved) >= stop_after {
                    self.moved[axis].set(0);
                    tell(Kind::Stop, axis as i32 * 4, 0);
                }
            }
        }
    }

    /// `iGetAsyncKeyState`: is a key or a button of the mouse down? The C++ reads outside of its
    /// lists for numbers below 0.
    pub fn held(&self, key: i32, swapped: bool) -> bool {
        if (0..256).contains(&key) {
            return self.key(key as usize);
        }
        (0..8).contains(&(key.wrapping_sub(FIRST_BUTTON))) && self.button_held(key - FIRST_BUTTON, swapped)
    }

    /// `iGetAsyncBtnState`
    pub fn button_held(&self, button: i32, swapped: bool) -> bool {
        let button = if swapped && (button == 0 || button == 1) { 1 - button } else { button };
        self.buttons.get(button as usize).is_some_and(|b| b.get() != 0)
    }
}

/// `iRelease` of a receiver that is not the topmost: where the nearest one is
pub fn find_receiver(stack: &[usize], receiver: usize) -> Option<usize> {
    stack.iter().rposition(|&r| r == receiver)
}

/// `ReceiverBelow`
pub fn receiver_below(stack: &[usize], receiver: usize) -> Option<usize> {
    let above = stack.get(1..)?;
    find_receiver(above, receiver).map(|i| stack[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(what: u32, data: u32) -> Event {
        Event { what, data, time: 100, ..Default::default() }
    }

    #[test]
    fn pause_within_a_frame_stays_down() {
        let s = State::default();
        let mut events = [event(DIK_PAUSE, 0x80), event(DIK_PAUSE, 0), event(30, 0x80)];
        assert!(!s.note_keys(&mut events));
        let mut told = vec![];
        s.tell_keys(&events, |k, a, _| told.push((k, a)));
        assert_eq!(told, [(Kind::KeyPress, 0xc5), (Kind::KeyPress, 30), (Kind::KeyHold, 30), (Kind::KeyHold, 0xc5)]);
        assert!(s.held(30, false) && !s.held(-1, false) && !s.held(300, false));
        assert!(s.note_keys(&mut [event(DIK_F4 as u32, 0x80), event(DIK_LMENU as u32, 0x80)]));
    }

    #[test]
    fn mouse_moves_holds_and_stops() {
        let s = State::default();
        let run = |events: &[Event], now| {
            let mut told = vec![];
            s.mouse(events, true, now, 25, |k, a, b| told.push((k, a, b)));
            told
        };
        assert_eq!(run(&[event(0, 5), event(4, -3_i32 as u32), event(12, 0x80)], 100), [(Kind::ButtonPress, 1, 0), (Kind::Move, 5, -3)]);
        assert!(s.held(FIRST_BUTTON + 1, true) && !s.held(FIRST_BUTTON, true));
        assert_eq!(run(&[], 110), [(Kind::ButtonHold, 1, 0)]);
        assert_eq!(run(&[], 125), [(Kind::ButtonHold, 1, 0), (Kind::Stop, 4, 0), (Kind::Stop, 0, 0)]);
        assert_eq!(run(&[], 200), [(Kind::ButtonHold, 1, 0)]);
    }

    #[test]
    fn receivers() {
        assert_eq!(find_receiver(&[1, 2, 1, 3], 1), Some(2));
        assert_eq!(receiver_below(&[1, 2, 1, 3], 1), Some(2));
        assert_eq!(receiver_below(&[1, 2], 1), None);
        assert_eq!(receiver_below(&[], 1), None);
    }
}
