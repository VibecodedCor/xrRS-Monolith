//! Skeleton animation, ported from `Layers/xrRender/AnimationKeyCalculate.h`,
//! `SkeletonAnimated.cpp`, `CalculateBBox` in `SkeletonCustom.h`, and
//! `Include/xrRender/animation_blend.h`.
//!
//! A model plays several motions at once. Each playing motion is a [`Blend`]: how far it is and how
//! much it counts. Per frame:
//!
//! 1. [`Blend::update`] and [`Blend::update_fx`] move the motions on.
//! 2. For every bone, [`KeyTable::add`] reads the turn and place of the bone out of the packed keys
//!    of its motions.
//! 3. [`KeyTable::mix`] makes one key of them, and [`bone_matrices`] the matrix of the bone.
//! 4. Now and then, [`bounds`] makes the box and sphere around the whole model.
//!
//! [`plays`] has what plays on a model, [`moves`] what it can do, [`store`] the motions of all models, and [`walk`] goes
//! through whole skeletons.

use crate::math::scalar::{apx_acos, clamp, i_floor, is_zero};
use crate::math::{crt, Box3, Matrix, Obb, Quat, Sphere, Vec3, EPS, EPS_S};
use core::arch::x86_64::*;
use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::ptr::{addr_of, addr_of_mut};

pub mod moves;
pub mod plays;
pub mod store;
pub mod walk;

/// `MAX_CHANNELS`
pub const CHANNELS: usize = 4;
/// `MAX_BLENDED`: motions of one bone.
pub const MAX_BLENDED: usize = 16;

const SAMPLE_FPS: f32 = 30.0;
const SAMPLE_SPF: f32 = 1.0 / SAMPLE_FPS;
/// The last moment of a motion that is still played.
pub(crate) const END_EPS: f32 = SAMPLE_SPF + EPS;
/// `KEY_QuantI`
const KEY_QUANT_I: f32 = 1.0 / 32767.0;

// ---- keys --------------------------------------------------------------------------------

/// `CKey`: the turn and place of a bone, relative to its parent.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub q: Quat,
    pub t: Vec3,
}

impl Key {
    const NOTHING: Key = Key { q: Quat::new(0.0, 0.0, 0.0, 0.0), t: Vec3::ZERO };

    /// `key_sub`: what has to be added to `base` to get this.
    #[inline]
    fn sub(&self, base: &Key) -> Key {
        Key { q: self.q.mul(base.q.inverse()), t: self.t.sub(base.t) }
    }
    /// `key_scale`
    #[inline]
    fn scale(&self, v: f32) -> Key {
        let (axis, angle) = self.q.axis_angle().unwrap_or((Vec3::ZERO, 0.0));
        Key { q: Quat::from_axis_angle(axis, angle * v), t: self.t.mul(v) }
    }
    /// `key_mad`: with `v` times `k` added.
    #[inline]
    fn mad(&self, k: &Key, v: f32) -> Key {
        let k = k.scale(v);
        Key { q: k.q.mul(self.q), t: k.t.add(self.t) }
    }
}

/// A [`Key`] for SSE: `x, y, z, w` of the turn, and `x, y, z` of the place with 0 after it.
///
/// Its calculations are those of `Quat` and `Vec3`, in the same order, so they give the same bits.
#[derive(Clone, Copy)]
struct Pose {
    q: __m128,
    t: __m128,
}

