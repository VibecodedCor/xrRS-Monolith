//! The recorder: an object that looks like the context of Direct3D 11, writes down what it is asked to do and hands it on.
//! Only with `-xr_rs_gpu_check`. Without it the game has the real one and nothing here runs.
//!
//! It works out from the calls what is bound ([`State`]), compares that with Direct3D before some of the draws, and counts
//! the calls that change nothing. A part of the renderer that moves to Rust gives [`compare`] the calls that it would
//! make, next to those that the C++ made.

use super::context::{Call, Functions, Object, WATCHED};
use super::state::{Effect, State};
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::Relaxed};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

/// A call with its arguments, as `context.rs` writes them down
#[derive(Clone, PartialEq, Debug)]
pub struct Made {
    pub call: Call,
    pub arguments: Vec<u64>,
}

const CALLS: usize = Call::ALL.len();
/// Before every so many draws Direct3D is asked what is bound. No number that the draws of a frame repeat with.
const DRAWS_BETWEEN: u32 = 61;
/// Frames of menus and loading pictures have fewer draws. They are not in the averages.
const DRAWS_OF_A_FRAME: u32 = 300;
const DETAILS: usize = 30;

#[derive(Clone)]
struct Counts {
    made: [u64; CALLS],
    same: [u64; CALLS],
    draws: u32,
}
const NONE: Counts = Counts { made: [0; CALLS], same: [0; CALLS], draws: 0 };

struct Recorder {
    state: State,
    /// Or Direct3D must be asked first
    known: bool,
    words: Vec<u64>,
    listening: Option<Vec<Made>>,
    frame: Counts,
    all: Counts,
    frames: u64,
    draws: u32,
    compared: u64,
    taken: BTreeMap<String, u64>,
    wrong: u64,
    details: Vec<String>,
    /// The only one that may call
    thread: Option<ThreadId>,
    other_threads: u64,
}

/// What C++ gets instead of the context. Begins with the table of functions, like every object of Direct3D.
#[repr(C)]
pub struct Watched {
    functions: *const Functions,
    pub real: Object,
    owners: AtomicU32,
    recorder: Mutex<Recorder>,
}

/// The game has one context. Never freed: the report comes after it is gone.
static ONLY: AtomicPtr<Watched> = AtomicPtr::new(core::ptr::null_mut());

fn draws(call: Call) -> bool {
    use Call::*;
    matches!(call, Draw | DrawIndexed | DrawInstanced | DrawIndexedInstanced | DrawAuto | DrawInstancedIndirect | DrawIndexedInstancedIndirect | Dispatch | DispatchIndirect)
}

impl Watched {
    fn recorder(&self) -> MutexGuard<'_, Recorder> {
        self.recorder.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn real_functions(&self) -> *const Functions {
        // SAFETY: a live object of Direct3D begins with its table
        unsafe { *(self.real as *const *const Functions) }
    }

    /// `write`: puts the arguments behind each other
    ///
    /// # Safety
    /// The context must be alive, and it must be the thread's turn to use it.
    pub unsafe fn note(&self, call: Call, write: impl FnOnce(&mut Vec<u64>)) {
        let mut guard = self.recorder();
        let r = &mut *guard;
        if *r.thread.get_or_insert_with(|| std::thread::current().id()) != std::thread::current().id() {
            r.other_threads += 1;
        }
        r.learn(self.real);
        if draws(call) {
            r.frame.draws += 1;
            r.draws += 1;
            if r.draws % DRAWS_BETWEEN == 0 {
                let real = State::read(self.real);
                r.found(&real);
                r.state = real;
            }
        }
        r.words.clear();
        write(&mut r.words);
        let effect = r.state.apply(call, &r.words);
        r.frame.made[call as usize] += 1;
        r.frame.same[call as usize] += (effect == Effect::Same) as u64;
        r.known = effect != Effect::Unknown;
        if let Some(list) = &mut r.listening {
            list.push(Made { call, arguments: r.words.clone() });
        }
    }
}

