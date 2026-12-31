//! What plays on one model with bones: which motions, how far they are, and on which bones. The motions of
//! `CKinematicsAnimated`, ported from `src/Layers/xrRender/SkeletonAnimated.cpp`. For C++ a [`Plays`] is an
//! `IKinematicsAnimated` (`src/Include/xrRender/KinematicsAnimated.h`).
//!
//! A model has a fixed pool of [`Blend`]s. A playing one is in the list of its part of the body (a cycle) or in that of
//! effects, and in the list of every bone it moves. The game keeps pointers to them for long, and writes times, speeds and
//! strengths into them. So [`Plays`] never moves.
//!
//! # Threads
//!
//! The bones of a model are calculated by one thread, which moves the motions on first ([`Plays::update`]), while others may start
//! and stop some. Who changes the lists of motions holds the model ([`Body::hold`]), as who calculates the bones does. In C++ nothing
//! kept them apart. The game also writes into motions that play, so everything is only touched through pointers, field by field, and
//! never held as a reference.
//!
//! The game is called at the end of a motion and before one goes. It may do anything then, also start and stop motions of
//! the same model: a thread can hold it again. The lock of the lists of the bones is not held meanwhile.

use super::moves::{xr_rs_moves_find, Kind, Moves, NO_MOTION};
use super::walk::Instance;
use super::{pose_matrices, Blend, KeyTable, PlayCallback, ACCRUE, CHANNELS, FALLOFF, FREE_SLOT, MAX_BLENDED};
use crate::graphics::model::{host, Moment};
use crate::graphics::skeleton::body::Body;
use crate::math::{Matrix, EPS_S};
use core::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};

/// `MAX_PARTS`
pub const MAX_PARTS: usize = 5;
/// `MAX_BLENDED_POOL`
const POOL: usize = MAX_BLENDED * CHANNELS * MAX_PARTS;
/// `BI_NONE`: all parts, or the root
const NONE: u16 = u16::MAX;
/// The longest time a model moves on at once, in milliseconds
const LONGEST: u32 = 66;

/// `svector<CBlend*, N>`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct List<const N: usize> {
    items: [*mut Blend; N],
    count: u32,
}

/// `CBlendInstance::BlendSVec`: what moves a bone.
pub type BoneList = List<MAX_BLENDED>;
/// `BlendSVec`: what plays on a part, or all effects.
pub type PlayList = List<{ MAX_BLENDED * CHANNELS }>;

impl<const N: usize> List<N> {
    pub const EMPTY: Self = List { items: [core::ptr::null_mut(); N], count: 0 };

    pub fn as_slice(&self) -> &[*mut Blend] {
        &self.items[..(self.count as usize).min(N)]
    }
    fn is_full(&self) -> bool {
        self.count as usize >= N
    }
    fn push(&mut self, blend: *mut Blend) {
        if let Some(free) = self.items.get_mut(self.count as usize) {
            *free = blend;
            self.count += 1;
        }
    }
    /// `svector::erase`. What is behind the end stays as it is, see [`Plays::step`].
    fn remove(&mut self, at: usize) {
        let count = self.as_slice().len();
        if at < count {
            self.items.copy_within(at + 1..count, at);
        }
        self.count = (count as u32).saturating_sub(1);
    }
}

impl BoneList {
    /// `CBlendInstance::blend_add`. If the list is full, the weakest motion has to go, or the new
    /// one stays out if it will fade out by itself.
    ///
    /// # Safety
    /// All blends must be valid.
    pub unsafe fn add(&mut self, blend: *mut Blend) {
        if self.is_full() {
            if (*blend).fall_at_end != 0 {
                return;
            }
            let mut weakest = 0;
            for (i, &b) in self.as_slice().iter().enumerate() {
                if (*b).amount < (*self.items[weakest]).amount {
                    weakest = i;
                }
            }
            self.remove(weakest);
        }
        self.push(blend);
    }

    /// `CBlendInstance::blend_remove`
    pub fn take_out(&mut self, blend: *mut Blend) {
        if let Some(at) = self.as_slice().iter().position(|&b| b == blend) {
            self.remove(at);
        }
    }
}