// SAFETY of everything here: every x86-64 has SSE2, and the loads and stores stay inside a `Quat`,
// which is four floats, or a `Vec3`, which is three.
impl Pose {
    #[inline(always)]
    fn load(k: &Key) -> Pose {
        Pose { q: unsafe { _mm_loadu_ps((&raw const k.q).cast()) }, t: load3(&k.t) }
    }
    /// # Safety
    /// `to` must be writable. It may be uninitialised.
    #[inline(always)]
    unsafe fn store(self, to: *mut Key) {
        _mm_storeu_ps(addr_of_mut!((*to).q).cast(), self.q);
        store3(self.t, addr_of_mut!((*to).t));
    }
    #[inline(always)]
    fn key(self) -> Key {
        let mut k = Key::NOTHING;
        unsafe { self.store(&mut k) };
        k
    }
    /// What a motion of a channel that is added changes: `key_sub` with its first key.
    #[inline(always)]
    fn without_first(self, motion: &Motion) -> Option<Pose> {
        Some(Pose::load(&self.key().sub(&motion.first()?)))
    }
    /// `KEY_Interp`
    #[inline(always)]
    fn interpolate(self, to: Pose, delta: f32) -> Pose {
        Pose { q: slerp(self.q, to.q, delta), t: lerp(self.t, to.t, delta) }
    }
}

#[inline(always)]
fn load3(v: &Vec3) -> __m128 {
    unsafe { _mm_movelh_ps(_mm_castsi128_ps(_mm_loadl_epi64((&raw const *v).cast())), _mm_load_ss(&v.z)) }
}

/// # Safety
/// `to` must be writable.
#[inline(always)]
unsafe fn store3(v: __m128, to: *mut Vec3) {
    _mm_storel_epi64(to.cast(), _mm_castps_si128(v));
    _mm_store_ss(addr_of_mut!((*to).z), _mm_movehl_ps(v, v));
}

/// `a * i + b * j`
#[inline(always)]
fn weighted(a: __m128, i: f32, b: __m128, j: f32) -> __m128 {
    unsafe { _mm_add_ps(_mm_mul_ps(a, _mm_set1_ps(i)), _mm_mul_ps(b, _mm_set1_ps(j))) }
}

/// `Vec3::lerp`
#[inline(always)]
fn lerp(a: __m128, b: __m128, t: f32) -> __m128 {
    weighted(a, 1.0 - t, b, t)
}

/// `Quat::slerp`
#[inline(always)]
fn slerp(q0: __m128, q1: __m128, tm: f32) -> __m128 {
    let cosom = unsafe {
        let p = _mm_mul_ps(q0, q1);
        let wx = _mm_add_ss(_mm_shuffle_ps::<3>(p, p), p);
        _mm_cvtss_f32(_mm_add_ss(_mm_add_ss(wx, _mm_shuffle_ps::<1>(p, p)), _mm_movehl_ps(p, p)))
    };
    let (cosom, sign) = if cosom < 0.0 { (-cosom, -1.0) } else { (cosom, 1.0) };
    let (scale0, scale1);
    if (1.0 - cosom) > EPS {
        let omega = apx_acos(cosom);
        let i_sinom = 1.0 / crt::sinf(omega);
        let t_omega = tm * omega;
        scale0 = crt::sinf(omega - t_omega) * i_sinom;
        scale1 = crt::sinf(t_omega) * i_sinom;
    } else {
        // Too close for the sine: straight on.
        scale0 = 1.0 - tm;
        scale1 = tm;
    }
    weighted(q0, scale0, q1, scale1 * sign)
}

/// `flTKeyPresent`, `flRKeyAbsent`, `flTKey16IsBit`
pub const T_KEY_PRESENT: u32 = 1 << 0;
pub const R_KEY_ABSENT: u32 = 1 << 1;
pub const T_KEY_16_BIT: u32 = 1 << 2;

/// The places of a bone during a motion.
#[derive(Clone, Copy, Debug)]
pub enum Places<'a> {
    /// It does not move.
    Fixed,
    Packed8(&'a [[i8; 3]]),
    Packed16(&'a [[i16; 3]]),
}

/// `CMotion`: one motion of one bone, 30 keys per second.
#[derive(Clone, Copy, Debug)]
pub struct Motion<'a> {
    /// `x, y, z, w`
    pub turns: &'a [[i16; 4]],
    /// There is only one turn, for the whole motion.
    pub turn_fixed: bool,
    pub places: Places<'a>,
    pub count: u32,
    pub init_t: Vec3,
    pub size_t: Vec3,
}

