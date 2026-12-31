//! The rules of the shader bus, over which scripts give values, pictures and passes to shaders: which names are
//! allowed, when a pass, a target, a buffer or a readback is refused, how much memory targets take, and which
//! bits of the object masks are in use. Port of the rules of `src/xrEngine/shader_bus.cpp`. The lanes are in
//! [`crate::shader_bus_lanes`], the rest of what the bus remembers in [`crate::shader_bus_state`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::ffi::{CStr, c_char};

/// A text of C++, empty if there is none
///
/// # Safety
/// `text` is null or ends with a 0.
pub(crate) unsafe fn name<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() { b"" } else { unsafe { CStr::from_ptr(text) }.to_bytes() }
}

/// `bus_valid_id`: a small letter, then small letters, digits and `_`, 32 in all
pub(crate) fn valid_id(id: &[u8]) -> bool {
    id.len() <= 32
        && id.first().is_some_and(u8::is_ascii_lowercase)
        && id.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// `bus_reserved`: names that only the engine gives out
pub(crate) fn reserved(id: &[u8], target: bool) -> bool {
    target && matches!(id, b"heat" | b"scene" | b"albedo" | b"light") || id.starts_with(b"engine_") || id.starts_with(b"cvar_")
}

// ---- passes ----

const STAGE_GBUFFER: u32 = 1;
const STAGE_LIGHTING: u32 = 2;
const STAGE_SCENE: u32 = 3;
const STAGE_POST: u32 = 4;
const STAGES: u32 = 5;
const BLEND_NONE: u32 = 0;
const BLEND_ALPHA: u32 = 2;
const SIZE_FIXED: u32 = 3;

/// What `bus_pass_refusal` looks at in a `ShaderBus::pass_spec`: `XrRsBusPass`
#[repr(C)]
pub struct Pass {
    pub(crate) ps: *const c_char,
    pub(crate) cs: *const c_char,
    pub(crate) indirect: *const c_char,
    pub(crate) pingpong: *const c_char,
    pub(crate) outputs: [*const c_char; 4],
    pub(crate) output_count: u32,
    pub(crate) stage: u32,
    pub(crate) inputs: u32,
    /// How many textures a shader can have
    pub(crate) slots: u32,
    pub(crate) blend: u32,
    pub(crate) group: [u32; 2],
    pub(crate) grid_size: u32,
    pub(crate) grid: [u32; 2],
    pub(crate) runs: u32,
    pub(crate) rect: [f32; 4],
    pub(crate) has_grid: bool,
    /// An input has no name or no texture.
    pub(crate) empty_input: bool,
}

/// Why a pass is refused, in the order of `Pass::refusal`
pub(crate) const PASS_REASONS: [&CStr; 23] = [
    c"",
    c"a stage past post",
    c"it needs exactly one of ps and cs",
    c"it needs 1 to 4 outputs",
    c"an empty output",
    c"scene as an output, which is the only output of a scene or post pass",
    c"albedo as an output, which is the only output of a gbuffer pass",
    c"light as an output, which is the only output of a lighting pass and blends with add or alpha",
    c"heat as an output, which is the only output of a scene pass",
    c"more inputs than its shader stage has texture slots",
    c"an input with an empty name or texture",
    c"a blend other than none, add or alpha",
    c"a rect side outside 0 to 1",
    c"a rect, which only a pixel pass takes",
    c"a compute group side outside 1 to 1024",
    c"a grid, which only a compute pass takes",
    c"a grid side outside 1 to 4096",
    c"an indirect lane, which only a compute pass takes",
    c"an indirect lane beside a grid",
    c"an indirect lane that is also an output",
    c"runs outside 1 to 16",
    c"a pingpong target, which only a repeated pixel pass takes",
    c"a pingpong pass with other than one output or with a blend",
];

impl Pass {
    /// Which of [`PASS_REASONS`] a pass is refused for, 0 for none
    ///
    /// # Safety
    /// The names are null or end with a 0.
    pub(crate) unsafe fn refusal(&self) -> u32 {
        let [ps, cs, indirect, pingpong] = [self.ps, self.cs, self.indirect, self.pingpong].map(|n| unsafe { name(n) });
        let compute = !cs.is_empty();
        let count = self.output_count as usize;
        if self.stage >= STAGES {
            return 1;
        }
        if ps.is_empty() != compute {
            return 2;
        }
        if !(1..=self.outputs.len()).contains(&count) {
            return 3;
        }
        let outputs = self.outputs.map(|n| unsafe { name(n) });
        let outputs = &outputs[..count];
        // what the engine draws itself is the only output, and only of a pass at its time
        let alone = |stages: &[u32]| count == 1 && stages.contains(&self.stage);
        for &output in outputs {
            match output {
                b"" => return 4,
                b"scene" if !alone(&[STAGE_SCENE, STAGE_POST]) => return 5,
                b"albedo" if !alone(&[STAGE_GBUFFER]) => return 6,
                b"light" if !alone(&[STAGE_LIGHTING]) || self.blend == BLEND_NONE => return 7,
                b"heat" if !alone(&[STAGE_SCENE]) => return 8,
                _ => {}
            }
        }
        if self.inputs > self.slots {
            return 9;
        }
        if self.empty_input {
            return 10;
        }
        if self.blend > BLEND_ALPHA {
            return 11;
        }
        let [x, y, w, h] = self.rect;
        if ![x, y].iter().all(|&v| (0.0..1.0).contains(&v)) || ![w, h].iter().all(|&v| v > 0.0 && v <= 1.0) {
            return 12;
        }
        let within = |sides: [u32; 2], most| sides.iter().all(|side| (1..=most).contains(side));
        if compute && self.rect != [0.0, 0.0, 1.0, 1.0] {
            return 13;
        }
        if compute && !within(self.group, 1024) {
            return 14;
        }
        if self.has_grid && !compute {
            return 15;
        }
        if self.has_grid && self.grid_size == SIZE_FIXED && !within(self.grid, 4096) {
            return 16;
        }
        if !indirect.is_empty() {
            if !compute {
                return 17;
            }
            if self.has_grid {
                return 18;
            }
            if outputs.contains(&indirect) {
                return 19;
            }
        }
        if !(1..=16).contains(&self.runs) {
            return 20;
        }
        if !pingpong.is_empty() {
            if compute || self.runs < 2 {
                return 21;
            }
            if count != 1 || outputs[0] == pingpong || self.blend != BLEND_NONE {
                return 22;
            }
        }
        0
    }
}

// ---- targets ----

/// `target_extent`: the size of a target that follows the screen
pub fn extent(size: u32, screen: [u32; 2], fixed: [u32; 2]) -> [u32; 2] {
    let shift = match size {
        SIZE_FIXED => return fixed,
        1 => 1,
        2 => 2,
        _ => 0,
    };
    screen.map(|side| (side >> shift).max(1))
}

/// `target_texels`, with all smaller pictures down to one of a single texel if `mips`
pub(crate) fn texels([mut w, mut h]: [u32; 2], mips: bool) -> u32 {
    let mut all = w.wrapping_mul(h);
    while mips && (w > 1 || h > 1) {
        (w, h) = ((w >> 1).max(1), (h >> 1).max(1));
        all = all.wrapping_add(w.wrapping_mul(h));
    }
    all
}

/// `bus_target_bytes`. With `history` the picture of the last frame is kept as well.
pub fn target_bytes(size: [u32; 2], format: u32, history: bool, mips: bool) -> u64 {
    const TEXEL: [u64; 8] = [4, 4, 4, 4, 2, 4, 8, 16];
    texels(size, mips) as u64 * TEXEL.get(format as usize).copied().unwrap_or(0) * (1 + history as u64)
}

/// What is wrong with a target in `register_target`: its id, size, format or colour
pub(crate) fn target_refusal(id: &[u8], size: u32, fixed: [u32; 2], format: u32, clear: &[f32; 4]) -> u32 {
    if id.len() > 27 {
        1
    } else if size > SIZE_FIXED || size == SIZE_FIXED && !fixed.iter().all(|side| (1..=4096).contains(side)) {
        2
    } else if format >= 8 {
        3
    } else if !clear.iter().all(|v| v.is_finite()) {
        4
    } else {
        0
    }
}

// ---- object masks ----

pub(crate) const FIRST_BIT: usize = 10;
pub(crate) const BITS_END: usize = 24;

/// The bits of the object masks
#[derive(Default)]
pub struct Masks {
    /// Who holds each bit, 0 for nobody
    pub(crate) tokens: [u32; BITS_END],
    /// Bits that were given back and become free now
    pub(crate) parked: u32,
    /// Bits that are drawn on the layer, for hidden objects and for forward meshes
    pub(crate) ways: [u32; 3],
    pub(crate) live: u32,
    pub(crate) live_ways: [u32; 3],
}

impl Masks {
    /// `bus_mask_bit`: the bit that a token holds
    pub(crate) fn bit(&self, token: u32) -> Option<usize> {
        self.tokens.iter().skip(FIRST_BIT).position(|&t| t == token).map(|at| at + FIRST_BIT)
    }

    /// The part of `frame_latch` on them
    pub(crate) fn frame(&mut self) {
        self.live = 0;
        for (bit, token) in self.tokens.iter_mut().enumerate().skip(FIRST_BIT) {
            if self.parked & 1 << bit != 0 {
                *token = 0;
            }
            if *token != 0 {
                self.live |= 1 << bit;
            }
        }
        const ALL: u32 = (1 << BITS_END) - (1 << FIRST_BIT);
        let freed = self.parked & ALL;
        self.parked &= !freed;
        for (way, live) in self.ways.iter_mut().zip(&mut self.live_ways) {
            *way &= !freed;
            *live = *way & self.live;
        }
    }
}

/// `bus_next_nonce`: the number that tells the owners of a lane apart, never 0
pub(crate) fn next_nonce(state: &mut u32) -> u16 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    if *state as u16 != 0 { *state as u16 } else { 0xa5a5 }
}

