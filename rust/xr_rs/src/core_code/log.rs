//! The log, `xrLogger` in `src/xrCore/log.cpp`: what the threads of the game
//! say waits here until the log's own thread takes it apart into lines,
//! writes them to the file and shows them to the console and the statistics.
//!
//! The C++ puts the text together (`vsnprintf`) and opens and closes the
//! file. All other state is here.
//!
//! # Two locks
//!
//! `waiting` is held only while a text is put into the queue or the queue is
//! taken, never while something of the game is called. So saying something
//! never waits for the disk.
//!
//! `printing` belongs to the thread that prints a line, and it may take it
//! once more: what listens to the log may say something itself, and when the
//! game crashes while it prints, the same thread goes on to print the
//! report. That is why no borrow of the state may live while a function of
//! the game runs, and why a line is taken out of the queue before it is
//! printed. The lock is let go after every line.
//!
//! # Differences from the C++
//!
//! * A wake that came while the thread was about to sleep got lost there, and
//!   the text waited for the next one.
//! * A line of more than 4095 bytes stopped the game with "String Buffer
//!   Overflow". Here all of it goes into the file, and the listeners, which
//!   may copy it into a buffer of that size, get its start.
//! * Asked to put the file on the disk while the game crashes, it does so at
//!   once. It did that only with the next line, and lines said just before
//!   the crash could get lost.
//! * A text said before the log exists waits for it, instead of a crash.

use core::cell::RefCell;
use core::ffi::c_char;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Gets each line, which ends with a zero.
pub type Listener = unsafe extern "C-unwind" fn(line: *const c_char);

/// The file. Both functions are called by one thread at a time.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct File {
    pub write: unsafe extern "C-unwind" fn(bytes: *const u8, len: u32),
    pub flush: unsafe extern "C-unwind" fn(),
}

/// How many lines wait for a file at most; older ones are forgotten.
const EARLY: usize = 512;
/// What a listener gets of a line at most.
const SHOWN: usize = 4095;

#[derive(Default)]
struct Waiting {
    /// Texts, each with a zero behind it.
    texts: Vec<u8>,
    woken: bool,
    closed: bool,
    /// The log's thread has left.
    left: bool,
}

struct Printing {
    /// Taken from `Waiting::texts`, and how much of it is printed.
    batch: Vec<u8>,
    at: usize,
    early: VecDeque<Vec<u8>>,
    file: Option<File>,
    listeners: Vec<Listener>,
}

pub struct Log {
    waiting: Mutex<Waiting>,
    wake: Condvar,
    leave: Condvar,
    owned: Mutex<bool>,
    free: Condvar,
    /// The thread that prints, 0 for none, and how often it took the lock.
    owner: AtomicUsize,
    depth: AtomicUsize,
    /// Only for the thread that owns `printing`.
    state: RefCell<Printing>,
    immediate: AtomicBool,
    flush: AtomicBool,
}

// SAFETY: `state` is only used by the thread that owns the lock, see `Turn`.
unsafe impl Sync for Log {}

/// While it lives this thread prints.
struct Turn<'a>(&'a Log);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A number for this thread that is not 0.
fn this_thread() -> usize {
    thread_local!(static PLACE: u8 = const { 0 });
    PLACE.with(|p| core::ptr::from_ref(p) as usize)
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if self.0.depth.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.0.owner.store(0, Ordering::Relaxed);
            *lock(&self.0.owned) = false;
            self.0.free.notify_one();
        }
    }
}

impl Log {
    pub const fn new() -> Self {
        Log {
            waiting: Mutex::new(Waiting { texts: vec![], woken: false, closed: false, left: false }),
            wake: Condvar::new(),
            leave: Condvar::new(),
            owned: Mutex::new(false),
            free: Condvar::new(),
            owner: AtomicUsize::new(0),
            depth: AtomicUsize::new(0),
            state: RefCell::new(Printing { batch: vec![], at: 0, early: VecDeque::new(), file: None, listeners: vec![] }),
            immediate: AtomicBool::new(false),
            flush: AtomicBool::new(false),
        }
    }