impl Motion<'_> {
    /// `QR2Quat`
    #[inline(always)]
    fn turn(&self, i: usize) -> Option<__m128> {
        let packed: *const [i16; 4] = self.turns.get(i)?;
        // SAFETY: reads those 8 bytes. Every x86-64 has SSE2.
        unsafe {
            let v = _mm_loadl_epi64(packed.cast());
            let v = _mm_srai_epi32::<16>(_mm_unpacklo_epi16(v, v));
            Some(_mm_mul_ps(_mm_cvtepi32_ps(v), _mm_set1_ps(KEY_QUANT_I)))
        }
    }
    /// `QT8_2T`, `QT16_2T`
    #[inline(always)]
    fn place(&self, i: usize) -> Option<__m128> {
        let init = load3(&self.init_t);
        let [x, y, z] = match self.places {
            Places::Fixed => return Some(init),
            Places::Packed8(p) => p.get(i)?.map(|v| v as i32),
            Places::Packed16(p) => p.get(i)?.map(|v| v as i32),
        };
        // SAFETY: every x86-64 has SSE2.
        unsafe {
            let v = _mm_cvtepi32_ps(_mm_setr_epi32(x, y, z, 0));
            Some(_mm_add_ps(_mm_mul_ps(v, load3(&self.size_t)), init))
        }
    }

    /// The first key.
    pub fn first(&self) -> Option<Key> {
        Some(Pose { q: self.turn(0)?, t: self.place(0)? }.key())
    }

    /// `Dequantize`: the key at `time` seconds. `None` if there are not as many keys as `count`
    /// says, where C++ would read past the end.
    pub fn at(&self, time: f32) -> Option<Key> {
        self.pose(time, false).map(Pose::key)
    }

    #[inline(always)]
    fn pose(&self, time: f32, skips_first: bool) -> Option<Pose> {
        let time = time * SAMPLE_FPS;
        let frame = i_floor(time) as u32;
        let delta = time - frame as f32;
        // `frame % count` and `(frame + 1) % count`, mostly without dividing.
        let count = self.count;
        let i1 = if frame < count { frame } else { frame.checked_rem(count)? };
        // The first key of such a motion is only what the others are changes of.
        let i1 = if skips_first && i1 == 0 && count > 1 { 1 } else { i1 };
        let i2 = if i1 + 1 == count || frame == u32::MAX { 0 } else { i1 + 1 };
        let (i1, i2) = (i1 as usize, i2 as usize);
        let q = if self.turn_fixed {
            self.turn(0)?
        } else {
            slerp(self.turn(i1)?, self.turn(i2)?, clamp(delta, 0.0, 1.0))
        };
        let t = match self.places {
            Places::Fixed => load3(&self.init_t),
            // Not clamped, unlike the turn.
            _ => lerp(self.place(i1)?, self.place(i2)?, delta),
        };
        Some(Pose { q, t })
    }
}

// ---- mixing ------------------------------------------------------------------------------

/// `channels::rules`: whether a channel is added to the ones before, instead of mixed with them.
/// The motions of a channel that is added are added together, too.
const ADDED: [bool; CHANNELS] = [false, false, true, true];

/// `MixInterlerp`: one key out of the motions of one channel, by how much each counts.
///
/// `key` gives the key of a motion, asked only for motions there are amounts of.
#[inline(always)]
fn mix_channel(key: impl Fn(usize) -> Pose, amounts: &[f32]) -> Pose {
    match *amounts {
        [] => Pose::load(&Key::NOTHING),
        [_] => key(0),
        [w0, w1] => {
            let ws = w0 + w1;
            let w = if is_zero(ws, EPS_S) { 0.0 } else { w1 / ws };
            key(0).interpolate(key(1), clamp(w, 0.0, 1.0))
        }
        _ => {
            // Most important first. `std::sort` is an insertion sort for so few, and with NaN it
            // matters which one.
            let count = amounts.len().min(MAX_BLENDED);
            let mut order = [0usize; MAX_BLENDED];
            for i in 1..count {
                let w = amounts[i];
                let mut to = i;
                if w > amounts[order[0]] {
                    order.copy_within(0..i, 1);
                    to = 0;
                } else {
                    while to > 0 && w > amounts[order[to - 1]] {
                        order[to] = order[to - 1];
                        to -= 1;
                    }
                }
                order[to] = i;
            }
            let mut total = amounts[order[0]];
            let mut result = key(order[0]);
            for &i in &order[1..count] {
                total += amounts[i];
                // C++ has a `clampr` here, but drops its result.
                let d = if is_zero(total, EPS_S) { 0.0 } else { amounts[i] / total };
                result = result.interpolate(key(i), d);
            }
            result
        }
    }
}