/// `LL_FadeCycle`: lets the motions of these channels fade out.
///
/// Another thread may be moving the same motions on, as in C++. So this touches nothing but the
/// fields that C++ writes here, and never holds a reference to a whole [`Blend`].
///
/// # Safety
/// The blends of the list must be valid.
pub unsafe fn fade(list: &PlayList, falloff: f32, channels: u8) {
    for &b in list.as_slice() {
        if !is_in(channels, (*b).channel) {
            continue;
        }
        (*b).state = FALLOFF;
        (*b).falloff = falloff;
        if (*b).stop_at_end != 0 {
            (*b).stop_at_end_callback = 0; // the game must not hear of its end any more
        }
    }
}

#[inline(always)]
pub(super) fn is_in(channels: u8, channel: u8) -> bool {
    u32::from(channels) & 1u32.checked_shl(channel.into()).unwrap_or(0) != 0
}

/// The channel for what scripts play on top of all else
pub(crate) const ON_TOP: u8 = 2;

/// `XrRsStart`: how to play a motion.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Start {
    motion_id: u32,
    accrue: f32,
    /// Only for effects. That of a cycle is for the ones before it, see [`fade`].
    falloff: f32,
    power: f32,
    speed: f32,
    /// Cycles: grow from nothing instead of being there at once.
    mixing: i32,
    /// Cycles: play once.
    stop_at_end: i32,
    callback: Option<PlayCallback>,
    callback_param: *mut c_void,
    bone_or_part: u16,
    channel: u8,
}

/// `IKinematicsAnimated`
#[repr(C)]
pub struct Plays {
    pool: [Blend; POOL],
    parts: [PlayList; MAX_PARTS],
    effects: PlayList,
    /// How much each channel counts
    pub(super) factors: [f32; CHANNELS],
    /// `IUpdateTracksCallback`: who may move the motions on instead. Null for nobody
    instead: *mut c_void,
    /// `IBlendDestroyCallback`: who gets to know of the cycles that have faded out. Null for nobody
    ended: *mut c_void,
    body: *const Body,
    /// The same as `moves`, and how many files with motions there are
    known: *const Moves,
    files: u32,
    // From here on only for Rust
    /// `Update_LastTime`
    updated: u32,
    bones: RwLock<Box<[BoneList]>>,
    pub(super) moves: Arc<Moves>,
}