    fn turn(&self) -> Turn<'_> {
        let me = this_thread();
        // Only this thread can have written its own number.
        if self.owner.load(Ordering::Relaxed) != me {
            let mut owned = lock(&self.owned);
            while *owned {
                owned = self.free.wait(owned).unwrap_or_else(PoisonError::into_inner);
            }
            *owned = true;
            self.owner.store(me, Ordering::Relaxed);
        }
        self.depth.fetch_add(1, Ordering::Relaxed);
        Turn(self)
    }

    /// `time` is put in front of the text, but behind its `mark`, the first
    /// letter if that gives the line a color in the console.
    pub fn say(&self, text: &[u8], time: Option<&[u8]>, has_mark: bool) {
        let mut w = lock(&self.waiting);
        if w.closed {
            return;
        }
        let mut text = text;
        if let Some(time) = time {
            if let (true, Some((mark, rest))) = (has_mark, text.split_first()) {
                w.texts.extend_from_slice(&[*mark, b' ']);
                text = rest;
            }
            w.texts.push(b'[');
            w.texts.extend_from_slice(time);
            w.texts.extend_from_slice(b"] ");
        }
        w.texts.extend_from_slice(text);
        w.texts.push(0);
        self.go_on(w);
    }

    /// Has all that waits printed: by the log's thread, or right here when
    /// the game is about to end.
    fn go_on(&self, mut waiting: MutexGuard<'_, Waiting>) {
        if self.immediate.load(Ordering::SeqCst) {
            drop(waiting);
            self.print_all();
        } else if !waiting.woken {
            waiting.woken = true;
            drop(waiting);
            self.wake.notify_one();
        }
    }

    pub fn print_at_once(&self, on: bool) {
        self.immediate.store(on, Ordering::SeqCst);
    }

    /// The file is to be on the disk soon.
    pub fn flush(&self) {
        self.flush.store(true, Ordering::SeqCst);
        self.go_on(lock(&self.waiting));
        if self.immediate.load(Ordering::SeqCst) {
            self.flush_file();
        }
    }

    pub fn open(&self, file: File) {
        let _turn = self.turn();
        self.state.borrow_mut().file = Some(file);
    }

    pub fn listen(&self, f: Listener) {
        let _turn = self.turn();
        self.state.borrow_mut().listeners.push(f);
    }

    /// When this returns, `f` runs no more on another thread.
    pub fn no_longer_listen(&self, f: Listener) {
        let _turn = self.turn();
        self.state.borrow_mut().listeners.retain(|g| *g as usize != f as usize);
    }

    /// The next line that waits, with a zero behind it.
    fn next_line(&self) -> Option<Vec<u8>> {
        let mut s = self.state.borrow_mut();
        let s = &mut *s;
        loop {
            if s.at >= s.batch.len() {
                s.batch.clear();
                s.at = 0;
                core::mem::swap(&mut s.batch, &mut lock(&self.waiting).texts);
                if s.batch.is_empty() {
                    return None;
                }
            }
            let rest = &s.batch[s.at..];
            let n = rest.iter().position(|&c| c == b'\n' || c == 0).expect("a text ends with a zero");
            s.at += n + 1;
            // An empty text has no lines, and nothing comes after the last end of a line.
            if n != 0 || rest[n] == b'\n' {
                let mut line = Vec::with_capacity(n + 2);
                line.extend_from_slice(&rest[..n]);
                line.push(0);
                return Some(line);
            }
        }
    }

    /// Prints one line. False if there was none.
    fn print_line(&self) -> bool {
        let _turn = self.turn();
        let Some(mut line) = self.next_line() else { return false };
        let len = line.len() - 1;
        let file = self.state.borrow().file;
        if let Some(file) = file {
            let mut out = vec![];
            for early in self.state.borrow_mut().early.drain(..) {
                out.extend_from_slice(&early);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(&line[..len]);
            out.extend_from_slice(b"\r\n");
            // SAFETY: the C++ gave functions that may be called at any time.
            unsafe { (file.write)(out.as_ptr(), out.len() as u32) };
            if self.immediate.load(Ordering::SeqCst) {
                unsafe { (file.flush)() };
            }
        } else {
            let mut s = self.state.borrow_mut();
            if s.early.len() == EARLY {
                s.early.pop_front();
            }
            s.early.push_back(line[..len].to_vec());
        }
        if len > SHOWN {
            line.truncate(SHOWN);
            line.push(0);
        }
        // A listener may add or take away one.
        let mut i = 0;
        loop {
            // Not in one with the call: the borrow would last until after it.
            let f = self.state.borrow().listeners.get(i).copied();
            let Some(f) = f else { break };
            // SAFETY: it listens until it is taken away.
            unsafe { f(line.as_ptr().cast()) };
            i += 1;
        }
        true
    }

    fn print_all(&self) {
        while self.print_line() {}
    }

    fn flush_file(&self) {
        let _turn = self.turn();
        let file = self.state.borrow().file;
        if let Some(file) = file {
            // SAFETY: as in print_line.
            unsafe { (file.flush)() };
        }
    }

    /// What the log's thread does until the log is closed.
    pub fn run(&self) {
        loop {
            let mut w = lock(&self.waiting);
            while !w.woken {
                w = self.wake.wait(w).unwrap_or_else(PoisonError::into_inner);
            }
            w.woken = false;
            let closed = w.closed;
            drop(w);
            self.print_all();
            if self.flush.swap(false, Ordering::SeqCst) {
                self.flush_file();
            }
            if closed {
                lock(&self.waiting).left = true;
                self.leave.notify_all();
                return;
            }
        }
    }

    /// Prints what still waits and takes nothing more. After it the file is
    /// used no more. `has_thread`: somebody is in [`Log::run`], or will be.
    pub fn close(&self, has_thread: bool) {
        self.say(b"[xrLogger] InternalCloseLog called, terminating thread", None, false);
        let mut w = lock(&self.waiting);
        if w.closed {
            return;
        }
        w.closed = true;
        w.woken = true;
        self.wake.notify_one();
        let end = Instant::now() + Duration::from_secs(10);
        while has_thread && !w.left {
            let Some(left) = end.checked_duration_since(Instant::now()) else { break };
            w = self.leave.wait_timeout(w, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        drop(w);
        self.print_all();
        self.flush_file();
        let _turn = self.turn();
        self.state.borrow_mut().file = None;
    }
}

impl Default for Log {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    fn lines(log: &Log) -> Vec<String> {
        let mut all = vec![];
        while let Some(line) = log.next_line() {
            all.push(String::from_utf8_lossy(&line[..line.len() - 1]).into_owned());
        }
        all
    }

    #[test]
    fn takes_texts_apart() {
        let log = Log::new();
        log.say(b"", None, false);
        log.say(b"a\n\nb\n", None, false);
        log.say(b"\n", None, false);
        assert_eq!(lines(&log), ["a", "", "b", ""]);
    }

    #[test]
    fn puts_the_time_behind_the_mark() {
        let log = Log::new();
        log.say(b"!text", Some(b"1:2"), true);
        log.say(b"text", Some(b"1:2"), false);
        log.say(b"", Some(b"1:2"), false);
        assert_eq!(lines(&log), ["! [1:2] text", "[1:2] text", "[1:2] "]);
    }

    #[test]
    fn keeps_the_last_early_lines_and_says_nothing_after_the_end() {
        static WRITTEN: Mutex<Vec<u8>> = Mutex::new(vec![]);
        static FLUSHED: AtomicU32 = AtomicU32::new(0);
        unsafe extern "C-unwind" fn write(bytes: *const u8, len: u32) {
            WRITTEN.lock().unwrap().extend_from_slice(unsafe { core::slice::from_raw_parts(bytes, len as usize) });
        }
        unsafe extern "C-unwind" fn flush() {
            FLUSHED.fetch_add(1, Ordering::Relaxed);
        }
        let log = Log::new();
        log.print_at_once(true);
        for i in 0..EARLY + 2 {
            log.say(i.to_string().as_bytes(), None, false);
        }
        log.open(File { write, flush });
        log.say(b"now", None, false);
        assert_eq!(FLUSHED.load(Ordering::Relaxed), 1);
        log.close(false);
        log.say(b"too late", None, false);
        let text = String::from_utf8(WRITTEN.lock().unwrap().clone()).unwrap();
        let all: Vec<_> = text.split_terminator("\r\n").collect();
        assert_eq!((all[0], all[EARLY - 1], all[EARLY]), ("2", "513", "now"));
        assert_eq!(all.len(), EARLY + 2);
    }
}