/// `SKeyTable`: the keys of one bone in all the motions that move it, by channel.
#[repr(C)]
pub struct KeyTable {
    keys: [[Key; MAX_BLENDED]; CHANNELS],
    /// `CBlend*`
    blends: [[*const Blend; MAX_BLENDED]; CHANNELS],
    counts: [i32; CHANNELS],
}

impl KeyTable {
    /// The motions of one channel.
    ///
    /// # Safety
    /// The first `counts[channel]` entries of `keys` and `blends` must be set.
    unsafe fn channel<'a>(this: *const KeyTable, channel: usize) -> (&'a [Key], &'a [*const Blend]) {
        let count = (*this).counts[channel].clamp(0, MAX_BLENDED as i32) as usize;
        (
            core::slice::from_raw_parts(addr_of!((*this).keys[channel]).cast(), count),
            core::slice::from_raw_parts(addr_of!((*this).blends[channel]).cast(), count),
        )
    }

    pub(crate) const EMPTY: KeyTable =
        KeyTable { keys: [[Key::NOTHING; MAX_BLENDED]; CHANNELS], blends: [[core::ptr::null(); MAX_BLENDED]; CHANNELS], counts: [0; CHANNELS] };

    /// What a motion of the first channel makes of the bone gets this turn.
    pub(crate) fn turn(&mut self, blend: *const Blend, turn: Quat) {
        let count = self.counts[0].clamp(0, MAX_BLENDED as i32) as usize;
        if let Some(at) = self.blends[0][..count].iter().rposition(|&b| core::ptr::eq(b, blend)) {
            self.keys[0][at].q = turn;
        }
    }

    /// Only this motion of the first channel is left. False if there is no such one
    pub(crate) fn keep_only(&mut self, blend: *const Blend) -> bool {
        let count = self.counts[0].clamp(0, MAX_BLENDED as i32) as usize;
        let Some(at) = self.blends[0][..count].iter().rposition(|&b| core::ptr::eq(b, blend)) else { return false };
        self.keys[0][0] = self.keys[0][at];
        self.blends[0][0] = blend;
        self.counts = [0; CHANNELS];
        self.counts[0] = 1;
        true
    }

    /// One round of `LL_BuldBoneMatrixDequatize`: adds the key of one motion. False if its keys are
    /// damaged or the channel is full.
    ///
    /// # Safety
    /// `counts` must be set. The rest of the table may be uninitialised.
    pub unsafe fn add(this: *mut KeyTable, blend: *const Blend, motion: &Motion) -> bool {
        let channel = (*blend).channel as usize;
        if channel >= CHANNELS {
            return false;
        }
        let count = addr_of_mut!((*this).counts[channel]);
        let Some(at) = usize::try_from(*count).ok().filter(|&n| n < MAX_BLENDED) else { return false };
        let Some(mut pose) = motion.pose((*blend).time_current, (*blend).skips_first) else { return false };
        if ADDED[channel] {
            let Some(change) = pose.without_first(motion) else { return false };
            pose = change;
        }
        pose.store(addr_of_mut!((*this).keys[channel][at]));
        addr_of_mut!((*this).blends[channel][at]).write(blend);
        *count += 1;
        true
    }

    /// `MixChannels` over `process_single_channel`. `factors` is how much each channel counts.
    ///
    /// # Safety
    /// As for [`channel`](Self::channel), and the blends must be readable.
    pub unsafe fn mix(this: *const KeyTable, factors: &[f32; CHANNELS]) -> Key {
        Self::mix_poses(this, factors).key()
    }

    #[inline(always)]
    unsafe fn mix_poses(this: *const KeyTable, factors: &[f32; CHANNELS]) -> Pose {
        mix_channels(factors, |c| {
            let (keys, blends) = Self::channel(this, c);
            let mut amounts = [MaybeUninit::<f32>::uninit(); MAX_BLENDED];
            for (amount, &blend) in amounts.iter_mut().zip(blends) {
                amount.write((*blend).amount);
            }
            // The first `keys.len()` have just been written.
            let amounts = core::slice::from_raw_parts(amounts.as_ptr().cast(), keys.len());
            (!keys.is_empty()).then(|| channel_pose(c, |i| Pose::load(&keys[i]), amounts))
        })
    }
}