// ---- readbacks and buffers ----

/// `set_readback`: 1 for a place outside of the picture, 2 for a wrong size
pub(crate) fn readback_refusal(x: f32, y: f32, w: u32, h: u32) -> u32 {
    if ![x, y].iter().all(|v| (0.0..=1.0).contains(v)) {
        1
    } else if ![w, h].iter().all(|side| (1..=32).contains(side)) {
        2
    } else {
        0
    }
}

/// `set_readback_rows`: 1 for a wrong count, 2 for a row that no buffer has
pub(crate) fn rows_refusal(first: u32, count: u32) -> u32 {
    if !(1..=32 * 32).contains(&count) { 1 } else if first >= 65536 { 2 } else { 0 }
}

/// `set_buffer`: 0 if the buffer grows, 1 for a wrong size, 2 if it is large enough already, 3 if all buffers
/// together would be too large. `all_bytes` is what they take now.
pub(crate) fn buffer_room(rows: u32, rows_now: u32, all_bytes: u32) -> u32 {
    const ROW: u32 = 16;
    if !(1..=65536).contains(&rows) {
        1
    } else if rows <= rows_now {
        2
    } else if all_bytes.wrapping_sub(rows_now.wrapping_mul(ROW)).wrapping_add(rows * ROW) > 16 << 20 {
        3
    } else {
        0
    }
}

