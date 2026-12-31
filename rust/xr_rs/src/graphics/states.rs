//! How things are drawn: which side of a triangle, how colours are blended, what depth and stencil
//! let through, how textures are filtered. Makes the descriptions for DirectX 11 out of the settings
//! of a shader, and finds what was made for the same description before. The objects themselves and what is
//! set now are in `gpu/dx11/drawing_states.rs`.
//!
//! X-Ray had this in `tss_def.cpp`, `dx10StateUtils.cpp`, `dxHashHelper.cpp` and `dx10StateCache*`. It found objects
//! with a CRC of the description, byte by byte, a walk through all of them, and asked the object for its description.

/// `D3D11_RASTERIZER_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rasterizer {
    pub fill: u32,
    pub cull: u32,
    pub front_counter_clockwise: u32,
    pub depth_bias: i32,
    pub depth_bias_clamp: f32,
    pub slope_scaled_depth_bias: f32,
    pub depth_clip: u32,
    pub scissor: u32,
    pub multisample: u32,
    pub antialiased_lines: u32,
}
/// `D3D11_DEPTH_STENCILOP_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Face {
    pub fail: u32,
    pub depth_fail: u32,
    pub pass: u32,
    pub func: u32,
}
/// `D3D11_DEPTH_STENCIL_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DepthStencil {
    pub depth: u32,
    pub depth_write: u32,
    pub depth_func: u32,
    pub stencil: u32,
    pub read_mask: u8,
    pub write_mask: u8,
    pub _unused: [u8; 2],
    pub front: Face,
    pub back: Face,
}
/// `D3D11_RENDER_TARGET_BLEND_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Target {
    pub enable: u32,
    pub src: u32,
    pub dest: u32,
    pub op: u32,
    pub src_alpha: u32,
    pub dest_alpha: u32,
    pub op_alpha: u32,
    pub write_mask: u8,
    pub _unused: [u8; 3],
}
/// `D3D11_BLEND_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blend {
    pub alpha_to_coverage: u32,
    pub independent: u32,
    pub targets: [Target; 8],
}
/// `D3D11_SAMPLER_DESC`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sampler {
    pub filter: u32,
    pub address: [u32; 3],
    pub mip_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: [f32; 4],
    pub min_lod: f32,
    pub max_lod: f32,
}

// Numbers of DirectX 11. Most are those of DirectX 9.
const CULL_NONE: u32 = 1;
const CULL_BACK: u32 = 3;
const FILL_WIREFRAME: u32 = 2;
const FILL_SOLID: u32 = 3;
const LESS: u32 = 2;
const ALWAYS: u32 = 8;
const NEVER: u32 = 1;
const KEEP: u32 = 1;
const BLEND_ZERO: u32 = 1;
const BLEND_ONE: u32 = 2;
const OP_ADD: u32 = 1;
const ADDRESS_CLAMP: u32 = 3;
const ADDRESS_BORDER: u32 = 4;
const FILTER_ANISOTROPIC: u32 = 0x55;
const FILTER_COMPARISON_ANISOTROPIC: u32 = 0xD5;

pub fn fill(v: u32) -> u32 {
    if v == 3 { FILL_SOLID } else { FILL_WIREFRAME }
}
pub fn cull(v: u32) -> u32 {
    if matches!(v, 1..=3) { v } else { CULL_NONE }
}
#[inline(always)]
pub fn func(v: u32) -> u32 {
    if matches!(v, 1..=8) { v } else { ALWAYS }
}
#[inline(always)]
fn stencil_op(v: u32) -> u32 {
    if matches!(v, 1..=8) { v } else { KEEP }
}
fn blend_arg(v: u32) -> u32 {
    if matches!(v, 1..=11 | 14..=17) { v } else { BLEND_ONE }
}
fn blend_op(v: u32) -> u32 {
    if matches!(v, 1..=5) { v } else { OP_ADD }
}
fn address(v: u32) -> u32 {
    if matches!(v, 1..=5) { v } else { ADDRESS_CLAMP }
}
/// What a factor for colours is called when it is one for alpha
#[inline(always)]
fn alpha_arg(v: u32) -> u32 {
    match v {
        3 => 5,
        4 => 6,
        9 => 7,
        10 => 8,
        16 => 18,
        17 => 19,
        _ => v,
    }
}

impl Face {
    /// All of it in one go
    #[inline(always)]
    fn number(self) -> u128 {
        self.fail as u128 | (self.depth_fail as u128) << 32 | (self.pass as u128) << 64 | (self.func as u128) << 96
    }
}
const ANY_FACE: Face = Face { fail: KEEP, depth_fail: KEEP, pass: KEEP, func: ALWAYS };