/// The motions of one channel together
#[inline(always)]
fn channel_pose(channel: usize, key: impl Fn(usize) -> Pose, amounts: &[f32]) -> Pose {
    if ADDED[channel] { add_together(key, amounts.len()) } else { mix_channel(key, amounts) }
}

/// The same for a channel that is added: each motion on top of those before it, no matter how much they count. There is at least one.
#[inline(always)]
fn add_together(key: impl Fn(usize) -> Pose, count: usize) -> Pose {
    let first = key(0);
    (1..count).fold(first, |all, i| {
        let (all, next) = (all.key(), key(i).key());
        Pose::load(&Key { q: next.q.mul(all.q), t: next.t.add(all.t) })
    })
}

/// `MixChannels`. `channel` gives what the motions of a channel make together, if there are any.
#[inline(always)]
fn mix_channels(factors: &[f32; CHANNELS], channel: impl Fn(usize) -> Option<Pose>) -> Pose {
    let mut result = channel(0).unwrap_or(Pose::load(&Key::NOTHING));
    let mut factor_sum = 0.0;
    for (c, &factor) in factors.iter().enumerate().skip(1) {
        let Some(key) = channel(c) else { continue };
        if ADDED[c] {
            result = Pose::load(&result.key().mad(&key.key(), factor));
        } else {
            factor_sum += factor;
            result = result.interpolate(key, factor / factor_sum);
        }
    }
    result
}

/// The end of `LL_BoneMatrixBuild`: `mTransform` and `mTransformHidden` of a bone. A hidden bone
/// keeps the turn it had.
pub fn bone_matrices(key: &Key, parent: &Matrix, visible: bool, transform: &mut Matrix, hidden: &mut Matrix) {
    // SAFETY: the references are writable.
    unsafe { pose_matrices(Pose::load(key), parent, visible, transform, hidden) }
}

/// # Safety
/// `transform` and `hidden` must be writable.
#[inline(always)]
unsafe fn pose_matrices(key: Pose, parent: &Matrix, visible: bool, transform: *mut Matrix, hidden: *mut Matrix) {
    let m = parent_times(parent, key);
    if visible {
        store_rows(&m, transform);
    } else {
        (*transform).c = parent.c;
    }
    store_rows(&m, hidden);
}

#[inline(always)]
unsafe fn store_rows(m: &[__m128; 4], to: *mut Matrix) {
    for (r, row) in m.iter().enumerate() {
        _mm_storeu_ps(to.cast::<f32>().add(r * 4), *row);
    }
}

