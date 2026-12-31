//! Grass: which squares of ground are kept ready around the camera, the blades on them, which of those are seen, and what the
//! graphics card is told about them. What `DetailManager*.cpp` in `src/Layers/xrRender` had for it.
//!
//! The ground is divided into squares of 2 m, called slots. A square grid of them around the camera
//! is unpacked: every slot gets its blades from a few numbers in `level.details`, always the same
//! ones, because the random numbers start from the slot's position.

use super::detail_wind::{Swing, Wave, Wind};
use super::hom::{Hom, Seen};
use super::settings::{
    flags, ps_current_detail_height, ps_r__detail_hom_groups, ps_r__ssaDISCARD_exp, ps_r__ssaDISCARD_fade_k, ps_ssfx_terrain_grass_align, ps_ssfx_terrain_grass_slope, psDeviceFlags2, ps_r2_ls_flags_ext, r_ssaDISCARD,
};
use crate::cdb::{ray_tri, Hit, LevelModel, OPT_FULL_TEST};
use crate::frustum::{Frustum, P_BOTTOM, P_FAR, P_LEFT, P_RIGHT, P_TOP};
use crate::math::random::Shared;
use crate::math::scalar::{i_ceil, i_floor, pow, similar};
use crate::math::{Box3, Matrix, Plane, Random, Sphere, Vec3, Vec4, EPS, EPS_L, PI_MUL_2};
use core::arch::x86_64::*;
use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// `dm_slot_size`, in metres.
const SLOT_SIZE: f32 = 2.0;
/// `dm_cache1_count`: slots along one side of a cell. Whole cells are tested first.
const CELL: usize = 4;
/// `dm_obj_in_slot`: kinds of grass in a slot.
const KINDS: usize = 4;
/// `DetailSlot::ID_Empty`
const NO_KIND: u32 = 0x3FFF;
/// `dm_max_decompress`: slots unpacked in one frame.
const UNPACK: usize = 7;

// ---- the level's data --------------------------------------------------------------------

/// `DetailSlot`: a slot as it is stored.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Packed {
    /// Two kinds of 14 bits and `c_dir`; two kinds and `c_hemi`; height of the ground (12 bits, 20
    /// cm), height of the slot (8 bits, 10 cm) and a colour.
    words: [u32; 3],
    /// For each kind how dense it grows in the four corners, 4 bits each.
    corners: [u16; KINDS],
}

/// A value from 0 to 15 as 0 to 1.
fn quarter_byte(v: u32) -> f32 {
    v as f32 / 15.0
}

impl Packed {
    fn kind(&self, i: usize) -> u32 {
        self.words[i / 2] >> (i % 2 * 14) & NO_KIND
    }
    fn sun(&self) -> f32 {
        quarter_byte(self.words[0] >> 28)
    }
    fn sky(&self) -> f32 {
        quarter_byte(self.words[1] >> 28)
    }
    fn ground(&self) -> f32 {
        (self.words[2] & 0xFFF) as f32 * 0.2 - 200.0
    }
    fn height(&self) -> f32 {
        (self.words[2] >> 12 & 0xFF) as f32 * 0.1
    }
    fn density(&self, kind: usize) -> [f32; 4] {
        [0, 4, 8, 12].map(|bit| 255.0 * (self.corners[kind] >> bit & 15) as f32 / 15.0)
    }
}

/// `DetailSlot_v3`: the older format, with 6 bits for a kind.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PackedV3 {
    words: [u32; 2],
    corners: [u16; KINDS],
}

/// `expand_v3`
fn expand(s: &PackedV3) -> Packed {
    let kind = |bits: u32| if bits & 0x3F == 0x3F { NO_KIND } else { bits & 0x3F };
    let [a, b] = s.words;
    let kinds = [a >> 20, a >> 26, b, b >> 6].map(kind);
    Packed {
        words: [
            kinds[0] | kinds[1] << 14 | (b >> 12 & 15) << 28,
            kinds[2] | kinds[3] << 14 | (b >> 16 & 15) << 28,
            (a & 0xFFFFF) | (b >> 20) << 20,
        ],
        corners: s.corners,
    }
}

/// `bwdithermap(2)`: the thresholds, from 0 to 253, that turn a density into yes or no.
fn dither_table() -> [[i32; 16]; 16] {
    const MAGIC: [[i32; 4]; 4] = [[0, 14, 3, 13], [11, 5, 8, 6], [12, 2, 15, 1], [7, 9, 4, 10]];
    let fact = (255.0f32 - 1.0) / 16.0;
    let mut table = [[0; 16]; 16];
    for (row, line) in table.iter_mut().enumerate() {
        for (col, out) in line.iter_mut().enumerate() {
            let coarse = MAGIC[row % 4][col % 4] as f32 * fact;
            let fine = MAGIC[row / 4][col / 4] as f64 / 16.0 * fact as f64;
            *out = (0.5 + coarse as f64 + fine) as i32;
        }
    }
    table
}

/// `IRender_DetailModel`: one kind of grass.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Kind {
    pub bounds: Box3,
    pub radius: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    /// `DO_NO_WAVING`
    pub stiff: u32,
}

// ---- what is kept ------------------------------------------------------------------------

/// `CDetailManager::SlotItem`: one blade, or bush.
struct Blade {
    hpb: Vec3,
    scale: f32,
    pos: Vec3,
    normal: Vec3,
    /// Of the sky. Below 0 in places without sun.
    hemi: f32,
    /// Which of the three lists it is drawn from: still, first wave, second wave.
    wave: u8,
    /// As it is drawn, from when it was last put into a list
    scale_drawn: f32,
    /// How far its slot was then, squared
    distance: f32,
}