impl Rasterizer {
    pub fn usual(msaa: bool) -> Self {
        Self {
            fill: FILL_SOLID,
            cull: CULL_BACK,
            front_counter_clockwise: 0,
            depth_bias: 0,
            depth_bias_clamp: 0.0,
            slope_scaled_depth_bias: 0.0,
            depth_clip: 1,
            scissor: 0,
            multisample: msaa as u32,
            antialiased_lines: 0,
        }
    }
    pub fn of(settings: &[Setting], msaa: bool) -> Self {
        let mut d = Self::usual(msaa);
        for s in settings.iter().filter(|s| s.kind == RENDER) {
            match s.a {
                8 => d.fill = fill(s.b),
                22 => d.cull = cull(s.b),
                174 => d.scissor = s.b,
                _ => {}
            }
        }
        d
    }
}

impl DepthStencil {
    pub fn usual(msaa: bool) -> Self {
        let mask = if msaa { 0x7F } else { 0xFF };
        Self {
            depth: 1,
            depth_write: 1,
            depth_func: LESS,
            stencil: 1,
            read_mask: mask,
            write_mask: mask,
            _unused: [0; 2],
            front: ANY_FACE,
            back: ANY_FACE,
        }
    }
    pub fn of(settings: &[Setting], msaa: bool) -> Self {
        let mut d = Self::usual(msaa);
        for s in settings.iter().filter(|s| s.kind == RENDER) {
            match s.a {
                7 => d.depth = (s.b != 0) as u32,
                14 => d.depth_write = (s.b != 0) as u32,
                23 => d.depth_func = func(s.b),
                52 => d.stencil = (s.b != 0) as u32,
                53 => d.front.fail = stencil_op(s.b),
                54 => d.front.depth_fail = stencil_op(s.b),
                55 => d.front.pass = stencil_op(s.b),
                56 => d.front.func = func(s.b),
                58 => d.read_mask = s.b as u8,
                59 => d.write_mask = s.b as u8,
                186 => d.back.fail = stencil_op(s.b),
                187 => d.back.depth_fail = stencil_op(s.b),
                188 => d.back.pass = stencil_op(s.b),
                189 => d.back.func = func(s.b),
                _ => {}
            }
        }
        d
    }
}

impl Blend {
    pub fn usual() -> Self {
        Self {
            alpha_to_coverage: 0,
            independent: 0,
            targets: [Target {
                enable: 0,
                src: BLEND_ONE,
                dest: BLEND_ZERO,
                op: OP_ADD,
                src_alpha: BLEND_ONE,
                dest_alpha: BLEND_ZERO,
                op_alpha: OP_ADD,
                write_mask: 15,
                _unused: [0; 3],
            }; 8],
        }
    }
    pub fn of(settings: &[Setting]) -> Self {
        let mut d = Self::usual();
        // All targets get the same, but for what may be written
        let mut t = d.targets[0];
        for s in settings.iter().filter(|s| s.kind == RENDER) {
            match s.a {
                1024 => d.alpha_to_coverage = (s.b != 0) as u32,
                19 => t.src = blend_arg(s.b),
                20 => t.dest = blend_arg(s.b),
                27 => t.enable = (s.b != 0) as u32,
                171 => t.op = blend_op(s.b),
                207 => t.src_alpha = blend_arg(s.b),
                208 => t.dest_alpha = blend_arg(s.b),
                209 => t.op_alpha = blend_op(s.b),
                168 => d.targets[0].write_mask = s.b as u8,
                190..=192 => d.targets[s.a as usize - 189].write_mask = s.b as u8,
                _ => {}
            }
        }
        for to in &mut d.targets {
            *to = Target { write_mask: to.write_mask, ..t };
        }
        d
    }
}

const LINEAR_MIP: u32 = 0x01;
const LINEAR_MAG: u32 = 0x04;
const LINEAR_MIN: u32 = 0x10;
const ANISOTROPIC: u32 = 0x40;
const COMPARISON: u32 = 0x80;
/// `D3D_COMMONSHADER_SAMPLER_SLOT_COUNT`
pub const SAMPLERS: usize = 16;