/// `bus_fill_mask_objects`: how many rows a list of `count` objects and its length get
pub(crate) fn list_rows(count: u32) -> u32 {
    (count + 1).next_power_of_two().max(64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null;

    #[test]
    fn names() {
        assert!(valid_id(b"obj_tint2") && !valid_id(b"") && !valid_id(b"2x") && !valid_id(b"a-b") && !valid_id(b"aB"));
        assert!(valid_id(&[b'a'; 32]) && !valid_id(&[b'a'; 33]));
        assert!(reserved(b"cvar_x", false) && reserved(b"heat", true) && !reserved(b"heat", false) && !reserved(b"heats", true));
    }

    fn pass() -> Pass {
        Pass {
            ps: c"look".as_ptr(), cs: null(), indirect: null(), pingpong: null(), outputs: [c"mine".as_ptr(), null(), null(), null()],
            output_count: 1, stage: 4, inputs: 1, slots: 16, blend: 0, group: [8, 8], grid_size: 0, grid: [0, 0], runs: 1,
            rect: [0.0, 0.0, 1.0, 1.0], has_grid: false, empty_input: false,
        }
    }

    #[test]
    fn passes() {
        let refusal = |change: fn(&mut Pass)| {
            let mut p = pass();
            change(&mut p);
            unsafe { p.refusal() }
        };
        assert_eq!(refusal(|_| ()), 0);
        assert_eq!(refusal(|p| p.cs = p.ps), 2);
        assert_eq!(refusal(|p| p.outputs[0] = c"scene".as_ptr()), 0);
        assert_eq!(refusal(|p| (p.outputs[0], p.stage) = (c"light".as_ptr(), 2)), 7);
        assert_eq!(refusal(|p| p.rect[2] = f32::NAN), 12);
        assert_eq!(refusal(|p| p.pingpong = c"other".as_ptr()), 21);
        assert_eq!(refusal(|p| (p.pingpong, p.runs) = (c"mine".as_ptr(), 2)), 22);
    }

    #[test]
    fn targets() {
        assert_eq!(extent(2, [1920, 3], [7, 7]), [480, 1]);
        assert_eq!(texels([4, 2], true), 8 + 2 + 1);
        assert_eq!(target_bytes([10, 10], 7, true, false), 3200);
    }

    #[test]
    fn a_bit_becomes_free() {
        let mut m = Masks { parked: 1 << 10, ways: [3 << 10, 0, 1 << 11], ..Masks::default() };
        (m.tokens[10], m.tokens[11]) = (5, 6);
        m.frame();
        assert_eq!((m.tokens[10], m.live, m.parked, m.ways[0], m.live_ways), (0, 1 << 11, 0, 1 << 11, [1 << 11, 0, 1 << 11]));
        assert_eq!((m.bit(6), m.bit(5)), (Some(11), None));
    }

    #[test]
    fn buffers() {
        assert_eq!([(0, 0, 0), (5, 5, 80), (65536, 0, 16 << 20), (65536, 0, 15 << 20)].map(|(a, b, c)| buffer_room(a, b, c)), [1, 2, 3, 0]);
        assert_eq!([0, 63, 64, 65535].map(|n| list_rows(n)), [64, 64, 128, 65536]);
    }
}