/// The blades of one kind in a slot.
struct Part {
    kind: u32,
    blades: Vec<Blade>,
    /// Those to draw, for each wave
    shown: [Vec<u32>; 3],
}

/// `CDetailManager::Slot`
struct Slot {
    /// Nothing grows there.
    empty: bool,
    /// `stPending`: waits to be unpacked.
    pending: bool,
    /// After this frame its lists of blades to draw are made again.
    frame: u32,
    x: i32,
    z: i32,
    seen: Seen,
    parts: [Part; KINDS],
}

/// `CacheSlot1`: a square of slots that are looked at together.
#[derive(Clone)]
struct Cell {
    /// Slots of it in which something grows
    count: u32,
    bounds: Box3,
    sphere: Sphere,
    /// Something of it shows for sure until this frame, `next_hom_test`.
    shows_until: u32,
    /// The latest frame until which one of its slots keeps its lists, `last_cached_frame`
    kept_until: u32,
}

/// `VisibleSlotList`: what is drawn of one kind.
#[derive(Clone, Default)]
struct List {
    /// The slot, and which of its parts
    parts: Vec<(u32, u32)>,
    blades: u32,
}

/// `DetailHeader`: which part of the ground the level has slots for.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Field {
    pub offs_x: i32,
    pub offs_z: i32,
    pub size_x: u32,
    pub size_z: u32,
}

/// What does not change while the level is there.
struct Ground {
    field: Field,
    packed: Vec<Packed>,
    kinds: Vec<Kind>,
    dither: [[i32; 16]; 16],
    /// `dm_size`: from the middle of the grid to its edge.
    half: i32,
    /// `dm_cache_line`, `dm_cache1_line`
    line: usize,
    cell_line: usize,
    /// `dm_fade`: how far grass is seen.
    range: f32,
    /// Metres between blades.
    density: f32,
    random: &'static Shared,
}

/// `CDetailManager`
struct State {
    ground: Ground,
    slots: Vec<Slot>,
    /// `cache`: which slot is at each place of the grid. The first row is the farthest north.
    grid: Vec<u32>,
    cells: Vec<Cell>,
    /// `cache_task`: slots that wait to be unpacked.
    tasks: Vec<u32>,
    /// The slot in the middle.
    x: i32,
    z: i32,
    /// `m_frame_calc`: when it was last looked for.
    frame: u32,
    /// `m_visibles`: for each wave and kind
    lists: [Vec<List>; 3],
    /// In view, and which planes to ask for its slots. Kept for its memory.
    in_view: Vec<(usize, u32)>,
}

/// One thread looks for grass while others may draw.
pub struct Grass {
    state: Mutex<State>,
    wind: Mutex<Wind>,
    /// `m_frame_rendered`
    drawn: AtomicU32,
}

/// `XrRsGrassFrame`: what the game has to say for each frame.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Frame {
    pub(super) level: *const LevelModel,
    pub(super) hom: *const Hom<'static>,
    /// Whether grass goes through a material.
    pub(super) passable: unsafe extern "C" fn(material: u32) -> bool,
    /// `mFullTransform_saved`
    pub(super) xform: Matrix,
    /// `vCameraPosition_saved`
    pub(super) eye: Vec3,
    pub(super) number: u32,
    /// `pOutdoorSector`. If there is one, grass only grows there.
    pub(super) outdoor: u32,
}
/// With what the player set
struct Look<'a> {
    frame: &'a Frame,
    /// How steep the ground may be.
    slope: f32,
    /// Blades stand upright on the ground, not straight up.
    align: i32,
    height: f32,
    /// Smaller blades are not drawn; from `size_full` times that size on all are.
    size_min: f32,
    size_full: f32,
    size_power: f32,
    /// Blades do not get smaller with the distance.
    no_scale: u32,
    /// All that waits is unpacked at once, and what is seen is chosen anew for each picture.
    fast: bool,
    /// Slots that something hides together are left out together.
    groups: bool,
}
impl core::ops::Deref for Look<'_> {
    type Target = Frame;
    fn deref(&self) -> &Frame {
        self.frame
    }
}
impl<'a> Look<'a> {
    fn new(frame: &'a Frame) -> Self {
        Look {
            frame,
            slope: ps_ssfx_terrain_grass_slope.get(),
            align: ps_ssfx_terrain_grass_align.get(),
            height: ps_current_detail_height.get(),
            size_min: r_ssaDISCARD.get(),
            size_full: ps_r__ssaDISCARD_fade_k.get(),
            size_power: ps_r__ssaDISCARD_exp.get(),
            no_scale: psDeviceFlags2.get() & flags::rsNoScale,
            fast: ps_r2_ls_flags_ext.get() & flags::R2FLAGEXT_FAST_DETAILS_UPDATE != 0,
            groups: ps_r__detail_hom_groups.get() != 0,
        }
    }
}

// ---- the grid ----------------------------------------------------------------------------

impl Ground {
    /// `QueryDB`. The kinds are `None` outside the level.
    fn packed(&self, x: i32, z: i32) -> (Packed, [u32; KINDS]) {
        let f = &self.field;
        let (x, z) = (x.wrapping_add(f.offs_x), z.wrapping_add(f.offs_z));
        if x >= 0 && x < f.size_x as i32 && z >= 0 && z < f.size_z as i32 {
            let packed = self.packed[z as usize * f.size_x as usize + x as usize];
            (packed, [0, 1, 2, 3].map(|i| packed.kind(i)))
        } else {
            (Packed::default(), [NO_KIND; KINDS])
        }
    }
}