/// `parent.mul_43(&Matrix::from_quat_pos(key.q, key.t))`, by rows.
#[inline(always)]
fn parent_times(parent: &Matrix, key: Pose) -> [__m128; 4] {
    // SAFETY: every x86-64 has SSE2, and a matrix is 16 floats.
    unsafe {
        let p: *const f32 = (&raw const *parent).cast();
        let [i, j, k, c] = [0, 4, 8, 12].map(|at| _mm_loadu_ps(p.add(at)));
        let q = key.q;
        // yy, xx, xx and zz, zz, yy
        let sq = _mm_mul_ps(q, q);
        let one_less = _mm_add_ps(_mm_shuffle_ps::<0b00_00_00_01>(sq, sq), _mm_shuffle_ps::<0b00_01_10_10>(sq, sq));
        let two = _mm_set1_ps(2.0);
        let diagonal = _mm_sub_ps(_mm_set1_ps(1.0), _mm_mul_ps(two, one_less));
        // xy, xz, yz and wz, wy, wx
        let a = _mm_mul_ps(_mm_shuffle_ps::<0b00_01_00_00>(q, q), _mm_shuffle_ps::<0b00_10_10_01>(q, q));
        let b = _mm_mul_ps(_mm_shuffle_ps::<0b11_11_11_11>(q, q), _mm_shuffle_ps::<0b00_00_01_10>(q, q));
        let less = _mm_mul_ps(two, _mm_sub_ps(a, b));
        let more = _mm_mul_ps(two, _mm_add_ps(a, b));
        macro_rules! all {
            ($v:expr, $n:literal) => {
                _mm_shuffle_ps::<$n>($v, $v)
            };
        }
        let dir = |x: __m128, y: __m128, z: __m128| {
            _mm_add_ps(_mm_add_ps(_mm_mul_ps(i, x), _mm_mul_ps(j, y)), _mm_mul_ps(k, z))
        };
        let xyz = _mm_castsi128_ps(_mm_setr_epi32(-1, -1, -1, 0));
        [
            _mm_and_ps(dir(all!(diagonal, 0x00), all!(less, 0x00), all!(more, 0x55)), xyz),
            _mm_and_ps(dir(all!(more, 0x00), all!(diagonal, 0x55), all!(less, 0xAA)), xyz),
            _mm_and_ps(dir(all!(less, 0x55), all!(more, 0xAA), all!(diagonal, 0xAA)), xyz),
            _mm_or_ps(
                _mm_and_ps(_mm_add_ps(dir(all!(key.t, 0x00), all!(key.t, 0x55), all!(key.t, 0xAA)), c), xyz),
                _mm_setr_ps(0.0, 0.0, 0.0, 1.0),
            ),
        ]
    }
}

/// `CalculateBBox`: the box and the sphere around these bones, each given by its box and its matrix.
/// `None` if no bone has a size.
pub fn bounds<'a>(bones: impl Iterator<Item = (&'a Obb, &'a Matrix)>) -> Option<(Box3, Sphere)> {
    let mut all = None;
    for (obb, matrix) in bones {
        if is_zero(obb.halfsize.square_magnitude(), EPS_S) {
            continue;
        }
        all = Some(add_bone(all.unwrap_or(Box3::EMPTY), obb, matrix));
    }
    let b = all?;
    let (p, r) = b.sphere();
    Some((b, Sphere { p, r }))
}
/// `b` with the box of a bone in it
pub(super) fn add_bone(mut b: Box3, obb: &Obb, matrix: &Matrix) -> Box3 {
    let x = matrix.mul_43(&obb.xform());
    let s = obb.halfsize;
    for [i, j, k] in [
        [-s.x, -s.y, -s.z],
        [-s.x, -s.y, s.z],
        [s.x, -s.y, s.z],
        [s.x, -s.y, -s.z],
        [-s.x, s.y, -s.z],
        [-s.x, s.y, s.z],
        [s.x, s.y, s.z],
        [s.x, s.y, -s.z],
    ] {
        b = b.modify(x.transform_tiny(Vec3::new(i, j, k)));
    }
    b
}

// ---- time --------------------------------------------------------------------------------

/// `CBlend::ECurvature`
pub(super) const FREE_SLOT: u32 = 0;
pub(super) const ACCRUE: u32 = 1;
pub(super) const FALLOFF: u32 = 2;

/// `PlayCallback`: told that a motion reached its end. It may change the blend.
pub type PlayCallback = unsafe extern "C-unwind" fn(blend: *mut Blend);