impl Sampler {
    pub const USUAL: Self = Self {
        filter: LINEAR_MIP | LINEAR_MAG | LINEAR_MIN,
        address: [ADDRESS_CLAMP; 3],
        mip_bias: 0.0,
        max_anisotropy: 1,
        comparison: NEVER,
        border: [1.0; 4],
        min_lod: -f32::MAX,
        max_lod: f32::MAX,
    };
    /// Sets or clears the bit for how a texture is filtered when it is seen larger, smaller or between.
    fn filter(&mut self, bit: u32, on: bool) {
        self.filter = if on { self.filter | bit } else { self.filter & !bit };
    }
    fn set(&mut self, what: u32, v: u32) {
        match what {
            1..=3 => self.address[what as usize - 1] = address(v),
            4 => self.border = [16, 8, 0, 24].map(|shift| (v >> shift & 0xFF) as f32 / 255.0),
            // None or the nearest point, linear, or something C++ does not expect
            5..=7 if v <= 2 => self.filter([LINEAR_MAG, LINEAR_MIN, LINEAR_MIP][what as usize - 5], v == 2),
            8 => self.mip_bias = f32::from_bits(v),
            9 => self.max_lod = v as f32,
            10 => self.max_anisotropy = v,
            256 => self.filter(ANISOTROPIC, v != 0),
            257 => self.filter(COMPARISON, v != 0),
            258 => self.comparison = v,
            259 => self.min_lod = v as f32,
            _ => {}
        }
    }
    /// The samplers of one kind of shader, whose numbers start at `base`. Returns which are used, a bit each.
    pub fn all(settings: &[Setting], base: i32, to: &mut [Self; SAMPLERS]) -> u32 {
        *to = [Self::USUAL; SAMPLERS];
        let mut used = 0;
        for s in settings.iter().filter(|s| s.kind == SAMPLER) {
            let i = (s.a as i32).wrapping_sub(base);
            if (0..SAMPLERS as i32).contains(&i) {
                used |= 1 << i;
                to[i as usize].set(s.b, s.c);
            }
        }
        for d in to {
            if d.filter & ANISOTROPIC != 0 {
                d.filter |= LINEAR_MIP | LINEAR_MAG | LINEAR_MIN;
            }
            if d.min_lod > d.max_lod {
                d.max_lod = d.min_lod;
            }
        }
        used
    }
    pub fn anisotropic(filter: u32) -> bool {
        filter == FILTER_ANISOTROPIC || filter == FILTER_COMPARISON_ANISOTROPIC
    }
}

/// `SimulatorStates::State`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Setting {
    kind: u32,
    a: u32,
    b: u32,
    c: u32,
}
/// Of DirectX 9, the two that no object of DirectX 11 has
const STENCIL_REF: u32 = 57;
const ALPHA_REF: u32 = 24;
const RENDER: u32 = 0;
const SAMPLER: u32 = 2;

/// What the stencil is compared with, if the shader says, and the least alpha that is drawn
pub fn references(settings: &[Setting]) -> (Option<u32>, u32) {
    let (mut stencil, mut alpha) = (None, 0);
    for s in settings.iter().filter(|s| s.kind == RENDER) {
        match s.a {
            STENCIL_REF => stencil = Some(s.b),
            ALPHA_REF => alpha = s.b,
            _ => {}
        }
    }
    (stencil, alpha)
}

impl Setting {
    pub(super) fn render(a: u32, b: u32) -> Self {
        Self { kind: RENDER, a, b, c: 0 }
    }
    pub fn new(kind: u32, a: u32, b: u32, c: u32) -> Self {
        Self { kind, a, b, c }
    }
    /// All of it
    pub(super) fn numbers(&self) -> [u64; 2] {
        [u64::from(self.kind) | u64::from(self.a) << 32, u64::from(self.b) | u64::from(self.c) << 32]
    }
    /// Whether `new` replaces it
    fn is_for_the_same_as(&self, new: &Self) -> bool {
        self.kind == new.kind && self.a == new.a && (self.kind == RENDER || self.b == new.b)
    }
}

