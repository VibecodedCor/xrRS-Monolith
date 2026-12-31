//! What belongs to anomalies: [`artefacts`] and [`detectors`], from `src/xrGame`. The anomalies are in [`crate::zones`].
//!
//! The objects, their particles, sounds and lights, the physics and the scripts stay in C++. The code here gets the numbers
//! it needs and says what is to happen. Mostly every question is a struct that C++ fills in, and the answer goes into the same
//! struct. [`whirlwinds`] belong to Rust, which tells C++
//! what to do. An [`artefact`] is Rust as a whole, with those that are [`lively`] and those [`turning`] into an anomaly.

pub mod artefact;
pub mod artefacts;
pub mod changers;
pub mod detectors;
pub mod ffi;
pub mod lively;
pub mod turning;
pub mod whirlwinds;

/// Defines a function for C++ for every question that is a struct with its own answer.
macro_rules! decide {
    ($($name:ident: $question:ty,)*) => {$(
        /// # Safety
        /// `question` must point to one that is filled in and that nothing else uses.
        #[no_mangle]
        pub unsafe extern "C" fn $name(question: *mut $question) {
            (*question).decide()
        }
    )*};
}
pub(crate) use decide;