impl State {
    fn new(ground: Ground) -> State {
        let nowhere = Seen {
            sphere: Sphere { p: Vec3::ZERO, r: 0.0 },
            bounds: Box3::new(Vec3::ZERO, Vec3::ZERO),
            hom_frame: 0,
            hom_tested: 0,
            skip_marker: false,
        };
        let part = || Part { kind: NO_KIND, blades: Vec::new(), shown: Default::default() };
        let slot = || Slot { empty: true, pending: false, frame: 0, x: 0, z: 0, seen: nowhere, parts: core::array::from_fn(|_| part()) };
        let count = ground.line * ground.line;
        let mut state = State {
            slots: core::iter::repeat_with(slot).take(count).collect(),
            grid: (0..count as u32).collect(),
            // Not measured before the camera has moved
            cells: vec![Cell { count: 0, bounds: Box3::EMPTY, sphere: nowhere.sphere, shows_until: 0, kept_until: 0 }; ground.cell_line * ground.cell_line],
            tasks: Vec::with_capacity(count),
            x: 0,
            z: 0,
            frame: 0,
            lists: [0; 3].map(|_| vec![List::default(); ground.kinds.len()]),
            in_view: Vec::new(),
            ground,
        };
        for z in 0..state.ground.line {
            for x in 0..state.ground.line {
                state.enter(x, z);
            }
        }
        state
    }

    /// `cache_Task`: another slot is now at this place of the grid, and has to be unpacked.
    fn enter(&mut self, gx: usize, gz: usize) {
        let line = self.ground.line;
        let number = self.grid[gz * line + gx];
        let x = self.x - self.ground.half + gx as i32;
        let z = self.z - self.ground.half + (line as i32 - 1 - gz as i32);
        let (packed, kinds) = self.ground.packed(x, z);
        let slot = &mut self.slots[number as usize];
        slot.empty = kinds.iter().all(|&k| k == NO_KIND);
        (slot.x, slot.z) = (x, z);

        let min = Vec3::new(x as f32 * SLOT_SIZE, packed.ground(), z as f32 * SLOT_SIZE);
        let top = packed.ground() + packed.height();
        let max = Vec3::new(min.x + SLOT_SIZE, top, min.z + SLOT_SIZE);
        slot.seen.bounds = Box3 { min: min.sub_s(EPS_L), max: max.add_s(EPS_L) };

        for (part, kind) in slot.parts.iter_mut().zip(kinds) {
            part.kind = kind;
            part.blades.clear();
            part.shown.iter_mut().for_each(Vec::clear);
        }
        if !core::mem::replace(&mut slot.pending, true) {
            self.tasks.push(number);
        }
    }

    /// Moves the grid until the camera is in the middle. The slots that fall off one side come in
    /// again on the other.
    fn follow(&mut self, x: i32, z: i32) {
        let line = self.ground.line;
        while self.x != x {
            let right = x > self.x;
            self.x += if right { 1 } else { -1 };
            for row in 0..line {
                let slots = &mut self.grid[row * line..][..line];
                let place = if right {
                    slots.rotate_left(1);
                    line - 1
                } else {
                    slots.rotate_right(1);
                    0
                };
                self.enter(place, row);
            }
        }
        while self.z != z {
            let up = z > self.z;
            self.z += if up { 1 } else { -1 };
            let last = if up {
                self.grid.rotate_right(line);
                0
            } else {
                self.grid.rotate_left(line);
                line - 1
            };
            for x in 0..line {
                self.enter(x, last);
            }
        }
    }

    /// `cache_Update`: moves the grid and unpacks some slots, the nearest first.
    fn update(&mut self, frame: &Look, x: i32, z: i32) {
        let moved = (self.x, self.z) != (x, z);
        self.follow(x, z);

        let State { ground, slots, tasks, .. } = self;
        let mut unpack = |number: u32| ground.unpack(frame, &mut slots[number as usize]);
        // Everything is new, or the player does not want to wait.
        let all = !tasks.is_empty() && (frame.fast || tasks.len() == ground.line * ground.line);
        let mut done = [0; UNPACK];
        let mut count = 0;
        if all {
            while let Some(number) = tasks.pop() {
                unpack(number);
            }
        } else {
            for _ in 0..UNPACK {
                let (mut best, mut best_dist) = (0, f32::MAX);
                for (i, &number) in tasks.iter().enumerate() {
                    let dist = frame.eye.distance_to_sqr(slots[number as usize].seen.bounds.center());
                    if dist < best_dist {
                        (best, best_dist) = (i, dist);
                    }
                }
                if tasks.is_empty() {
                    break;
                }
                let number = tasks.remove(best);
                ground.unpack(frame, &mut slots[number as usize]);
                done[count] = number;
                count += 1;
            }
        }

        if moved || all {
            for cell in 0..self.cells.len() {
                self.measure(cell);
            }
        } else {
            // Blades can reach out of their slot, so its cell gets another size, also when the camera stands still.
            let mut cells = done.map(|number| self.cell_of(number));
            cells[count..].fill(None);
            for i in 0..count {
                if let Some(cell) = cells[i].filter(|_| !cells[..i].contains(&cells[i])) {
                    self.measure(cell);
                }
            }
        }
    }
    /// Where in the grid it is. None if it is empty, or in the last row or column, which are in no cell
    fn cell_of(&self, number: u32) -> Option<usize> {
        let slot = &self.slots[number as usize];
        let (line, cells) = (self.ground.line, self.ground.cell_line);
        let x = (slot.x - self.x + self.ground.half) as usize / CELL;
        let z = (line as i32 - 1 - (slot.z - self.z + self.ground.half)) as usize / CELL;
        (!slot.empty && x < cells && z < cells).then_some(z * cells + x)
    }