/// Safety, for all of these: `this` is a model that has not been freed, and so are its body and the C++ object. What is
/// called may do with it what the game likes, but for freeing it.
impl Plays {
    pub(in crate::graphics) unsafe fn new(moves: Arc<Moves>, body: *const Body) -> *mut Plays {
        Box::into_raw(Box::new(Plays {
            pool: core::mem::zeroed(),
            parts: [PlayList::EMPTY; MAX_PARTS],
            effects: PlayList::EMPTY,
            factors: [1.0; CHANNELS],
            instead: core::ptr::null_mut(),
            ended: core::ptr::null_mut(),
            body,
            known: Arc::as_ptr(&moves),
            files: moves.files() as u32,
            updated: 0,
            bones: RwLock::new(vec![BoneList::EMPTY; (*body).count()].into_boxed_slice()),
            moves,
        }))
    }
    pub(crate) unsafe fn body(this: *const Plays) -> *const Body {
        (*this).body
    }
    pub(crate) unsafe fn known<'a>(this: *const Plays) -> &'a Moves {
        &*(*this).known
    }
    /// `LL_PartBlend`: null after the last one
    pub(crate) unsafe fn blend(this: *const Plays, part: usize, n: usize) -> *mut Blend {
        let list = &(&(*this).parts)[part];
        list.as_slice().get(n).copied().unwrap_or(core::ptr::null_mut())
    }
    pub(crate) unsafe fn count(this: *const Plays, part: u32) -> u32 {
        let list = &(&(*this).parts)[part as usize];
        list.as_slice().len() as u32
    }
    /// `LL_IterateBlends`: all that play, effects too
    pub(crate) unsafe fn all(this: *mut Plays, mut each: impl FnMut(*mut Blend)) {
        let pool = (&raw mut (*this).pool).cast::<Blend>();
        (0..POOL).map(|i| pool.add(i)).filter(|&blend| (*blend).state != 0).for_each(&mut each)
    }
    pub(crate) unsafe fn set_instead(this: *mut Plays, whom: *mut c_void) {
        (*this).instead = whom;
    }
    pub(crate) unsafe fn set_ended(this: *mut Plays, whom: *mut c_void) {
        (*this).ended = whom;
    }
    pub(crate) unsafe fn has(this: *const Plays, blend: *const Blend) -> bool {
        let pool = (&raw const (*this).pool).cast::<Blend>();
        (0..POOL).any(|i| core::ptr::eq(pool.add(i), blend))
    }
    /// `PlayCycle` with what the motion itself says, in a part of the body or in its own. `speed` as a part of the usual one
    pub(crate) unsafe fn play_usual(this: *mut Plays, part: Option<u16>, motion_id: u32, mix: bool, speed: f32) -> *mut Blend {
        Self::play_told(this, part, motion_id, mix, speed, None, core::ptr::null_mut())
    }
    /// `PlayFX`. Nothing if there is no such motion
    pub(crate) unsafe fn play_usual_effect(this: *mut Plays, motion_id: u32, amount: f32) {
        if motion_id == NO_MOTION {
            return;
        }
        let how = &*super::moves::xr_rs_moves_definition(Self::known(this), motion_id);
        let start = Start {
            motion_id,
            accrue: how.accrue(),
            falloff: how.falloff(),
            power: how.power() * amount,
            speed: how.speed(),
            mixing: 0,
            stop_at_end: 0,
            callback: None,
            callback_param: core::ptr::null_mut(),
            bone_or_part: how.bone_or_part(),
            channel: 0,
        };
        xr_rs_plays_effect(this, &start);
    }

    /// `play_usual`, and `callback` hears when it has come to its end.
    pub(crate) unsafe fn play_told(
        this: *mut Plays, part: Option<u16>, motion_id: u32, mix: bool, speed: f32, callback: Option<PlayCallback>, whom: *mut c_void,
    ) -> *mut Blend {
        Self::play_in(this, part, motion_id, mix, speed, callback, whom, 0)
    }
    pub(crate) unsafe fn set_factor(this: *mut Plays, channel: usize, factor: f32) {
        (*this).factors[channel] = factor;
    }
    /// The same in any channel
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn play_in(
        this: *mut Plays, part: Option<u16>, motion_id: u32, mix: bool, speed: f32, callback: Option<PlayCallback>, whom: *mut c_void, channel: u8,
    ) -> *mut Blend {
        let how = &*super::moves::xr_rs_moves_definition(Self::known(this), motion_id);
        let start = Start {
            motion_id,
            accrue: how.accrue(),
            falloff: how.falloff(),
            power: 1.0,
            speed: how.speed() * speed,
            mixing: mix.into(),
            stop_at_end: how.stops().into(),
            callback,
            callback_param: whom,
            bone_or_part: part.unwrap_or(how.bone_or_part()),
            channel,
        };
        let _held = (*(*this).body).hold();
        Self::play(this, &start, &Moment::now())
    }
    /// Nobody uses it, or one of its motions, any more.
    pub(in crate::graphics) unsafe fn free(this: *mut Plays) {
        drop(Box::from_raw(this));
    }

    pub(super) unsafe fn lists<'a>(this: *const Plays) -> RwLockReadGuard<'a, Box<[BoneList]>> {
        (*this).bones.read().unwrap_or_else(PoisonError::into_inner)
    }

    unsafe fn change_lists(this: *mut Plays, change: impl FnOnce(&mut [BoneList])) {
        change(&mut (*this).bones.write().unwrap_or_else(PoisonError::into_inner));
    }