/// A description of `N` numbers of four bytes, some of them only partly used
pub trait Description<const N: usize>: Copy {
    /// The bits that make a difference
    const USED: [u32; N];
    /// Changes what has no effect to what DirectX makes of it, `ValidateState`
    fn tidy(&mut self);
}
impl Description<10> for Rasterizer {
    const USED: [u32; 10] = [!0; 10];
    fn tidy(&mut self) {}
}
impl Description<13> for DepthStencil {
    const USED: [u32; 13] = {
        let mut used = [!0; 13];
        used[4] = 0xFFFF;
        used
    };
    #[inline(always)]
    fn tidy(&mut self) {
        if self.depth == 0 {
            self.depth_write = 1;
            self.depth_func = LESS;
        }
        if self.stencil == 0 {
            self.read_mask = 0xFF;
            self.write_mask = 0xFF;
            self.front = ANY_FACE;
            self.back = ANY_FACE;
        }
    }
}
impl Description<66> for Blend {
    const USED: [u32; 66] = {
        let mut used = [!0; 66];
        let mut i = 0;
        while i < 8 {
            used[2 + i * 8 + 7] = 0xFF;
            i += 1;
        }
        used
    };
    #[inline(always)]
    fn tidy(&mut self) {
        if self.targets.iter().fold(0, |on, t| on | t.enable) == 0 {
            for t in &mut self.targets {
                *t = Target {
                    enable: t.enable,
                    src: BLEND_ONE,
                    dest: BLEND_ZERO,
                    op: OP_ADD,
                    src_alpha: BLEND_ONE,
                    dest_alpha: BLEND_ZERO,
                    op_alpha: OP_ADD,
                    write_mask: t.write_mask,
                    _unused: t._unused,
                };
            }
        } else {
            for t in &mut self.targets {
                t.src_alpha = alpha_arg(t.src_alpha);
                t.dest_alpha = alpha_arg(t.dest_alpha);
            }
        }
    }
}
impl Description<13> for Sampler {
    // How much sharper and how many samples is the same for all of them, and can change later
    const USED: [u32; 13] = {
        let mut used = [!0; 13];
        used[4] = 0;
        used[5] = 0;
        used
    };
    fn tidy(&mut self) {
        if self.address.iter().all(|&a| a != ADDRESS_BORDER) {
            self.border = [0.0; 4];
        }
        if !Self::anisotropic(self.filter) {
            self.max_anisotropy = 1;
        }
    }
}

/// The part of a description that makes a difference
#[inline(always)]
fn key<const N: usize, D: Description<N>>(d: &D) -> [u32; N] {
    const { assert!(size_of::<D>() == N * 4 && align_of::<D>() == 4) };
    // SAFETY: descriptions are made of numbers without gaps between them, which the assertion above
    // and the fields for the unused bytes make sure of.
    let words = unsafe { &*(d as *const D).cast::<[u32; N]>() };
    let mut key = [0; N];
    for i in 0..N {
        key[i] = words[i] & D::USED[i];
    }
    key
}

/// Four sums side by side, so that they do not wait for each other
#[inline(always)]
fn hash<const N: usize>(key: &[u32; N]) -> usize {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut sums = [1u64, 2, 3, 4];
    let mut add = |lane: usize, v: u64| sums[lane] = (sums[lane].rotate_left(23) ^ v).wrapping_mul(K);
    let mut chunks = key.chunks_exact(8);
    for c in &mut chunks {
        for lane in 0..4 {
            add(lane, c[lane * 2] as u64 | (c[lane * 2 + 1] as u64) << 32);
        }
    }
    for (lane, c) in chunks.remainder().chunks(2).enumerate() {
        add(lane, c[0] as u64 | (*c.get(1).unwrap_or(&0) as u64) << 32);
    }
    let all = sums[1..].iter().fold(sums[0], |all, &s| (all.rotate_left(23) ^ s).wrapping_mul(K));
    (all >> 32) as usize
}

/// What was made so far, by description
pub struct Table<const N: usize, T> {
    keys: Vec<[u32; N]>,
    values: Vec<T>,
    /// Numbers of values plus one, or 0. A power of two of them, never more than half full.
    slots: Vec<u32>,
}
impl<const N: usize, T: Copy> Table<N, T> {
    pub fn new() -> Self {
        Self { keys: Vec::new(), values: Vec::new(), slots: vec![0; 64] }
    }
    /// Its number, or the slot for it
    #[inline(always)]
    fn find(&self, key: &[u32; N]) -> Result<usize, usize> {
        let mut slot = hash(key) & (self.slots.len() - 1);
        loop {
            match self.slots[slot] {
                0 => return Err(slot),
                n if self.keys[n as usize - 1] == *key => return Ok(n as usize - 1),
                _ => slot = (slot + 1) & (self.slots.len() - 1),
            }
        }
    }
    /// Of a tidied description
    pub fn get<D: Description<N>>(&self, d: &D) -> Option<T> {
        self.find(&key(d)).ok().map(|i| self.values[i])
    }
    /// For a tidied description that is not there yet
    pub fn add<D: Description<N>>(&mut self, d: &D, value: T) {
        let key = key(d);
        let Err(slot) = self.find(&key) else { return };
        self.keys.push(key);
        self.values.push(value);
        self.slots[slot] = self.keys.len() as u32;
        if self.keys.len() * 2 > self.slots.len() {
            self.slots = vec![0; self.slots.len() * 2];
            for i in 0..self.keys.len() {
                if let Err(slot) = self.find(&self.keys[i]) {
                    self.slots[slot] = i as u32 + 1;
                }
            }
        }
    }
}

