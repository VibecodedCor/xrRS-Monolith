//! What C++ and scripts ask of the machine gun on a stand: `src/xrGame/WeaponStatMgun.h`, keep it in step.

use super::{Gun, Stand};
use crate::object::Object;
use crate::rules::ffi::exports;
use crate::scripts::bind::offer::Answer;
use crate::scripts::lua::{lua, State, NUMBER, TABLE};
use crate::scripts::ask;
use core::ffi::c_int;

exports! {
}

/// A table for a script, with a number
struct Range(f32);

impl Answer for Range {
    unsafe fn give(self, l: *mut State) -> c_int {
        (lua().createtable)(l, 0, 1);
        (lua().pushstring)(l, c"range".as_ptr());
        (lua().pushnumber)(l, self.0.into());
        (lua().rawset)(l, -3);
        1
    }
}

/// `OverrideRangeFOV`
pub(crate) unsafe fn sees(gun: *mut Stand, who: Object, range: f32) -> f32 {
    let script = (&(*gun).names.sight).clone();
    if script.is_empty() {
        return range;
    }
    let mut sees = range;
    ask::with_answer(&script, ((*gun).me.object.for_scripts(), who.for_scripts(), Range(range)), |l| {
        let lua = lua();
        if (lua.kind)(l, -1) == TABLE {
            (lua.pushstring)(l, c"range".as_ptr());
            (lua.gettable)(l, -2);
            if (lua.kind)(l, -1) == NUMBER {
                sees = (lua.tonumber)(l, -1) as f32;
            }
            lua.pop(l, 1);
        }
    });
    sees
}