    /// `IBlend_Startup`, and empty lists for the bones: nothing plays any more, and the game does not hear of it.
    pub(in crate::graphics) unsafe fn restart(this: *mut Plays) {
        Self::change_lists(this, |lists| lists.iter_mut().for_each(|l| l.count = 0));
        (&raw mut (*this).pool).write_bytes(0, 1);
        for part in 0..MAX_PARTS {
            (*this).parts[part].count = 0;
        }
        (*this).effects.count = 0;
        (*this).factors = [1.0; CHANNELS];
        (*this).instead = core::ptr::null_mut();
    }

    /// The bones of a part, as numbers. `None` if the model does not have it.
    unsafe fn part<'a>(this: *mut Plays, part: u16) -> Option<&'a [u32]> {
        (*(&raw const (*this).moves)).part(part)
    }

    /// The bone and all below it
    unsafe fn branch<'a>(this: *const Plays, bone: u16) -> &'a [u16] {
        (*(*this).body).skeleton().branch(bone)
    }

    unsafe fn give(this: *mut Plays, bones: impl Iterator<Item = usize>, blend: *mut Blend) {
        Self::change_lists(this, |lists| bones.for_each(|b| lists[b].add(blend)));
    }

    unsafe fn take(this: *mut Plays, bones: impl Iterator<Item = usize>, blend: *mut Blend) {
        Self::change_lists(this, |lists| bones.for_each(|b| lists.get_mut(b).into_iter().for_each(|l| l.take_out(blend))));
    }

    unsafe fn free_blend(this: *mut Plays) -> Option<*mut Blend> {
        let pool = (&raw mut (*this).pool).cast::<Blend>();
        (0..POOL).map(|i| pool.add(i)).find(|&b| (*b).state == FREE_SLOT)
    }

    // ---- time --------------------------------------------------------------------------------

    /// `UpdateTracks`: moves everything on to this moment, or lets the game do it.
    pub(in crate::graphics) unsafe fn update(this: *mut Plays, now: &Moment) {
        if (*this).updated == now.time {
            return;
        }
        let passed = now.time.wrapping_sub((*this).updated);
        if !(*this).instead.is_null() {
            // The game may also say that it is not the time now.
            if (host().instead)((*this).instead, passed as f32 / 1000.0, this) {
                (*this).updated = now.time;
            }
        } else {
            (*this).updated = now.time;
            Self::step(this, passed.min(LONGEST) as f32 / 1000.0, false, false, now.frame);
        }
    }

    /// `LL_UpdateTracks`: moves everything on by `dt` seconds. Motions that have been moved in this frame wait, unless
    /// `force`. With `leave` those that have faded out stay.
    ///
    /// The game may start and stop motions of the same list while this goes through it. What happens then is that of the
    /// C++, which has an end of the list in its hand and gets a new one only after it has taken a motion out itself: motions
    /// that were added have to wait, and after some have gone, the last places are looked at although they are not in use
    /// any more. There is what was there before, so a motion may be met again.
    unsafe fn step(this: *mut Plays, dt: f32, force: bool, leave: bool, frame: u32) {
        for part in 0..MAX_PARTS {
            if Self::part(this, part as u16).is_none() {
                continue;
            }
            let list = &raw mut (*this).parts[part];
            let (mut i, mut end) = (0, (*list).as_slice().len());
            while i < end {
                let blend = (*list).items[i];
                if !force && (*blend).frame == frame {
                    i += 1;
                    continue;
                }
                (*blend).frame = frame;
                if Blend::update(blend, dt, (*blend).callback) && !leave {
                    if !(*this).ended.is_null() {
                        (host().ended)((*this).ended, blend);
                    }
                    (*blend).state = FREE_SLOT;
                    if let Some(bones) = Self::part(this, (*blend).bone_or_part) {
                        Self::take(this, bones.iter().map(|&b| b as usize), blend);
                    }
                    (*list).remove(i);
                    end = (*list).as_slice().len();
                } else {
                    i += 1;
                }
            }
        }
        // `LL_UpdateFxTracks`. The game does not hear of effects.
        let list = &raw mut (*this).effects;
        let mut i = 0;
        while let Some(&blend) = (*list).as_slice().get(i) {
            if Blend::update_fx(blend, dt) {
                Self::take(this, Self::branch(this, (*blend).bone_or_part).iter().map(|&b| b as usize), blend);
                (*list).remove(i);
            } else {
                i += 1;
            }
        }
    }