/// Adds a setting, instead of the one for the same thing if there is one
pub fn set(settings: &mut Vec<Setting>, new: Setting) {
    settings.retain(|s| !s.is_for_the_same_as(&new));
    settings.push(new);
}
/// The value of a render state, if it is set
fn render_state(settings: &[Setting], what: u32) -> Option<u32> {
    settings.iter().find(|s| s.kind == RENDER && s.a == what).map(|s| s.b)
}
/// `XrRsBlending`: what the passes that mods add want to know of how something is drawn
#[repr(C)]
#[derive(Debug, PartialEq)]
pub struct Blending {
    /// All of what is behind stays: a glow
    pub(super) additive: u32,
    /// What it adds: 1 all, 2 by its alpha, 0 something else
    pub(super) source: u32,
    /// Hides what is behind by its alpha
    pub(super) alpha: u32,
    /// Compares and writes depth
    pub(super) depth: u32,
}
impl Blending {
    pub(super) fn of(settings: &[Setting]) -> Self {
        let get = |what, usual| render_state(settings, what).unwrap_or(usual);
        const SOURCE_ALPHA: u32 = 5;
        const REST_ALPHA: u32 = 6;
        let blend = get(27, 0) != 0;
        let (from, to) = (get(19, BLEND_ONE), get(20, BLEND_ZERO));
        let additive = blend && to == BLEND_ONE;
        let source = match from {
            BLEND_ONE if additive => 1,
            SOURCE_ALPHA if additive => 2,
            _ => 0,
        };
        let depth = get(7, 1) != 0 && get(23, 4) != ALWAYS && get(14, 1) != 0;
        Self { additive: additive.into(), source, alpha: (blend && to == REST_ALPHA).into(), depth: depth.into() }
    }
}

impl DepthStencil {
    /// `CStateManager::SetStencil`, with numbers of DirectX 9. Returns whether the description changed.
    pub fn set_stencil(&mut self, enable: u32, compare: u32, read_mask: u32, write_mask: u32, fail: u32, pass: u32, depth_fail: u32) -> bool {
        let mut changed = self.stencil != enable;
        self.stencil = enable;
        if enable == 0 {
            return changed;
        }
        let face = Face { fail: stencil_op(fail), depth_fail: stencil_op(depth_fail), pass: stencil_op(pass), func: func(compare) };
        let masks = (read_mask as u8, write_mask as u8);
        let differ = (self.front.number() ^ face.number()) | (self.back.number() ^ face.number());
        changed |= differ != 0 || (self.read_mask, self.write_mask) != masks;
        self.front = face;
        self.back = face;
        (self.read_mask, self.write_mask) = masks;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_was_added() {
        let mut t = Table::<66, u32>::new();
        let mut d = Blend::usual();
        for i in 0..200u32 {
            d.targets[(i % 8) as usize].write_mask = i as u8;
            d.targets[3].src = i;
            t.add(&d, i);
            assert_eq!(t.get(&d), Some(i));
        }
        d.targets[3].src = 1000;
        assert_eq!(t.get(&d), None);
        // Bytes that are not used make no difference
        d.targets[3].src = 199;
        d.targets[0]._unused = [7; 3];
        assert_eq!(t.get(&d), Some(199));
    }

    #[test]
    fn a_replaced_setting_goes_to_the_end() {
        let s = Setting::new;
        let mut all = vec![s(0, 1, 5, 0), s(2, 1, 5, 0), s(0, 2, 6, 0)];
        set(&mut all, s(0, 1, 9, 0));
        assert!(all.len() == 3 && all[2].b == 9 && all[0].kind == 2 && all[1].a == 2);
        set(&mut all, s(2, 1, 6, 0));
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn a_glow_hides_nothing() {
        let blending = |all: &[(u32, u32)]| {
            let all: Vec<_> = all.iter().map(|&(what, value)| Setting::new(0, what, value, 0)).collect();
            let b = Blending::of(&all);
            (b.additive, b.source, b.alpha, b.depth)
        };
        assert_eq!(blending(&[]), (0, 0, 0, 1));
        assert_eq!(blending(&[(27, 1), (19, 5), (20, 2), (14, 0)]), (1, 2, 0, 0));
        assert_eq!(blending(&[(27, 1), (19, 5), (20, 6), (23, 8)]), (0, 0, 1, 0));
        assert_eq!(blending(&[(27, 0), (19, 2), (20, 2)]), (0, 0, 0, 1));
    }
}
