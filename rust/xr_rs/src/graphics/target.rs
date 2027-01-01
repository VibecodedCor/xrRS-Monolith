//! What the renderer draws into: made here, found by its name when somebody asks for it again, counted, freed when nobody
//! has it any more, and made anew after the screen has changed. Ported from `dx10SH_RT.cpp` and
//! `dx10ResourceManager_Resources.cpp`.
//!
//! C++ reads these objects as `CRT` (`SH_RT.h`) and counts them up itself. Shaders find each as a texture with its name, which
//! is a `CTexture`: that one is still made by C++. What Direct3D is asked for is in `gpu/dx11/card_pictures.rs`.

use crate::gpu::api::making::release;
use crate::gpu::api::memory::{self as card_memory, xr_rs_card_memory_add, xr_rs_card_memory_remove};
use crate::gpu::api::pictures::{self as card_pictures, xr_rs_card_target};
use crate::gpu::api::Object;
use crate::gpu::api::Device;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Relaxed},
};
use std::sync::Mutex;

/// A `CTexture`, or null
type Texture = *mut c_void;

/// `XrRsTargetHost`: the graphics card, and what C++ does with the texture of a target
#[repr(C)]
pub struct Host {
    pub(crate) device: Device,
    /// It is there. If not, targets get their pictures with [`xr_rs_targets_after_reset`].
    pub(crate) ready: bool,
    /// Samples at the places that all graphics cards have in common
    pub(crate) standard_pattern: bool,
    pub(crate) level_11: bool,
    /// The one with this name, counted for us
    pub(crate) texture: extern "C-unwind" fn(name: *const c_char) -> Texture,
    /// It shows this picture from now on, or none. How shaders see it
    pub(crate) show: extern "C-unwind" fn(Texture, surface: Object) -> Object,
    /// Takes our count back
    pub(crate) release: extern "C-unwind" fn(Texture),
    /// Gives a picture its name, for tools that show what the graphics card does
    pub(crate) tell_name: extern "C-unwind" fn(surface: Object, name: *const c_char),
    /// Direct3D has refused to make it
    pub(crate) refused: extern "C-unwind" fn(name: *const c_char, wish: &Wish, answer: i32),
}
impl Host {
    pub fn device(&self) -> Device {
        self.device
    }
}
/// `XrRsTargetWish`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    pub size: [u32; 2],
    /// `D3DFORMAT`
    pub format: u32,
    /// `u32::MAX`: one, and smaller pictures of itself
    pub samples: u32,
    /// Compute shaders write to it
    pub unordered: bool,
    pub mips: bool,
}

const NO_PICTURES: card_pictures::Target = card_pictures::Target { surface: null_mut(), colours: null_mut(), depth: null_mut(), unordered: null_mut() };

/// `CRT`
#[repr(C)]
pub struct Target {
    references: AtomicU32,
    pub format: u32,
    pub size: [u32; 2],
    /// All null if Direct3D refused
    pub is: card_pictures::Target,
    pub(super) texture: Texture,
    /// How shaders see it. It belongs to the texture.
    pub seen: Object,
    /// Those of `name`, for C++
    text: *const c_char,

    name: CString,
    wish: Wish,
    /// The next one that was made has a larger one
    made: u64,
}
const _: () = assert!(core::mem::offset_of!(Target, is) == 16 && core::mem::offset_of!(Target, text) == 64);

/// Direct3D 11 has no larger pictures.
const LARGEST: u32 = 16384;

impl Target {
    /// Gets its pictures, if it has none
    unsafe fn create(&mut self, host: &Host, made: &mut u64) {
        if !self.is.surface.is_null() {
            return;
        }
        *made += 1;
        self.made = *made;
        let w = self.wish;
        if w.size.iter().any(|&n| n > LARGEST) {
            return;
        }
        let ask = card_pictures::Ask {
            width: w.size[0],
            height: w.size[1],
            format: w.format,
            samples: w.samples,
            is_unordered: w.unordered,
            has_mips: w.mips,
            is_standard_pattern: host.standard_pattern,
            is_level_11: host.level_11,
        };
        let answer = xr_rs_card_target(host.device, &ask, &mut self.is);
        if answer < 0 {
            (host.refused)(self.text, &w, answer);
        }
        xr_rs_card_memory_add(card_memory::Kind::Targets, self.is.surface);
        (host.tell_name)(self.is.surface, self.text);
        self.texture = (host.texture)(self.text);
        self.seen = (host.show)(self.texture, self.is.surface);
    }
    /// Gives them back
    unsafe fn destroy(&mut self, host: &Host) {
        let texture = core::mem::replace(&mut self.texture, null_mut());
        self.seen = null_mut();
        if !texture.is_null() {
            (host.show)(texture, null_mut());
            (host.release)(texture);
        }
        let is = core::mem::replace(&mut self.is, NO_PICTURES);
        xr_rs_card_memory_remove(card_memory::Kind::Targets, is.surface);
        for object in [is.colours, is.depth, is.surface, is.unordered] {
            if !object.is_null() {
                release(object);
            }
        }
    }
}