    // ---- starting and stopping ---------------------------------------------------------------

    /// `LL_CloseCycle`: stops the motions of these channels at once.
    unsafe fn close(this: *mut Plays, part: u16, channels: u8) {
        Self::close_those(this, part, |blend| is_in(channels, (*blend).channel));
    }

    /// `CloseAddCycles`: the motion on top of the others that has this number, or all of them for 0
    pub(crate) unsafe fn close_added(this: *mut Plays, part: u16, id: u16) {
        let _held = (*(*this).body).hold();
        Self::close_those(this, part, |blend| (*blend).channel == ON_TOP && (id == 0 || (*blend).add_id == id));
    }

    /// The number for one more motion on top of the others: the first that none of them has
    unsafe fn free_id(this: *const Plays, part: u16) -> u16 {
        let list = &raw const (*this).parts[part as usize];
        let is_taken = |id: u16| (*list).as_slice().iter().any(|&blend| (*blend).channel == ON_TOP && (*blend).add_id == id);
        (1..).find(|&id| !is_taken(id)).unwrap_or(u16::MAX)
    }

    unsafe fn close_those(this: *mut Plays, part: u16, goes: impl Fn(*mut Blend) -> bool) {
        if part as usize >= MAX_PARTS {
            return;
        }
        let list = &raw mut (*this).parts[part as usize];
        let mut i = 0;
        while let Some(&blend) = (*list).as_slice().get(i) {
            if !goes(blend) {
                i += 1;
                continue;
            }
            (*blend).state = FREE_SLOT;
            let Some(bones) = Self::part(this, (*blend).bone_or_part) else { return };
            Self::take(this, bones.iter().map(|&b| b as usize), blend);
            (*list).remove(i);
        }
    }

    /// `LL_PlayCycle`. Null if there is no room, or no such part or motion, and if it is for all parts.
    unsafe fn play(this: *mut Plays, start: &Start, now: &Moment) -> *mut Blend {
        const NOTHING: *mut Blend = core::ptr::null_mut();
        let part = start.bone_or_part;
        if start.motion_id == NO_MOTION {
            return NOTHING;
        }
        if part == NONE {
            for part in 0..MAX_PARTS as u16 {
                Self::play(this, &Start { bone_or_part: part, ..*start }, now);
            }
            return NOTHING;
        }
        if part as usize >= MAX_PARTS || Self::part(this, part).is_none() {
            return NOTHING;
        }
        // Those before it
        if start.channel == 0 {
            if start.mixing != 0 {
                fade(&(*this).parts[part as usize], start.falloff, 1);
            } else {
                Self::close(this, part, 1);
            }
        }
        Self::update(this, now);

        let Some(bones) = Self::part(this, part) else { return NOTHING };
        let count = (*(*this).body).count();
        if bones.iter().any(|&b| b as usize >= count) {
            panic!("! MODEL: missing bone/wrong armature? : {}", (*(*this).body).name().to_string_lossy());
        }
        let Some(length) = (*this).moves.length(start.motion_id, (*(*this).body).root() as usize) else { return NOTHING };
        let list = &raw mut (*this).parts[part as usize];
        if (*list).is_full() {
            return NOTHING; // The C++ would write over the length of the list.
        }
        let Some(blend) = Self::free_blend(this) else { return NOTHING };
        // IBlendSetup
        (*blend).state = ACCRUE;
        (*blend).amount = if start.mixing != 0 { EPS_S } else { 1.0 };
        (*blend).accrue = start.accrue;
        (*blend).falloff = 0.0;
        (*blend).power = 1.0;
        (*blend).speed = start.speed;
        (*blend).motion_id = start.motion_id;
        (*blend).time_current = 0.0;
        (*blend).time_total = length;
        (*blend).bone_or_part = start.bone_or_part;
        (*blend).stop_at_end = start.stop_at_end;
        (*blend).playing = 1;
        (*blend).stop_at_end_callback = 1;
        (*blend).callback = start.callback;
        (*blend).callback_param = start.callback_param;
        (*blend).channel = start.channel;
        (*blend).fall_at_end = (start.stop_at_end != 0 && start.channel > 1) as i32;
        let is_on_top = start.channel == ON_TOP;
        (*blend).add_id = if is_on_top { Self::free_id(this, part) } else { 0 };
        (*blend).skips_first = is_on_top && (*super::moves::xr_rs_moves_definition(Self::known(this), start.motion_id)).skips_first();

        Self::give(this, bones.iter().map(|&b| b as usize), blend);
        (*list).push(blend);
        blend
    }

