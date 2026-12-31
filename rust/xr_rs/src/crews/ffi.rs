//! For what is still C++, declared in `src/xrGame/xr_rs_crews.h`.

use super::{end, groups};
use crate::object::Object;
use crate::rules::ffi::exports;

exports! {
    fn xr_rs_crews_end() {
        end();
    }

    /// Who leads the squad, or null
    fn xr_rs_crew_leader(team: i32, squad: i32) -> Option<Object> {
        groups([team, squad, 0]).leader()
    }

}