    /// The numbers of the slots in a cell.
    fn slots_of(&self, cell: usize) -> [u32; CELL * CELL] {
        let (line, cells) = (self.ground.line, self.ground.cell_line);
        let first = cell / cells * CELL * line + cell % cells * CELL;
        core::array::from_fn(|i| self.grid[first + i / CELL * line + i % CELL])
    }

    /// `cache_RebuildGroup`
    fn measure(&mut self, cell: usize) {
        let (mut bounds, mut count, mut shows_until, mut kept_until) = (Box3::EMPTY, 0, 0, 0);
        for number in self.slots_of(cell) {
            let slot = &self.slots[number as usize];
            if slot.empty || slot.pending {
                continue;
            }
            bounds = bounds.merge(&slot.seen.bounds);
            count += 1;
            shows_until = shows_until.max(slot.seen.hom_frame);
            kept_until = kept_until.max(slot.frame);
        }
        let (p, r) = bounds.sphere();
        self.cells[cell] = Cell { count, bounds, sphere: Sphere { p, r }, shows_until, kept_until };
    }
}

// ---- unpacking a slot --------------------------------------------------------------------

/// `Interpolate`: between the values of four corners.
fn interpolate(base: &[f32; 4], x: u32, y: u32, size: u32) -> f32 {
    let f = size as f32;
    let (fx, fy) = (x as f32 / f, y as f32 / f);
    let (ifx, ify) = (1.0 - fx, 1.0 - fy);
    let c01 = base[0] * ifx + base[1] * fx;
    let c23 = base[2] * ifx + base[3] * fx;
    let c02 = base[0] * ify + base[2] * fy;
    let c13 = base[1] * ify + base[3] * fy;
    let cx = ify * c01 + fy * c23;
    let cy = ifx * c02 + fx * c13;
    (cx + cy) / 2.0
}

/// `hash2`
fn hash2(x: u32, y: u32) -> u32 {
    const K: u64 = 9_199_940_308_585_234_877;
    let a = (x as u64) << 32 | y as u64;
    (K.wrapping_mul(a).wrapping_add(K) >> 32) as u32
}

const DOWN: Vec3 = Vec3::new(0.0, -1.0, 0.0);

/// The triangles under a slot. What each one is gets looked up when it is needed.
struct Under<'a> {
    frame: &'a Frame,
    /// And its material, once that was asked
    hits: Vec<(Hit, Option<bool>)>,
}

impl Under<'_> {
    /// The first triangle straight below `p`: height and normal. `None` if there is no ground, or
    /// it is indoors.
    fn below(&mut self, p: Vec3, lowest: f32) -> Option<(f32, Vec3)> {
        for (hit, passable) in &mut self.hits {
            // SAFETY: whoever made the `Frame` promised that it is a function.
            if *passable.get_or_insert_with(|| unsafe { (self.frame.passable)(hit.dummy & 0x3FFF) }) {
                continue;
            }
            if self.frame.outdoor != u32::MAX && hit.dummy >> 16 != self.frame.outdoor {
                return None;
            }
            let [a, b, c] = &hit.verts;
            if let Some(ray) = ray_tri(p, DOWN, [a, b, c], true) {
                let mut y = lowest;
                if ray.range >= 0.0 && p.y - ray.range > y {
                    y = p.y - ray.range;
                }
                return Some((y, Vec3::normal_of(*a, *b, *c)));
            }
        }
        None
    }
}

