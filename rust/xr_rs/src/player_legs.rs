//! The legs that players see of themselves in the first person, and the whole body in their shadow: which model an outfit
//! gives them, how it follows the body, and where it stands. Was `src/xrGame/player_hud_legs.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs;
use crate::game_settings::{g_legs_enabled, legs_attach_to_camera, legs_fwd_offset, legs_spine_offset_y, showActorBody};
use crate::graphics::skeleton::body::{self, Body};
use crate::math::{Matrix, Vec3};
use crate::weather_config::{Config, Section};
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;
use std::ffi::CString;
use std::sync::Mutex;

/// `IKinematics*`
pub(crate) type Model = *mut Body;

/// `XrRsOwnLegs`. C++ reads all but the last. A script that is told of new legs may ask for them, so nothing here is borrowed then.
#[repr(C)]
pub struct Legs {
    /// Null if there are none
    seen: Cell<Model>,
    /// The whole body, only for shadows: they must not touch the hidden bones of the other one, which is drawn again after
    /// them (what shines, forward passes).
    shadow: Cell<Model>,
    at: Cell<Matrix>,
    kept: RefCell<Kept>,
}

#[derive(Default)]
struct Kept {
    /// What `seen` was made of
    made_of: CString,
    /// The section of the last outfit, and the model for it
    outfit: CString,
    model: CString,
    /// How far they stand before the camera, if the outfit says it
    ahead: Option<f32>,
}

/// `XrRsOwnLegsGame`
#[repr(C)]
pub struct Stage {
    pub(crate) make: unsafe extern "C-unwind" fn(*const c_char, &mut Made) -> Model,
    pub(crate) delete: unsafe extern "C-unwind" fn(Model),
    /// Tells the scripts that there are new legs for this section.
    pub(crate) tell: unsafe extern "C-unwind" fn(*const c_char),
    /// [`xr_rs_own_legs_pose`], or that of a rig
    pub(crate) pose: unsafe extern "C-unwind" fn(player: Model, seen: Model, shadow: Model, lower: f32),
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Made {
    Whole,
    Nothing,
    /// Made, but without bones, and gone again
    Boneless,
}

/// `XrRsOwnLegsNow`
#[repr(C)]
pub struct Now {
    pub(crate) body: Matrix,
    pub(crate) camera: Vec3,
    /// Section of what the player wears, or null
    pub(crate) outfit: *const c_char,
    /// The model of the player, or null
    pub(crate) model: Model,
    /// The player sits in no car and at no gun.
    pub(crate) walks: bool,
    /// The game is recorded, and the camera is somewhere else.
    pub(crate) recorded: bool,
    /// Only the shadow is drawn now. The bones have been moved already.
    pub(crate) for_shadow: bool,
}

const _: () = assert!(size_of::<Now>() == 104 && core::mem::offset_of!(Now, outfit) == 80 && core::mem::offset_of!(Legs, at) == 16);

/// Said once each
fn warn(text: String) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&text) {
        configs::log(format!("! [player_legs] {text}").as_bytes());
        said.push(text);
    }
}

/// The model for an outfit, or for a player without one
fn model_for<'a>(outfit: Option<Section<'a>>, player: Section<'a>) -> Option<&'a CStr> {
    let line = |of: Section<'a>, key: &CStr| of.ask_text(key, false);
    if let Some(outfit) = outfit {
        let own = line(outfit, c"legs_visual").or_else(|| line(outfit, c"actor_visual"));
        if own.is_some() {
            return own;
        }
        warn(format!("outfit [{}] has no legs_visual or actor_visual, fallback to default", outfit.name().to_string_lossy()));
    }
    let model = line(player, c"legs_visual").or_else(|| line(outfit.unwrap_or(player), c"visual"));
    if model.is_none() {
        warn("actor has no legs_visual or visual".into());
    }
    model
}

/// Legs stand under the camera and `ahead` of it, however far one looks up or down.
fn place(body: &Matrix, camera: Vec3, at_camera: bool, ahead: f32) -> Vec3 {
    let from = if at_camera { Vec3::new(camera.x, body.c.y, camera.z) } else { body.c };
    let forward = Vec3::new(body.k.x, 0.0, body.k.z).normalize_safe();
    from.mad(forward, ahead)
}

impl Legs {
    pub(crate) fn are_there(&self) -> bool {
        !self.seen.get().is_null()
    }

    pub(crate) fn place(&self) -> Matrix {
        self.at.get()
    }
    /// The same for who reads it later. It is there as long as these legs.
    pub(crate) fn kept_place(&self) -> *const Matrix {
        self.at.as_ptr()
    }

    /// The model to draw, or null
    pub(crate) fn model(&self, for_shadow: bool) -> Model {
        if for_shadow { self.shadow.get() } else { self.seen.get() }
    }

    fn new() -> Legs {
        Legs { seen: Cell::new(null_mut()), shadow: Cell::new(null_mut()), at: Cell::new(Matrix::IDENTITY), kept: RefCell::default() }
    }

    fn drop_models(&self, stage: &Stage) {
        for model in [&self.seen, &self.shadow] {
            let model = model.replace(null_mut());
            if !model.is_null() {
                // SAFETY: it is from `make`, and nobody has it any more.
                unsafe { (stage.delete)(model) };
            }
        }
        self.kept.borrow_mut().made_of = CString::default();
    }