/// All there are, by their names. C++ is called under this lock, and takes `CResourceManager::creationGuard` there. So nobody
/// who has that one may ask for a target.
#[derive(Default)]
struct All {
    targets: BTreeMap<CString, Address>,
    made: u64,
}
#[derive(Clone, Copy)]
struct Address(*mut Target);
// SAFETY: what it points to is only changed under the lock.
unsafe impl Send for Address {}

static ALL: Mutex<All> = Mutex::new(All { targets: BTreeMap::new(), made: 0 });
fn all() -> std::sync::MutexGuard<'static, All> {
    ALL.lock().unwrap_or_else(|e| e.into_inner())
}

/// The one with this name, or a new one. Counted for the caller.
/// # Safety
/// The graphics card in `host` is the one of all others.
pub unsafe fn make(host: &Host, name: &CStr, wish: &Wish) -> *mut Target {
    let all = &mut *all();
    if let Some(&Address(same)) = all.targets.get(name) {
        (*same).references.fetch_add(1, Relaxed);
        return same;
    }
    let mut target = Box::new(Target {
        references: 1.into(),
        format: wish.format,
        size: wish.size,
        is: NO_PICTURES,
        texture: null_mut(),
        seen: null_mut(),
        text: null_mut(),
        name: name.to_owned(),
        wish: *wish,
        made: 0,
    });
    target.text = target.name.as_ptr();
    if host.ready {
        target.create(host, &mut all.made);
    }
    let target = Box::into_raw(target);
    all.targets.insert(name.to_owned(), Address(target));
    target
}
/// Takes a count back. The last one goes only under the lock, so that nobody is given one that is about to go.
/// # Safety
/// `target` is a living one or null.
pub unsafe fn drop_one(host: &Host, target: *mut Target) {
    if target.is_null() {
        return;
    }
    let count = &(*target).references;
    if count.fetch_update(AcqRel, Relaxed, |n| (n > 1).then(|| n - 1)).is_ok() {
        return;
    }
    let mut all = all();
    if (*target).references.fetch_sub(1, AcqRel) != 1 {
        return;
    }
    all.targets.remove(&(*target).name);
    // Another one with this name would get the same texture, so it waits until this one has let it go.
    Box::from_raw(target).destroy(host);
}

// ---- C interface, only for rigs: xr_rs_target.h of oracle/common/last_layers.sh ----

/// The screen is about to change: all give their pictures back, but stay.
/// # Safety
/// Nobody draws.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_targets_before_reset(host: &Host) {
    for &Address(target) in all().targets.values() {
        (*target).destroy(host);
    }
}
/// All get new ones, as large as before and in the order in which they were made
/// # Safety
/// Nobody draws.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_targets_after_reset(host: &Host) {
    let all = &mut *all();
    let mut targets: Vec<Address> = all.targets.values().copied().collect();
    targets.sort_by_key(|t| (*t.0).made);
    for Address(target) in targets {
        (*target).create(host, &mut all.made);
    }
}
/// How many there are. `tell`, if it is not null, gets each with how many have it.
/// # Safety
/// `tell` asks for no target.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_targets_count(tell: Option<extern "C-unwind" fn(references: u32, name: *const c_char)>) -> u32 {
    let all = all();
    if let Some(tell) = tell {
        for (name, &Address(target)) in &all.targets {
            tell((*target).references.load(Relaxed), name.as_ptr());
        }
    }
    all.targets.len() as u32
}

// ---- for rigs only: C++ of theirs draws and asks ----

/// # Safety
/// See [`drop_one`].
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_target_drop(host: &Host, target: *mut Target) {
    drop_one(host, target);
}