impl Ground {
    /// `cache_Decompress`
    fn unpack(&self, frame: &Look, slot: &mut Slot) {
        slot.pending = false;
        if slot.empty {
            return;
        }
        let (packed, kinds) = self.packed(slot.x, slot.z);
        let around = slot.seen.bounds;
        let (center, half) = around.center_half_size();
        let mut under = Under { frame, hits: Vec::new() };
        // SAFETY: whoever made the `Frame` promised that it is there.
        unsafe { &*frame.level }.box_query(center, half, OPT_FULL_TEST, &mut |hit| under.hits.push((*hit, None)));
        if under.hits.is_empty() {
            return;
        }

        let density = [0, 1, 2, 3].map(|i| packed.density(i));
        let jitter = self.density / 1.7;
        let size = i_ceil(SLOT_SIZE / self.density) as u32;
        let seed = (0x1207_1980 ^ hash2(slot.x as u32, slot.z as u32)) as i32;
        // Four separate ones that start the same.
        let (mut r_kind, mut r_place) = (Random::new(seed), Random::new(seed));
        let (mut r_yaw, mut r_scale) = (Random::new(seed), Random::new(seed));
        let hemi = packed.sky() + EPS;
        let hemi = if packed.sun() > 0.07 { hemi } else { -hemi };
        let mut bounds = Box3::EMPTY;

        for z in 0..=size {
            for x in 0..=size {
                let shift_x = r_place.rand_i_max(16) as u32;
                let shift_z = r_place.rand_i_max(16) as u32;

                let last = size.wrapping_sub(1);
                let (px, pz) = (x.min(last), z.min(last));
                let threshold = self.dither[(px + shift_x) as usize % 16][(pz + shift_z) as usize % 16];
                let (mut grows, mut n) = ([0; KINDS], 0);
                for i in 0..KINDS {
                    if kinds[i] != NO_KIND {
                        let c = i_floor(interpolate(&density[i], px, pz, size) + 0.5).clamp(0, 255);
                        if c > threshold {
                            grows[n] = i;
                            n += 1;
                        }
                    }
                }
                let index = match n {
                    0 => continue,
                    1 => grows[0],
                    _ => grows[r_kind.rand_i_max(n as i32) as usize],
                };

                let rx = (x as f32 / size as f32) * SLOT_SIZE + around.min.x;
                let rz = (z as f32 / size as f32) * SLOT_SIZE + around.min.z;
                // The one for z first, as the compiler of the game had it
                let jz = r_place.rand_fs(jitter);
                let jx = r_place.rand_fs(jitter);
                let mut pos = Vec3::new(rx + jx, around.max.y, rz + jz);

                let ground = under.below(pos, around.min.y - 5.0);
                // Drawn for places without ground too, where C++ then compares it with a normal that
                // was never set. The place is given up either way.
                let slope = r_scale.rand_f_range(frame.slope * 0.8, frame.slope);
                let Some((y, normal)) = ground else { continue };
                if normal.dot(DOWN) > -(1.0 - slope) || y < around.min.y {
                    continue;
                }
                pos.y = y;

                // C++ read past the end of its list here
                let Some(kind) = self.kinds.get(kinds[index] as usize) else { continue };
                let scale = r_scale.rand_f_range(kind.min_scale * 0.5, kind.max_scale * 0.9) * frame.height;
                let mut turn = Matrix::rotate_y(r_yaw.rand_f_range(0.0, PI_MUL_2));
                if frame.align > 0 {
                    let (i, k) = normal.orthonormal_basis();
                    turn = Matrix { i, j: normal, k, ..turn }.mul_43(&turn);
                }
                turn.c = pos;
                let xform = turn.mul_43(&Matrix::scale(Vec3::splat(scale)));
                bounds = bounds.merge(&kind.bounds.xform(&xform));

                let wave = if kind.stiff != 0 {
                    0
                } else if self.random.rand_i_range(0, 3) == 0 {
                    2
                } else {
                    1
                };
                let (h, p, b) = turn.hpb();
                slot.parts[index].blades.push(Blade {
                    hpb: Vec3::new(h, p, b),
                    scale,
                    pos,
                    normal,
                    hemi,
                    wave,
                    scale_drawn: 0.0,
                    distance: 0.0,
                });
            }
        }

        let (p, r) = bounds.sphere();
        slot.seen = Seen { sphere: Sphere { p, r }, bounds, hom_frame: 0, hom_tested: 0, skip_marker: false };
    }
}

// ---- what is seen ------------------------------------------------------------------------

/// The five planes of what the camera sees, side by side. The same sums as `Plane::classify`.
#[derive(Clone, Copy)]
struct Planes {
    x: __m128,
    y: __m128,
    z: __m128,
    d: __m128,
    far: [__m128; 4],
}

const PLANES: usize = 5;

impl Planes {
    fn new(xform: &Matrix) -> Option<Planes> {
        let mut frustum = Frustum::default();
        frustum.create_from_matrix(xform, P_LEFT | P_RIGHT | P_TOP | P_BOTTOM | P_FAR);
        let p = frustum.planes();
        if p.len() != PLANES {
            return None;
        }
        // SAFETY: every x86-64 has SSE.
        unsafe {
            let four = |f: fn(&Plane) -> f32| _mm_setr_ps(f(&p[0].plane), f(&p[1].plane), f(&p[2].plane), f(&p[3].plane));
            let far = p[4].plane;
            Some(Planes {
                x: four(|p| p.n.x),
                y: four(|p| p.n.y),
                z: four(|p| p.n.z),
                d: four(|p| p.d),
                far: [far.n.x, far.n.y, far.n.z, far.d].map(|f| _mm_set_ss(f)),
            })
        }
    }

    /// One bit for each plane that all of the sphere is outside of, and one for each that the sphere
    /// does not touch.
    #[inline(always)]
    fn sides(&self, center: Vec3, radius: f32) -> (u32, u32) {
        // SAFETY: every x86-64 has SSE.
        unsafe {
            let (cx, cy, cz, r) = (_mm_set1_ps(center.x), _mm_set1_ps(center.y), _mm_set1_ps(center.z), _mm_set1_ps(radius));
            let four = _mm_add_ps(
                _mm_add_ps(_mm_add_ps(_mm_mul_ps(self.x, cx), _mm_mul_ps(self.y, cy)), _mm_mul_ps(self.z, cz)),
                self.d,
            );
            let [x, y, z, d] = self.far;
            let far = _mm_add_ss(_mm_add_ss(_mm_add_ss(_mm_mul_ss(x, cx), _mm_mul_ss(y, cy)), _mm_mul_ss(z, cz)), d);
            let sign = _mm_set1_ps(-0.0);
            let bits = |four: __m128, far: __m128| (_mm_movemask_ps(four) | (_mm_movemask_ps(far) & 1) << 4) as u32;
            (
                bits(_mm_cmpgt_ps(four, r), _mm_cmpgt_ss(far, r)),
                bits(_mm_cmpge_ps(_mm_andnot_ps(sign, four), r), _mm_cmpge_ss(_mm_andnot_ps(sign, far), r)),
            )
        }
    }
}