impl Recorder {
    unsafe fn learn(&mut self, real: Object) {
        if !self.known {
            self.state = State::read(real);
            self.known = true;
        }
    }
    fn found(&mut self, real: &State) {
        self.compared += 1;
        let d = self.state.compare(real);
        for x in d.taken {
            *self.taken.entry(x).or_insert(0) += 1;
        }
        self.wrong += d.wrong.len() as u64;
        for x in d.wrong {
            if self.details.len() < DETAILS {
                self.details.push(format!("frame {}, draw {}: {x}", self.frames, self.frame.draws));
            }
        }
    }
    fn end_frame(&mut self) {
        let frame = core::mem::replace(&mut self.frame, NONE);
        if frame.draws >= DRAWS_OF_A_FRAME {
            self.frames += 1;
            self.all.draws += frame.draws;
            for i in 0..CALLS {
                self.all.made[i] += frame.made[i];
                self.all.same[i] += frame.same[i];
            }
        }
    }

    fn report(&self, mut line: impl FnMut(&str)) {
        let n = self.frames.max(1) as f64;
        let (made, same) = (self.all.made.iter().sum::<u64>(), self.all.same.iter().sum::<u64>());
        line(&format!(
            "* xr_rs: calls to the graphics card: {} frames, {:.0} calls each, {:.0} of them bind what was bound already, {:.0} draws",
            self.frames, made as f64 / n, same as f64 / n, self.all.draws as f64 / n
        ));
        line(&format!(
            "{} xr_rs: calls to the graphics card: what is bound compared with Direct3D {} times, {} DIFFERENT",
            if self.wrong == 0 { "*" } else { "!" }, self.compared, self.wrong
        ));
        self.details.iter().for_each(|x| line(&format!("!   {x}")));
        if self.other_threads != 0 {
            line(&format!("! xr_rs: calls to the graphics card: {} calls from other threads", self.other_threads));
        }
        let mut order: Vec<usize> = (0..CALLS).filter(|&i| self.all.made[i] != 0).collect();
        order.sort_by_key(|&i| core::cmp::Reverse(self.all.made[i]));
        for i in order {
            line(&format!("* xr_rs:   {:<42} {:8.1} each frame, {:8.1} for nothing", Call::NAMES[i], self.all.made[i] as f64 / n, self.all.same[i] as f64 / n));
        }
        let mut taken: Vec<_> = self.taken.iter().collect();
        taken.sort_by_key(|x| core::cmp::Reverse(x.1));
        for (name, times) in taken.iter().take(DETAILS) {
            line(&format!("* xr_rs:   taken away by Direct3D itself: {name}, seen {times} times"));
        }
    }
}

/// Whether two lists of calls do the same, both beginning with `start` bound. Calls that bind what is bound already do not
/// count, so one side may leave them out. The first difference as text.
pub fn compare(start: &State, cpp: &[Made], rust: &[Made]) -> Result<(), String> {
    let mut sides = [(start.clone(), cpp.iter()), (start.clone(), rust.iter())];
    for number in 0.. {
        let next = sides.each_mut().map(|(state, calls)| calls.find(|m| state.apply(m.call, &m.arguments) != Effect::Same));
        match next {
            [None, None] => break,
            [a, b] if a != b => {
                let text = |m: Option<&Made>| m.map_or("nothing more".into(), |m| format!("{} {:x?}", m.call.name(), m.arguments));
                return Err(format!("call {number}: C++ {}, Rust {}", text(a), text(b)));
            }
            _ => {}
        }
    }
    Ok(())
}

/// From here on all calls are kept. What is bound now, for [`compare`]. `None` without a recorder.
///
/// # Safety
/// On the thread that may use the context.
pub unsafe fn listen() -> Option<State> {
    let w = ONLY.load(Relaxed).as_ref()?;
    let mut r = w.recorder();
    r.listening = Some(Vec::new());
    r.learn(w.real);
    Some(r.state.clone())
}
/// The calls since [`listen`]
pub fn heard() -> Vec<Made> {
    // SAFETY: never freed
    unsafe { ONLY.load(Relaxed).as_ref() }.and_then(|w| w.recorder().listening.take()).unwrap_or_default()
}

