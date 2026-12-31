//! The engine's events: named, with handlers that are called at once or in the next frame. Port of
//! `src/xrEngine/EventAPI.cpp`.
//!
//! A handler may do anything while it is called: attach and detach handlers, defer events, even run
//! a frame. So nothing is locked or borrowed during a call, and what it throws goes through here: what was signalled in that frame
//! is not signalled again.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_cpp::say;
use core::ffi::{c_void, CStr};
use std::ffi::CString;
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `IEventReceiver`: its table has only this.
pub type OnEvent = unsafe extern "C-unwind" fn(me: *mut c_void, event: *mut Event, a: u64, b: u64);

pub struct Event {
    /// In capital letters
    name: CString,
    handlers: Vec<*mut c_void>,
    refs: u32,
    /// How many walks over the handlers are under way. The event may go meanwhile.
    walks: u32,
}

#[derive(Clone, Copy)]
struct Deferred {
    /// Null once the event is gone
    event: *mut Event,
    a: u64,
    b: u64,
}

pub struct Events {
    all: Vec<*mut Event>,
    deferred: Vec<Deferred>,
}

// SAFETY: its events are only touched under the lock.
unsafe impl Send for Events {}

static EVENTS: Mutex<Events> = Mutex::new(Events { all: vec![], deferred: vec![] });

/// Never held while a handler is called
fn events() -> MutexGuard<'static, Events> {
    EVENTS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Events {
    fn create(&mut self, name: &[u8]) -> *mut Event {
        for &e in &self.all {
            let e = unsafe { &mut *e };
            if e.name.as_bytes().eq_ignore_ascii_case(name) {
                e.refs += 1;
                return e;
            }
        }
        let name = CString::new(name.to_ascii_uppercase()).unwrap_or_default();
        let e = Box::into_raw(Box::new(Event { name, handlers: vec![], refs: 1, walks: 0 }));
        self.all.push(e);
        e
    }

    /// Lets go of the event. True if nobody has it any more, so that it is gone.
    fn destroy(&mut self, event: *mut Event) -> bool {
        let e = unsafe { &mut *event };
        e.refs = e.refs.wrapping_sub(1);
        if e.refs != 0 {
            return false;
        }
        self.all.retain(|&other| other != event);
        for d in self.deferred.iter_mut().filter(|d| d.event == event) {
            d.event = ptr::null_mut(); // one that was signalled already
        }
        if e.walks == 0 {
            drop(unsafe { Box::from_raw(event) });
        }
        true
    }

    fn defer(&mut self, event: *mut Event, a: u64, b: u64) {
        unsafe { (*event).refs += 1 };
        self.deferred.push(Deferred { event, a, b });
    }

    /// Whether an event of that name waits, or is being signalled in this frame
    fn peek(&self, name: &[u8]) -> bool {
        self.deferred.iter().any(|d| !d.event.is_null() && unsafe { &*d.event }.name.as_bytes().eq_ignore_ascii_case(name))
    }
}

impl Event {
    fn attach(&mut self, handler: *mut c_void) {
        if !self.handlers.contains(&handler) {
            self.handlers.push(handler);
        }
    }
    fn detach(&mut self, handler: *mut c_void) {
        if let Some(i) = self.handlers.iter().position(|&h| h == handler) {
            self.handlers.remove(i);
        }
    }
}

/// The list may change during the walk, and each step looks at it as it is.
unsafe fn signal(event: *mut Event, a: u64, b: u64) {
    struct Walk(*mut Event);
    impl Drop for Walk {
        fn drop(&mut self) {
            let _all = events();
            // SAFETY: as long as somebody walks over it, it stays.
            unsafe {
                (*self.0).walks -= 1;
                if (*self.0).refs == 0 && (*self.0).walks == 0 {
                    drop(Box::from_raw(self.0));
                }
            }
        }
    }
    {
        let _all = events();
        (*event).walks += 1;
    }
    let _walk = Walk(event);
    let mut i = 0;
    while let Some(handler) = handler(event, i) {
        let on_event: OnEvent = **handler.cast::<*const OnEvent>();
        on_event(handler, event, a, b);
        i += 1;
    }
}

unsafe fn handler(event: *mut Event, i: usize) -> Option<*mut c_void> {
    let _all = events();
    (&(*event).handlers).get(i).copied()
}