impl State {
    /// `UpdateVisibleM`
    fn look(&mut self, frame: &Look) {
        let Some(planes) = Planes::new(&frame.xform) else { return };
        let mut in_view = core::mem::take(&mut self.in_view);
        in_view.clear();
        for (i, cell) in self.cells.iter().enumerate().filter(|(_, cell)| cell.count != 0) {
            let (outside, apart) = planes.sides(cell.sphere.p, cell.sphere.r);
            // Nothing of it is near enough, and nothing is still drawn from when it was.
            let far = self.ground.range + cell.sphere.r;
            let is_far = frame.number > cell.kept_until && frame.eye.distance_to_sqr(cell.sphere.p) > far * far;
            if outside == 0 && !is_far {
                // Planes that the cell is entirely inside of are not asked again.
                in_view.push((i, !apart));
            }
        }
        // SAFETY: whoever made the `Frame` promised that it is there.
        let hom = unsafe { &*frame.hom };
        for &(at, mask) in &in_view {
            let cell = &self.cells[at];
            // All at once. What is hidden is asked about in every frame.
            if frame.groups && cell.count > 1 && frame.number >= cell.shows_until && !hom.box_visible(&cell.bounds, frame.eye) {
                continue;
            }
            for number in self.slots_of(at) {
                let slot = &mut self.slots[number as usize];
                if slot.empty || slot.pending {
                    continue;
                }
                let (outside, _) = planes.sides(slot.seen.sphere.p, slot.seen.sphere.r);
                if outside & mask != 0 {
                    continue;
                }
                let is_due = frame.number > slot.frame;
                let dist_sqr = if is_due { frame.eye.distance_to_sqr(slot.seen.sphere.p) } else { 0.0 };
                if dist_sqr > self.ground.range * self.ground.range || !hom.object_visible(&mut slot.seen, frame.number) {
                    continue;
                }
                let cell = &mut self.cells[at];
                cell.shows_until = cell.shows_until.max(slot.seen.hom_frame);
                if is_due {
                    let wait = if frame.fast { 1 } else { self.ground.random.rand_i_range(15, 30) as u32 };
                    slot.frame = frame.number.wrapping_add(wait);
                    cell.kept_until = cell.kept_until.max(slot.frame);
                    self.ground.list_blades(frame, slot, dist_sqr);
                }
                for (i, part) in slot.parts.iter().enumerate() {
                    for (lists, shown) in self.lists.iter_mut().zip(&part.shown) {
                        if let (Some(list), false) = (lists.get_mut(part.kind as usize), shown.is_empty()) {
                            list.parts.push((number, i as u32));
                            list.blades += shown.len() as u32;
                        }
                    }
                }
            }
        }
        self.in_view = in_view;
    }
}

impl Ground {
    /// Makes the lists of blades to draw, good for the next frames.
    fn list_blades(&self, frame: &Look, slot: &mut Slot, dist_sqr: f32) {
        let limit = self.range * self.range;
        // Blades get smaller from 1 m on.
        let near = if dist_sqr < 1.0 { 0.0 } else { (dist_sqr - 1.0) / (limit - 1.0) };
        let dist_sqr_inv = 1.0 / dist_sqr;
        for part in &mut slot.parts {
            part.shown.iter_mut().for_each(Vec::clear);
            let Some(kind) = self.kinds.get(part.kind as usize) else { continue };
            let pick = Pick {
                near: 1.0 - near,
                size_of_one: kind.radius * kind.radius * dist_sqr_inv,
                no_scale: frame.no_scale != 0,
                size_min: frame.size_min,
                size_full: frame.size_min * frame.size_full,
                size_waving: 16.0 * frame.size_min,
                slot_hash: slot.seen.sphere.p.hash_bits(),
                dist_sqr,
            };
            // The usual powers need no call for each blade.
            let power = frame.size_power;
            if similar(power, 0.5, EPS) {
                pick.run(part, f32::sqrt)
            } else if similar(power, 1.0, EPS) {
                pick.run(part, |chance| chance)
            } else {
                pick.run(part, |chance| pow(chance, power))
            }
        }
    }
}

/// Which blades of one kind in one slot are drawn.
struct Pick {
    /// How much of its size a blade still has, at this distance.
    near: f32,
    size_of_one: f32,
    no_scale: bool,
    size_min: f32,
    size_full: f32,
    size_waving: f32,
    slot_hash: u32,
    dist_sqr: f32,
}

impl Pick {
    #[inline(always)]
    fn run(&self, part: &mut Part, power: impl Fn(f32) -> f32) {
        let range = self.size_full - self.size_min;
        for (n, blade) in part.blades.iter_mut().enumerate() {
            let (scale, size) = if self.no_scale {
                (blade.scale, blade.scale)
            } else {
                let scale = blade.scale * self.near;
                (scale, scale * scale * self.size_of_one)
            };
            blade.scale_drawn = scale;
            if size < self.size_min {
                continue;
            }
            if size < self.size_full {
                // The smaller, the fewer are left; always the same ones. Also drawn if the chance is not a
                // number.
                let value = (self.slot_hash ^ (n as u32).wrapping_mul(0x9E37_79B9)) as f32 * (1.0 / 4_294_967_296.0);
                if value > power((size - self.size_min) / range) {
                    continue;
                }
            }
            let wave = if size > self.size_waving { blade.wave } else { 0 };
            part.shown[wave as usize].push(n as u32);
            blade.distance = self.dist_sqr;
        }
    }
}

// ---- what is drawn -----------------------------------------------------------------------

/// `XrRsGrassPicture`: what is left out, and how blades shrink in shadow maps.
#[repr(C)]
pub struct Picture {
    /// Not the picture itself
    pub shadow: u32,
    /// Only what a lamp reaches
    pub lamp: u32,
    pub lamp_pos: Vec3,
    pub lamp_range_sqr: f32,
    /// -1: shrinks with the distance to `light` instead
    pub fade: f32,
    pub light: Vec3,
}
impl Picture {
    /// How large the blade is in this picture. Nothing if it is not in it.
    #[inline(always)]
    fn size(&self, b: &Blade) -> Option<f32> {
        if self.shadow == 0 {
            return Some(1.0);
        }
        if self.lamp != 0 && self.lamp_pos.distance_to_sqr(b.pos) >= self.lamp_range_sqr {
            return None;
        }
        let mut size = 1.0;
        if self.fade <= -1.0 {
            size -= b.pos.distance_to_xz_sqr(self.light) * 0.005;
        } else if b.distance > self.fade {
            size -= (b.distance - self.fade) * 0.005;
        }
        // Something that is no number is drawn, as in C++.
        (size > 0.0 || size.is_nan()).then_some(size)
    }
}
/// `InstanceData`
#[repr(C)]
pub struct Instance {
    hpb: Vec3,
    scale: f32,
    pos: Vec3,
    hemi: f32,
    normal: Vec4,
}