    /// `LL_PlayFX`: for a bone and all below it. Null if there is no room, or no such motion or bone.
    unsafe fn play_effect(this: *mut Plays, start: &Start, now: &Moment) -> *mut Blend {
        const NOTHING: *mut Blend = core::ptr::null_mut();
        if start.motion_id == NO_MOTION || (*this).effects.as_slice().len() >= MAX_BLENDED {
            return NOTHING;
        }
        let bone = if start.bone_or_part == NONE { (*(*this).body).root() } else { start.bone_or_part };
        Self::update(this, now);

        if bone as usize >= (*(*this).body).count() {
            return NOTHING;
        }
        let Some(length) = (*this).moves.length(start.motion_id, bone as usize) else { return NOTHING };
        let Some(blend) = Self::free_blend(this) else { return NOTHING };
        // IFXBlendSetup
        (*blend).state = ACCRUE;
        (*blend).amount = EPS_S;
        (*blend).accrue = start.accrue;
        (*blend).falloff = start.falloff;
        (*blend).power = start.power;
        (*blend).speed = start.speed;
        (*blend).motion_id = start.motion_id;
        (*blend).time_current = 0.0;
        (*blend).time_total = length;
        (*blend).bone_or_part = bone;
        (*blend).playing = 1;
        (*blend).stop_at_end_callback = 1;
        (*blend).stop_at_end = 0;
        (*blend).callback = None;
        (*blend).callback_param = core::ptr::null_mut();
        (*blend).channel = 0;
        (*blend).fall_at_end = 0;
        ((*blend).add_id, (*blend).skips_first) = (0, false);

        Self::give(this, Self::branch(this, bone).iter().map(|&b| b as usize), blend);
        (*this).effects.push(blend);
        blend
    }
}

// ---- C interface, declared in src/Include/xrRender/KinematicsAnimated.h ------------------------------
//
// Safety, for all of these: as for the functions of [`Plays`]. `bone` is one of the model.

/// Moves one motion on by itself and calls nobody, for a look ahead (`CIKLimb::foot_matrix_predict`). True if it has faded out.
///
/// # Safety
/// `blend` must be a valid blend.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_look_ahead(blend: *mut Blend, dt: f32) -> bool {
    Blend::update(blend, dt, None)
}

