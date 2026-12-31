//! Which kind of game a name means, and back. Port of two rules of `src/xrGame/GamePersistent.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, c_char};

/// `ParseStringToGameType`: a bit for each kind of game, 0 for none
pub(crate) fn game_type(name: &[u8]) -> u32 {
    match name {
        b"single" => 1,
        b"deathmatch" | b"dm" => 2,
        b"teamdeathmatch" | b"tdm" => 4,
        b"artefacthunt" | b"ah" => 8,
        b"capturetheartefact" | b"cta" => 16,
        b"dominationzone" => 32,
        b"teamdominationzone" => 64,
        _ => 0,
    }
}

/// `GameTypeToString`
fn game_type_name(kind: u32) -> &'static CStr {
    match kind {
        1 => c"single",
        2 => c"deathmatch",
        4 => c"teamdeathmatch",
        8 => c"artefacthunt",
        16 => c"capturetheartefact",
        32 => c"dominationzone",
        64 => c"teamdominationzone",
        _ => c"---",
    }
}

// ---- for C++ ----

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(game_type(b"tdm"), 4);
        for kind in (0..7).map(|bit| 1 << bit) {
            assert_eq!(game_type(game_type_name(kind).to_bytes()), kind);
        }
        assert_eq!(game_type_name(0), c"---");
    }
}