/// `CBlend`: a motion that is being played.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Blend {
    /// `blendAmount`: how much it counts now, 0 to `power`.
    pub amount: f32,
    pub time_current: f32,
    pub time_total: f32,
    pub motion_id: u32,
    pub bone_or_part: u16,
    pub channel: u8,
    /// `blend`: becoming stronger or weaker.
    pub(crate) state: u32,
    pub accrue: f32,
    pub falloff: f32,
    pub power: f32,
    pub speed: f32,
    pub playing: i32,
    pub stop_at_end_callback: i32,
    pub stop_at_end: i32,
    pub fall_at_end: i32,
    pub callback: Option<PlayCallback>,
    pub callback_param: *mut c_void,
    pub frame: u32,
    /// `Add_ID`: by which a script knows a motion of the channel that is added, among those of its part. From 1 on, 0 for others
    pub add_id: u16,
    /// `SkipFirstFrame`
    pub skips_first: bool,
}

/// Another thread may let a motion fade out while this one moves it on, as in C++. So these take
/// pointers and touch nothing but the fields that C++ reads and writes.
///
/// # Safety
/// `this` must be a valid blend, for all of them.
impl Blend {
    /// It does not play any more: another motion may take it.
    pub(crate) fn is_free(&self) -> bool {
        self.state == FREE_SLOT
    }
    /// It counts more and more.
    pub(crate) fn grows(&self) -> bool {
        self.state == ACCRUE
    }
    /// `update_time`. True if a motion that stops at its end has reached it.
    unsafe fn update_time(this: *mut Blend, dt: f32) -> bool {
        if (*this).playing == 0 {
            return false;
        }
        let quant = dt * (*this).speed;
        (*this).time_current += quant;
        let forward = quant > 0.0;
        let at_end = forward && (*this).time_current > (*this).time_total - END_EPS;
        let at_begin = !forward && (*this).time_current < 0.0;
        if (*this).stop_at_end == 0 {
            if at_begin {
                (*this).time_current += (*this).time_total;
            }
            if at_end {
                (*this).time_current -= (*this).time_total - END_EPS;
            }
            return false;
        }
        if at_end {
            (*this).time_current = (*this).time_total - END_EPS;
            if (*this).time_current < 0.0 {
                (*this).time_current = 0.0;
            }
        } else if at_begin {
            (*this).time_current = 0.0;
        }
        at_end || at_begin
    }

    /// `update_play` up to the callback. True if the end was reached.
    unsafe fn play(this: *mut Blend, dt: f32) -> bool {
        let mut pow_dt = dt;
        if pow_dt < 0.0 {
            pow_dt = 0.0;
            if (*this).stop_at_end != 0 {
                pow_dt = clamp((*this).time_current + dt - 1.0 / (*this).accrue, dt, 0.0);
            }
        }
        (*this).amount = clamp((*this).amount + pow_dt * (*this).accrue * (*this).power, 0.0, (*this).power);
        Self::update_time(this, dt)
    }

    /// `CBlend::update(dt, callback)`. True if the motion has faded out.
    ///
    /// # Safety
    /// `this` must be a valid blend, and stay one during the callback, which may change it.
    pub unsafe fn update(this: *mut Blend, dt: f32, callback: Option<PlayCallback>) -> bool {
        match (*this).state {
            ACCRUE => {
                if !Self::play(this, dt) {
                    return false;
                }
                if let Some(callback) = callback.filter(|_| (*this).stop_at_end_callback != 0) {
                    callback(this);
                }
                // Read again: the callback may have changed it.
                (*this).stop_at_end_callback = 0;
                if (*this).fall_at_end != 0 {
                    (*this).state = FALLOFF;
                    (*this).falloff = 2.0;
                }
                false
            }
            FALLOFF => {
                Self::update_time(this, dt);
                (*this).amount -= dt * (*this).falloff * (*this).power;
                let gone = (*this).amount <= 0.0;
                (*this).amount = clamp((*this).amount, 0.0, (*this).power);
                gone
            }
            _ => false,
        }
    }