impl Instance {
    /// For shaders that find it in an array: four rows, its place in the level and `sun, sun, sun, hemi`. Newer ones have
    /// two, what an instance begins with.
    fn rows(&self) -> [Vec4; 4] {
        let m = Matrix::from_hpb(self.hpb.x, self.hpb.y, self.hpb.z);
        let row = |x: f32, y: f32, z: f32, w: f32| Vec4::new(x * self.scale, y * self.scale, z * self.scale, w);
        let sun = if self.hemi > 0.0 { 0.5 } else if self.hemi < 0.0 { 0.0 } else { 0.25 };
        [
            row(m.i.x, m.j.x, m.k.x, self.pos.x),
            row(m.i.y, m.j.y, m.k.y, self.pos.y),
            row(m.i.z, m.j.z, m.k.z, self.pos.z),
            Vec4::new(sun, sun, sun, self.hemi.abs()),
        ]
    }
}

impl State {
    /// Whether the blades of a part of a slot from `from` on are in the picture: the first of them, and what the card is told.
    fn drawn<'a>(&'a self, picture: &'a Picture, wave: usize, (slot, part): (u32, u32), from: usize) -> impl Iterator<Item = (usize, Instance)> + 'a {
        let part = &self.slots[slot as usize].parts[part as usize];
        part.shown[wave].iter().enumerate().skip(from).filter_map(move |(i, &blade)| {
            let b = &part.blades[blade as usize];
            let size = picture.size(b)?;
            Some((i, Instance { hpb: b.hpb, scale: b.scale_drawn * size, pos: b.pos, hemi: b.hemi, normal: Vec4::new(b.normal.x, b.normal.y, b.normal.z, 1.0) }))
        })
    }
}

/// Where to go on in a list: the part in the upper half, the blade in the lower one.
fn place(part: usize, blade: usize) -> u64 {
    (part as u64) << 32 | blade as u64
}

// ---- for those who draw: detail_draw.rs --------------------------------------------------
//
// `wave` is below 3 and `kind` below the number of kinds.

impl Grass {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The grass of a level, and the settings that need it to be made anew
pub struct Level<'a> {
    pub random: &'static Shared,
    /// `DetailHeader::version`, 3 or 4
    pub version: u32,
    pub field: Field,
    /// Those of the field, as in the file
    pub slots: &'a [u8],
    pub kinds: Vec<Kind>,
    /// `dm_size`, `ps_r__Detail_density`
    pub half: u32,
    pub density: f32,
    /// For normal and for fast wind
    pub swings: [Swing; 2],
}

impl Grass {
    /// `None` if there are not enough slots
    pub fn new(level: Level) -> Option<Grass> {
        fn all<T>(from: &[u8], count: usize, make: impl Fn(T) -> Packed) -> Option<Vec<Packed>> {
            let from = from.get(..count.checked_mul(size_of::<T>())?)?;
            // SAFETY: numbers only, of the size of `T`
            Some(from.chunks_exact(size_of::<T>()).map(|b| make(unsafe { b.as_ptr().cast::<T>().read_unaligned() })).collect())
        }
        let count = (level.field.size_x as usize).checked_mul(level.field.size_z as usize)?;
        let packed = if level.version == 3 { all(level.slots, count, |old: PackedV3| expand(&old)) } else { all(level.slots, count, |slot: Packed| slot) }?;
        let ground = Ground {
            field: level.field,
            packed,
            kinds: level.kinds,
            dither: dither_table(),
            half: level.half as i32,
            line: level.half as usize * 2 + 1,
            cell_line: level.half as usize * 2 / CELL,
            range: (2 * level.half) as f32 - 0.5,
            density: level.density,
            random: level.random,
        };
        Some(Grass { state: Mutex::new(State::new(ground)), wind: Mutex::new(Wind::new(level.swings)), drawn: AtomicU32::new(0) })
    }
}

/// `MT_CALC`: once in each frame after one in which grass was drawn. Whoever comes second waits for the first.
///
/// # Safety
/// `level`, with its tree, and `hom` of `frame` are there.
pub unsafe fn look(grass: &Grass, frame: &Frame) {
    let mut state = grass.state();
    if state.frame == frame.number || grass.drawn.load(Ordering::Acquire).wrapping_add(1) != frame.number {
        return;
    }
    let [x, z] = [frame.eye.x, frame.eye.z].map(|v| i_floor(v / SLOT_SIZE + 0.5));
    let look = Look::new(frame);
    state.update(&look, x, z);
    state.look(&look);
    state.frame = frame.number;
}

/// The wind follows the weather. Before the grass of the picture is drawn; `delta` is the time since the last frame.
pub fn blow(grass: &Grass, strength: f32, delta: f32) {
    grass.wind.lock().unwrap_or_else(PoisonError::into_inner).blow(strength, delta);
}

/// What the shaders need for the waves of the wind, before each drawing.
pub fn waves(grass: &Grass, time: f32, frame: u32) -> [Wave; 3] {
    grass.wind.lock().unwrap_or_else(PoisonError::into_inner).waves(time, frame)
}