/// IUnknown, ID3D11DeviceChild, ID3D11DeviceContext, ID3D11DeviceContext1. The rest is not ours.
const OURS: [[u32; 4]; 4] = [
    [0x0000_0000, 0x0000_0000, 0x0000_00C0, 0x4600_0000],
    [0x1841_E5C8, 0x489B_16B0, 0xCF44_C8BC, 0xAEDE_D5B0],
    [0xC0BF_A96C, 0x44FB_E089, 0xF826_AF8E, 0xDA90_6179],
    [0xBB2C_6FAA, 0x4082_B5FB, 0x8B38_6B8E, 0xE190_FA8C],
];

pub unsafe extern "system" fn query_interface(this: Object, id: *const [u32; 4], to: *mut Object) -> i32 {
    let w = &*(this as *const Watched);
    if !to.is_null() && OURS.contains(&id.read_unaligned()) {
        add_ref(this);
        *to = this;
        return 0;
    }
    ((*w.real_functions()).QueryInterface)(w.real, id, to)
}
pub unsafe extern "system" fn add_ref(this: Object) -> u32 {
    (*(this as *const Watched)).owners.fetch_add(1, Relaxed) + 1
}
pub unsafe extern "system" fn release(this: Object) -> u32 {
    let w = &*(this as *const Watched);
    let left = w.owners.fetch_sub(1, Relaxed) - 1;
    if left == 0 {
        return ((*w.real_functions()).Release)(w.real);
    }
    left
}

/// Puts the recorder in front of a context and takes over the caller's share of it.
///
/// # Safety
/// `real` must be a live `ID3D11DeviceContext1`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_gpu_watch(real: Object) -> Object {
    let recorder = Recorder {
        state: State::default(), known: false, words: Vec::new(), listening: None, frame: NONE, all: NONE, frames: 0, draws: 0, compared: 0, taken: BTreeMap::new(), wrong: 0,
        details: Vec::new(), thread: None, other_threads: 0,
    };
    let w = Box::into_raw(Box::new(Watched { functions: &WATCHED, real, owners: AtomicU32::new(1), recorder: Mutex::new(recorder) }));
    ONLY.store(w, Relaxed);
    w.cast()
}
/// Somebody had the real context and may have bound anything: libraries, or Direct3D when it shows the picture.
/// `frame`: a frame has ended.
#[no_mangle]
pub extern "C" fn xr_rs_gpu_forget(frame: bool) {
    // SAFETY: never freed
    if let Some(w) = unsafe { ONLY.load(Relaxed).as_ref() } {
        let mut r = w.recorder();
        r.known = false;
        if frame {
            r.end_frame();
        }
    }
}
/// # Safety
/// `line` must take a text that ends with 0, and `to`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_gpu_report(line: unsafe extern "C" fn(*mut c_void, *const c_char), to: *mut c_void) {
    if let Some(w) = ONLY.load(Relaxed).as_ref() {
        w.recorder().report(|text| {
            if let Ok(text) = CString::new(text) {
                line(to, text.as_ptr());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(call: Call, arguments: &[u64]) -> Made {
        Made { call, arguments: arguments.to_vec() }
    }

    #[test]
    fn one_side_may_leave_out_what_is_bound_already() {
        let shader = made(Call::PSSetShader, &[5, 0]);
        let draw = made(Call::Draw, &[3, 0]);
        let long = [shader.clone(), draw.clone(), shader.clone(), draw.clone()];
        let short = [shader.clone(), draw.clone(), draw.clone()];
        assert_eq!(compare(&State::default(), &long, &short), Ok(()));
        assert!(compare(&State::default(), &long, &short[..2]).is_err());
        assert!(compare(&State::default(), &long, &[draw.clone(), draw.clone()]).is_err());
        // Not without what it began with
        let mut start = State::default();
        start.apply(shader.call, &shader.arguments);
        assert_eq!(compare(&start, &long, &[draw.clone(), draw]), Ok(()));
    }
}