    /// One round of `LL_UpdateFxTracks`, for a short motion on top of the others. True if it has
    /// faded out; it is free then.
    ///
    /// # Safety
    /// `this` must be a valid blend.
    pub unsafe fn update_fx(this: *mut Blend, dt: f32) -> bool {
        if (*this).stop_at_end_callback == 0 {
            (*this).playing = 0;
            return false;
        }
        Self::update_time(this, dt);
        match (*this).state {
            ACCRUE => {
                (*this).amount += dt * (*this).accrue * (*this).power * (*this).speed;
                if (*this).amount >= (*this).power {
                    (*this).amount = (*this).power;
                    (*this).state = FALLOFF;
                }
                false
            }
            FALLOFF => {
                (*this).amount -= dt * (*this).falloff * (*this).power * (*this).speed;
                if (*this).amount <= 0.0 {
                    (*this).state = FREE_SLOT;
                    return true;
                }
                false
            }
            _ => false,
        }
    }
}

/// A motion of a bone, as it is in memory
struct Keys {
    keys_r: *const [i16; 4],
    keys_t8: *const [i8; 3],
    keys_t16: *const [i16; 3],
    flags: u32,
    count: u32,
    init_t: Vec3,
    size_t: Vec3,
}

impl Keys {
    unsafe fn view(&self) -> Motion<'_> {
        unsafe fn slice<'a, T>(p: *const T, count: u32) -> &'a [T] {
            if p.is_null() {
                &[]
            } else {
                core::slice::from_raw_parts(p, count as usize)
            }
        }
        let places = if self.flags & T_KEY_PRESENT == 0 {
            Places::Fixed
        } else if self.flags & T_KEY_16_BIT != 0 {
            Places::Packed16(slice(self.keys_t16, self.count))
        } else {
            Places::Packed8(slice(self.keys_t8, self.count))
        };
        let turn_fixed = self.flags & R_KEY_ABSENT != 0;
        Motion {
            turns: slice(self.keys_r, if turn_fixed { 1 } else { self.count }),
            turn_fixed,
            places,
            count: self.count,
            init_t: self.init_t,
            size_t: self.size_t,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!(size_of::<Key>(), 28);
        assert_eq!((size_of::<Blend>(), offset_of!(Blend, state), offset_of!(Blend, frame)), (80, 20, 72));
        assert_eq!(size_of::<KeyTable>(), 4 * 16 * (28 + 8) + 16);
    }

    #[test]
    fn a_first_key_can_be_left_out() {
        let places = [[9, 9, 9], [2, 0, 0], [4, 0, 0]];
        let m = Motion { turns: &[[0, 0, 0, 32767]], turn_fixed: true, places: Places::Packed8(&places), count: 3, init_t: Vec3::ZERO, size_t: Vec3::splat(1.0) };
        let x = |frame: f32| m.pose(frame / 30.0, true).unwrap().key().t.x;
        assert_eq!([x(0.0), x(1.0), x(3.0)].map(f32::round), [2.0; 3]);
    }

    #[test]
    fn a_channel_on_top_adds_its_motions() {
        let keys = [1.0, 2.0, 4.0].map(|x| Pose::load(&Key { q: Quat::IDENTITY, t: Vec3::new(x, 0.0, 0.0) }));
        let x = |channel| channel_pose(channel, |i| keys[i], &[1.0, 0.5, 0.0]).key().t.x;
        assert_eq!(x(2), 7.0);
        assert!(x(0) < 2.0);
    }

    #[test]
    fn halfway_between_two_keys() {
        let turns = [[0, 0, 0, 32767]; 2];
        let places = [[0, 0, 0], [10, 20, -30]];
        let m = Motion {
            turns: &turns,
            turn_fixed: false,
            places: Places::Packed8(&places),
            count: 2,
            init_t: Vec3::new(1.0, 1.0, 1.0),
            size_t: Vec3::splat(0.5),
        };
        let k = m.at(0.5 / 30.0).unwrap();
        assert!(k.t.similar(Vec3::new(3.5, 6.0, -6.5), 1e-4));
        assert!(k.q.similar(Quat::IDENTITY, 1e-4));
        assert!(Motion { count: 3, ..m }.at(2.0 / 30.0).is_none());
        assert!(Motion { count: 0, ..m }.at(0.0).is_none());
    }
}