/// All of the grass is drawn for this frame.
pub fn drawn(grass: &Grass, frame: u32) {
    grass.drawn.store(frame, Ordering::Release);
}

/// How many blades of a kind there are to draw at most.
pub fn count(grass: &Grass, wave: u32, kind: u32) -> u32 {
    grass.state().lists[wave as usize][kind as usize].blades
}

/// Forgets what was to be drawn.
pub fn clear(grass: &Grass, wave: u32) {
    for list in &mut grass.state().lists[wave as usize] {
        list.parts.clear();
        list.blades = 0;
    }
}

/// Goes on to the first blade from `at` on that is in this picture, 0 at first. False if there is none.
pub(super) fn first(grass: &Grass, picture: &Picture, wave: u32, kind: u32, at: &mut u64) -> bool {
    let state = grass.state();
    let parts = &state.lists[wave as usize][kind as usize].parts;
    let mut from = *at as u32 as usize;
    for (k, &part) in parts.iter().enumerate().skip((*at >> 32) as usize) {
        if let Some((i, _)) = state.drawn(picture, wave as usize, part, from).next() {
            *at = place(k, i);
            return true;
        }
        from = 0;
    }
    *at = place(parts.len(), 0);
    false
}

/// Puts blades from `at` on into `out` until it has no more room. `at` is then the next one.
///
/// # Safety
/// `out` has `room`. It is memory that is slow to read: it is only written, from the front to the back.
pub(super) unsafe fn fill(grass: &Grass, picture: &Picture, wave: u32, kind: u32, at: &mut u64, out: *mut Instance, room: u32) -> u32 {
    let state = grass.state();
    let parts = &state.lists[wave as usize][kind as usize].parts;
    let mut from = *at as u32 as usize;
    let mut count = 0;
    for (k, &part) in parts.iter().enumerate().skip((*at >> 32) as usize) {
        for (i, instance) in state.drawn(picture, wave as usize, part, from) {
            if count == room {
                *at = place(k, i);
                return count;
            }
            out.add(count as usize).write_unaligned(instance);
            count += 1;
        }
        from = 0;
    }
    *at = place(parts.len(), 0);
    count
}

/// The same for an array in the constants of a shader. `rows` for each blade is 4 or 2. `normals` may be null.
///
/// # Safety
/// `out` has room for `room` times `rows`, `normals` for `room`.
#[rustfmt::skip]
pub unsafe fn fill_rows(
    grass: &Grass, picture: &Picture, wave: u32, kind: u32, at: &mut u64, out: *mut Vec4, rows: u32, normals: *mut Vec4, room: u32,
) -> u32 {
    let mut blades = [const { core::mem::MaybeUninit::<Instance>::uninit() }; MOST_ROWS];
    let count = fill(grass, picture, wave, kind, at, blades.as_mut_ptr().cast(), room.min(MOST_ROWS as u32));
    for (i, blade) in blades[..count as usize].iter().enumerate() {
        let blade = blade.assume_init_ref();
        if rows == 4 {
            out.add(i * 4).cast::<[Vec4; 4]>().write_unaligned(blade.rows());
        } else {
            let two = [blade.hpb.with_w(blade.scale), blade.pos.with_w(blade.hemi)];
            out.add(i * 2).cast::<[Vec4; 2]>().write_unaligned(two);
        }
        if !normals.is_null() {
            normals.add(i).write_unaligned(blade.normal);
        }
    }
    count
}
/// So many blades at once at most
const MOST_ROWS: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    /// What a shader with an array makes of its rows is where one with instances puts the blade.
    #[test]
    fn rows_of_a_blade() {
        let blade = Instance { hpb: Vec3::new(0.3, -0.7, 1.9), scale: 1.5, pos: Vec3::new(10.0, -4.0, 7.0), hemi: -0.6, normal: Vec4::new(0.0, 1.0, 0.0, 1.0) };
        let rows = blade.rows();
        assert_eq!(rows[3], Vec4::new(0.0, 0.0, 0.0, 0.6));
        let mut place = Matrix::from_hpb(blade.hpb.x, blade.hpb.y, blade.hpb.z);
        place.c = blade.pos;
        for p in [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(-0.2, 0.4, 2.0)] {
            let real = place.transform_tiny(p.mul(1.5));
            let made = [0, 1, 2].map(|i| rows[i].x * p.x + rows[i].y * p.y + rows[i].z * p.z + rows[i].w);
            for (a, b) in made.into_iter().zip([real.x, real.y, real.z]) {
                assert!((a - b).abs() < 1e-5, "{made:?} {real:?}");
            }
        }
    }

    #[test]
    fn layouts() {
        assert_eq!([size_of::<Packed>(), size_of::<PackedV3>(), size_of::<Kind>(), size_of::<Picture>(), size_of::<Instance>()], [20, 16, 40, 40, 48]);
        assert_eq!([size_of::<Frame>(), size_of::<Wave>()], [112, 64]);
    }

    #[test]
    fn old_slots() {
        let old = PackedV3 { words: [0xABC | 0x5A << 12 | 7 << 20 | 0x3F << 26, 9 | 0x3F << 6 | 0x54321 << 12], corners: [1, 2, 3, 4] };
        let new = expand(&old);
        assert_eq!([0, 1, 2, 3].map(|i| new.kind(i)), [7, NO_KIND, 9, NO_KIND]);
        assert_eq!((new.words[0] >> 28, new.words[1] >> 28, new.words[2]), (1, 2, 0x5435_AABC));
    }

    #[test]
    fn thresholds() {
        let mut all: Vec<i32> = dither_table().concat();
        all.sort();
        assert_eq!((all[0], all[255]), (0, 253));
    }
}