/// `UpdateTracks`
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_plays_update(plays: *mut Plays) {
    let _held = (*Plays::body(plays)).hold();
    Plays::update(plays, &Moment::now());
}
/// `LL_UpdateTracks`
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_plays_step(plays: *mut Plays, dt: f32, force: bool, leave: bool) {
    let _held = (*Plays::body(plays)).hold();
    Plays::step(plays, dt, force, leave, Moment::now().frame);
}
/// `LL_CloseCycle`
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_close(plays: *mut Plays, part: u16, channels: u8) {
    let _held = (*Plays::body(plays)).hold();
    Plays::close(plays, part, channels);
}
/// `LL_PlayCycle`. Null if there is no room
///
/// # Safety
/// See the note above.
#[cfg(not(windows))] // only the rigs ask for it so
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_plays_cycle(plays: *mut Plays, start: &Start) -> *mut Blend {
    let _held = (*Plays::body(plays)).hold();
    Plays::play(plays, start, &Moment::now())
}
/// `LL_PlayFX`. Null if there is no room
///
/// # Safety
/// See the note above.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_plays_effect(plays: *mut Plays, start: &Start) -> *mut Blend {
    let _held = (*Plays::body(plays)).hold();
    Plays::play_effect(plays, start, &Moment::now())
}
/// `ID_Cycle` and `ID_FX`: a motion that has to be there, or the game stops.
///
/// # Safety
/// See the note above. `name` ends with a zero, or is null.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_need(plays: &Plays, name: *const c_char, kind: u32) -> u32 {
    let id = xr_rs_moves_find(&plays.moves, name, kind);
    if id == NO_MOTION {
        let what = if kind == Kind::Fx as u32 { "FX" } else { "cycle" };
        let name = if name.is_null() { c"" } else { CStr::from_ptr(name) };
        panic!("! MODEL [{}]: can't find {what}: [{}]", (*plays.body).name().to_string_lossy(), name.to_string_lossy());
    }
    id
}
/// `LL_BuldBoneMatrixDequatize`: adds the keys of what plays on a bone in these channels.
///
/// # Safety
/// See the note above. Only the counts of `table` have to be set.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_keys(plays: *const Plays, bone: u16, channels: u8, table: *mut KeyTable) {
    let lists = Plays::lists(plays);
    for &blend in lists[bone as usize].as_slice().iter().filter(|&&b| is_in(channels, (*b).channel)) {
        if let Some(motion) = (*plays).moves.motion((*blend).motion_id, bone as usize) {
            KeyTable::add(table, blend, &(*motion).open().view());
        }
    }
}
/// `LL_BoneMatrixBuild`: the matrices that these keys make of a bone.
///
/// # Safety
/// See the note above. `table` has as many keys as it says. `parent` is not in `to`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_matrix(plays: *const Plays, bone: u16, table: *const KeyTable, parent: &Matrix, to: *mut Instance) {
    let key = KeyTable::mix_poses(table, &(*plays).factors);
    let (transform, hidden) = Instance::matrices(to);
    pose_matrices(key, parent, (*(*plays).body).is_seen(bone as usize), transform, hidden);
}

// For the test programs alone

/// What moves a bone. Returns how many.
///
/// # Safety
/// See the note above. `out` has room for [`MAX_BLENDED`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_of_bone(plays: *const Plays, bone: u16, out: *mut *mut Blend) -> u32 {
    let lists = Plays::lists(plays);
    let list = lists[bone as usize].as_slice();
    out.copy_from_nonoverlapping(list.as_ptr(), list.len());
    list.len() as u32
}
/// # Safety
/// See the note above. There are `count` motions of this model, not more than [`MAX_BLENDED`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_plays_set_bone(plays: *mut Plays, bone: u16, list: *const *mut Blend, count: u32) {
    Plays::change_lists(plays, |lists| {
        lists[bone as usize].count = 0;
        (0..count as usize).for_each(|i| lists[bone as usize].push(*list.add(i)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn layouts_match_the_engine() {
        assert_eq!((size_of::<BoneList>(), size_of::<PlayList>()), (136, 520));
        assert_eq!(size_of::<Start>(), 56);
        assert_eq!([offset_of!(Plays, instead), offset_of!(Plays, body), offset_of!(Plays, files)], [28736, 28752, 28768]);
        assert_eq!([offset_of!(Plays, parts), offset_of!(Plays, effects), offset_of!(Plays, factors)], [25600, 28200, 28720]);
    }

    #[test]
    fn full_bone_drops_the_weakest() {
        let blank: Blend = unsafe { core::mem::zeroed() };
        let mut pool = [blank; MAX_BLENDED + 2];
        for (i, b) in pool.iter_mut().enumerate() {
            b.amount = if i == 3 || i == 5 { 0.1 } else { 0.5 };
        }
        pool[MAX_BLENDED + 1].fall_at_end = 1;
        let at = pool.as_mut_ptr();
        let mut list = BoneList::EMPTY;
        unsafe {
            for i in 0..MAX_BLENDED + 2 {
                list.add(at.add(i));
            }
            let left: Vec<_> = list.as_slice().iter().map(|b| b.offset_from(at)).collect();
            assert_eq!(left, [0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
        }
    }
}
