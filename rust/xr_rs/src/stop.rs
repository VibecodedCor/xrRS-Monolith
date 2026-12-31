//! Leaves a piece of work at once when the game threw a C++ exception while it was asked.
//!
//! Scripts throw. The C++ code of the engine is then left at that point, and so must be the Rust
//! code. The exception itself waits on the C++ side (`Thrown` in `src/xrCDB/xr_rs_tape.h`), because
//! it must not come through Rust; the callback only reports it.
use core::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

struct Stopped;

/// Unwinds to [`until_thrown`]. A callback that C++ calls in between must use [`Kept`].
pub(crate) fn if_thrown(thrown: bool) {
    if thrown {
        resume_unwind(Box::new(Stopped));
    }
}

/// Runs `work` until its end or until the game throws.
pub(crate) fn until_thrown(work: impl FnOnce()) {
    if let Err(e) = catch_unwind(AssertUnwindSafe(work)) {
        if !e.is::<Stopped>() {
            resume_unwind(e); // a mistake in Rust, only seen in tests: in the game the hook of `ffi.rs` has ended it
        }
    }
}

/// Carries the unwinding over C++ code that called back.
#[derive(Default)]
pub(crate) struct Kept(Option<Box<dyn Any + Send>>);

impl Kept {
    /// For the callback: 0, which stops C++, if `work` was left.
    pub(crate) fn go_on(&mut self, work: impl FnOnce() -> bool) -> i32 {
        match catch_unwind(AssertUnwindSafe(work)) {
            Ok(go_on) => go_on.into(),
            Err(e) => {
                self.0 = Some(e);
                0
            }
        }
    }

    /// For whoever called C++, once that has returned.
    pub(crate) fn resume(self) {
        if let Some(e) = self.0 {
            resume_unwind(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_through_a_callback() {
        let mut steps = 0;
        until_thrown(|| {
            steps += 1;
            let mut kept = Kept::default();
            assert_eq!(kept.go_on(|| true), 1);
            assert_eq!(kept.go_on(|| { if_thrown(true); true }), 0);
            steps += 1;
            kept.resume();
            steps += 1;
        });
        assert_eq!(steps, 2);
        until_thrown(|| if_thrown(false));
    }
}