/// Signals what was deferred, also what the handlers defer meanwhile.
///
/// # Safety
/// The handlers are there. Only the main thread does it.
pub unsafe fn frame() {
    struct Done(usize);
    impl Drop for Done {
        fn drop(&mut self) {
            // A frame inside this one may have taken all of them.
            let mut all = events();
            let done = self.0.min(all.deferred.len());
            all.deferred.drain(..done);
        }
    }
    struct One(Deferred, usize);
    impl Drop for One {
        fn drop(&mut self) {
            let mut all = events();
            if all.deferred.get(self.1).is_some_and(|now| now.event == self.0.event) {
                all.destroy(self.0.event);
            }
        }
    }
    let mut done = Done(0);
    let next = |i: usize| events().deferred.get(i).copied();
    while let Some(d) = next(done.0) {
        done.0 += 1;
        if !d.event.is_null() {
            let _one = One(d, done.0 - 1);
            signal(d.event, d.a, d.b);
        }
    }
}

/// `handler` is told of all events of this name from now on.
///
/// # Safety
/// It stays until [`detach`].
pub unsafe fn attach(name: &CStr, handler: *mut c_void) -> *mut Event {
    let mut all = events();
    let event = all.create(name.to_bytes());
    (*event).attach(handler);
    event
}
/// # Safety
/// `event` comes from [`attach`] with this handler.
pub unsafe fn detach(event: *mut Event, handler: *mut c_void) {
    let mut all = events();
    (*event).detach(handler);
    all.destroy(event);
}
/// Signals it in the next frame, or in this one if the events are signalled just now.
pub fn defer(name: &CStr, a: u64, b: u64) {
    let mut all = events();
    let event = all.create(name.to_bytes());
    all.defer(event, a, b);
    all.destroy(event);
}
/// Whether an event of that name waits, or is being signalled in this frame
pub fn waits(name: &CStr) -> bool {
    events().peek(name.to_bytes())
}
/// Those that somebody still has, for the log
pub fn dump() {
    let mut lines: Vec<_> = events().all.iter().map(|&e| unsafe { ((*e).name.clone(), (*e).refs) }).collect();
    lines.sort();
    for (name, refs) in lines {
        say([format!("* [{refs}] ").as_bytes(), name.as_bytes()].concat());
    }
}

// ---- C interface, see src/xrEngine/EventAPI.h ----
//
// SAFETY of all: names are texts, handlers and events as said above.
#[allow(clippy::missing_safety_doc)]
mod ffi {
    

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_cpp::Told;

    static LOG: Mutex<Vec<(usize, u64)>> = Mutex::new(vec![]);
    static ALL: [Told<OnEvent>; 6] = [const { Told::new(&(on_event as OnEvent)) }; 6];

    fn handler(i: usize) -> *mut c_void {
        ALL[i].object() as *mut c_void
    }
    unsafe extern "C-unwind" fn on_event(me: *mut c_void, event: *mut Event, a: u64, _: u64) {
        let i = (0..6).find(|&i| handler(i) == me).unwrap();
        LOG.lock().unwrap().push((i, a));
        match i {
            1 => (*event).detach(me), // the next one is passed over
            4 if a < 3 => defer(c"level:START", a + 1, 0),
            5 => std::panic::resume_unwind(Box::new(())),
            _ => {}
        }
    }
    fn log() -> Vec<(usize, u64)> {
        core::mem::take(&mut LOG.lock().unwrap())
    }

    #[test]
    fn events_go_to_their_handlers() {
        unsafe {
            let e = attach(c"Level:Start", handler(1));
            for h in [2, 3, 4] {
                assert_eq!(e, attach(c"LEVEL:start", handler(h)));
            }
            defer(c"level:start", 1, 0);
            assert!(waits(c"level:START") && !waits(c"level"));
            frame(); // the fourth defers it twice more
            assert_eq!(log(), [(1, 1), (3, 1), (4, 1), (2, 2), (3, 2), (4, 2), (2, 3), (3, 3), (4, 3)]);
            assert!(!waits(c"level:start"));

            // One that throws: the next frame goes on behind it.
            let bad = attach(c"bad", handler(5));
            defer(c"bad", 0, 0);
            defer(c"level:start", 9, 0);
            assert!(std::panic::catch_unwind(|| frame()).is_err());
            assert!(!waits(c"bad") && waits(c"level:start"));
            assert_eq!(log(), [(5, 0)]);
            frame();
            assert_eq!(log(), [(2, 9), (3, 9), (4, 9)]);

            detach(bad, handler(5));
            for h in 1..5 {
                detach(e, handler(h));
            }
            assert!(events().all.is_empty() && events().deferred.is_empty());
        }
    }
}
