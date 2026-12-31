//! Small calculations of `src/xrCore` that have no other home. Vectors, matrices and packed
//! directions are in `crate::math`, numbers in few bits in `crate::net_packet`, clocks in `crate::frame_time`.
//!
//! - `cores`: what the processor looks like, and which of its cores the game should stay on
//! - `shader_files`: the files that a shader includes
//! - `shader_source`: the checksum of a shader with these files
//! - `start`: the command line, and how fast the clocks go
//! - here: names of classes and times in the statistics

pub mod cores;
pub mod ffi;
pub mod processor;
pub mod shader_files;
pub mod shader_source;
pub mod start;

/// `TEXT2CLSID`: up to eight characters, with spaces after a shorter name.
pub fn class_of(name: &[u8]) -> u64 {
    // `MK_CLSID` widens with the sign, so a character above 127 sets all the bits before it.
    (0..8).fold(0, |id, i| {
        let c = name.get(i).copied().unwrap_or(b' ') as i8;
        id | (c as i64 as u64) << (56 - 8 * i)
    })
}

/// `CLSID2TEXT`
pub fn name_of(class: u64) -> [u8; 8] {
    class.to_be_bytes()
}

/// `CStatTimer::FrameEnd`: goes up at once, and down slowly. In milliseconds.
pub fn shown_time(shown: f32, ticks: u64, ticks_per_second: u64) -> f32 {
    let time = 1000.0 * ((ticks as f64 / ticks_per_second as f64) as f32);
    if time > shown {
        time
    } else {
        0.99 * shown + 0.01 * time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_classes() {
        assert_eq!(class_of(b"W_BINOC"), u64::from_be_bytes(*b"W_BINOC "));
        assert_eq!(name_of(class_of(b"AI_STL_Sxx")), *b"AI_STL_S");
        assert_eq!(name_of(class_of(b"")), *b"        ");
        assert_eq!(class_of(b"AAAAAAA\x80"), 0xffff_ffff_ffff_ff80);
    }

    #[test]
    fn times_go_up_at_once() {
        assert_eq!(shown_time(1.0, 5, 1000), 5.0);
        assert!((shown_time(1.0, 0, 1000) - 0.99).abs() < 1e-6);
    }
}