    /// Sees what the player wears. False if there is no model for it.
    fn dress(&self, outfit: Option<&CStr>, config: &Config) -> bool {
        const PLAYER: &CStr = c"actor";
        let section = outfit.unwrap_or(PLAYER);
        let mut kept = self.kept.borrow_mut();
        if *kept.outfit == *section {
            return true;
        }
        kept.outfit = section.into();
        let Some(model) = model_for(outfit.map(|name| Section::new(config, name)), Section::new(config, PLAYER)) else { return false };
        kept.model = model.into();
        true
    }

    /// False if the models cannot be made
    fn make(&self, config: &Config, stage: &Stage) -> bool {
        let (outfit, model) = {
            let kept = self.kept.borrow();
            if !self.seen.get().is_null() && kept.made_of == kept.model {
                return true;
            }
            (kept.outfit.clone(), kept.model.clone())
        };
        self.drop_models(stage);
        for to in [&self.seen, &self.shadow] {
            let mut made = Made::Whole;
            // SAFETY: a name, and C++ writes one of the numbers.
            let new = unsafe { (stage.make)(model.as_ptr(), &mut made) };
            if made != Made::Whole {
                self.drop_models(stage);
                let model = model.to_string_lossy();
                warn(if made == Made::Nothing { format!("failed to create model [{model}]") } else { format!("model [{model}] is not a skeleton") });
                return false;
            }
            to.set(new);
        }
        {
            let mut kept = self.kept.borrow_mut();
            kept.made_of = model;
            kept.ahead = Section::new(config, &outfit).float_if(c"legs_fwd_offset");
        }
        // SAFETY: a name
        unsafe { (stage.tell)(outfit.as_ptr()) };
        true
    }

    /// True if they stand somewhere now, false if there are none.
    ///
    /// # Safety
    /// What `now` points to is there.
    unsafe fn update(&self, now: &Now, config: &Config, stage: &Stage) -> bool {
        // While a picture is drawn nothing is made or dropped: scripts run on another thread then, and new legs are told to them.
        if now.for_shadow {
            if self.are_there() {
                self.stands(now);
            }
            return self.are_there();
        }
        let outfit = (!now.outfit.is_null()).then(|| unsafe { CStr::from_ptr(now.outfit) });
        if g_legs_enabled.get() == 0 || showActorBody.get() != 0 || !now.walks || !self.dress(outfit, config) {
            self.drop_models(stage);
            return false;
        }
        if !self.make(config, stage) {
            return false;
        }
        let (seen, shadow) = (self.seen.get(), self.shadow.get());
        if ![now.model, seen, shadow].contains(&null_mut()) {
            unsafe { (stage.pose)(now.model, seen, shadow, legs_spine_offset_y.get()) };
        }
        self.stands(now);
        true
    }
    fn stands(&self, now: &Now) {
        let ahead = self.kept.borrow().ahead.unwrap_or_else(|| legs_fwd_offset.get());
        let at_camera = legs_attach_to_camera.get() != 0 && !now.recorded;
        self.at.set(Matrix { c: place(&now.body, now.camera, at_camera, ahead), ..now.body });
    }
}

// ---- C interface: player_hud_legs.h ----

/// Moves the bones like those of the player. The legs lose what is above them, from the spine on, which is `lower` meanwhile.
///
/// # Safety
/// The models are there.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_own_legs_pose(player: Model, seen: Model, shadow: Model, lower: f32) {
    // SAFETY: as above, and the bones are those that the model has.
    unsafe {
        body::xr_rs_bones_calculate(&*player, true);
        body::xr_rs_bones_copy_pose(&*shadow, player);
        let legs = &*seen;
        body::xr_rs_bones_copy_pose(legs, player);
        let bone = |name: &CStr| Some(body::xr_rs_bones_find(legs, name.as_ptr())).filter(|&bone| bone != u16::MAX);
        if let Some(spine) = bone(c"bip01_spine") {
            // The bone above it stays there: what hangs on it otherwise is lower as well.
            let above = legs.up(spine).nth(1).unwrap_or(spine);
            let matrices = legs.first().add(above.into()).cast::<Matrix>(); // first where it is seen, then where it is hidden
            let above = matrices.add(if legs.is_seen(above) { 0 } else { 1 });
            (*above).c.y += lower;
            body::xr_rs_bones_branch(legs, spine, &*above);
        }
        for name in [c"bip01_neck", c"bip01_l_upperarm", c"bip01_r_upperarm"] {
            if let Some(bone) = bone(name) {
                body::xr_rs_bones_show(legs, bone, false, true);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_rs_own_legs_new() -> Box<Legs> {
    Box::new(Legs::new())
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn xr_rs_own_legs_drop_models(legs: &Legs, stage: &Stage) {
    legs.drop_models(stage)
}

/// # Safety
/// See [`Legs::update`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn xr_rs_own_legs_update(legs: &Legs, now: &Now, config: &Config, stage: &Stage) -> bool {
    unsafe { legs.update(now, config, stage) }
}
