//! `CCameraManager` and `CActorCameraManager`: the camera of a level and that of the player, the effects that move them or change
//! their picture, in which order these work, and when they go. From `src/xrEngine/CameraManager.cpp` and `src/xrGame/ActorEffector.cpp`.
//! What the effects do is in [`crate::view_effects`], the sums are in [`crate::camera`].
//!
//! An effect may add and remove others while it works or goes. So nothing of the lists is held during a call, and effects are
//! addresses until they are deleted. All of it is for the main thread.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::camera::{matrices, Camera, Effect, Goal, Map};
use crate::engine_device::{data, device::{device, Back}};
use crate::engine_settings::{psCamInert, psHUD_FOV};
use crate::game_settings::psCAM_ATTACHED_FOV;
use crate::graphics::color_maps::xr_rs_color_maps_show;
use crate::graphics::passes::PostEffects;
use crate::math::{Matrix, Vec3};
use crate::player_cameras::Cam;
use crate::view_effects::{self, parts, CameraEffect, CameraMotion, Goes, Now, PictureEffect, StrengthOf, Traits};
use crate::weather_config::Section;
use core::cell::{Cell, RefCell};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::rc::Rc;

/// `effCustomEffectorStartID`: kinds for effects of scripts begin here
const FIRST_FREE_KIND: i32 = 10000;
/// `cefDemo`
pub(crate) const DEMO: i32 = 0;

/// `CCameraEffect`: one effect of the camera. C++ reads the first part.
#[repr(C)]
pub struct CameraWork {
    /// Only one of a kind works at a time.
    kind: i32,
    pub(crate) life: f32,
    /// The hands move with the camera.
    moves_hands: bool,
    spare: [u8; 7],
    does: Box<CameraEffect>,
}

/// Whom to tell when it is over
type Then = unsafe extern "C-unwind" fn(who: *mut c_void);

/// `CPictureEffect`: one effect of the picture. C++ reads the first part.
#[repr(C)]
pub struct PictureWork {
    kind: i32,
    pub(crate) life: f32,
    /// It is mixed with others.
    mixes: bool,
    spare: [u8; 7],
    does: Box<PictureEffect>,
    then: Option<Then>,
    who: *mut c_void,
    /// What it looks like in full strength
    look: Effect,
}
const _: () = assert!(size_of::<CameraWork>() == 24 && core::mem::offset_of!(PictureWork, look) == 40);

pub(crate) struct Entry<W> {
    work: *mut W,
    /// Never used again, unlike an address
    number: u64,
}
impl<W> Clone for Entry<W> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<W> Copy for Entry<W> {}
type List<W> = RefCell<Vec<Entry<W>>>;

/// `SCamEffectorInfo`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Seen {
    pub camera: Camera,
    /// The camera of the game stays as it is.
    pub is_apart: bool,
    spare: [u8; 3],
}
const _: () = assert!(size_of::<Seen>() == 64);

/// What the picture looks like: the numbers, and the names of the colour maps
#[derive(Clone)]
struct Shown {
    look: Effect,
    maps: [Option<Rc<CStr>>; 2],
}

/// `pp_identity`: as if there was no effect
const NO_EFFECT: Effect = Effect {
    blur: 0.0,
    gray: 0.0,
    duality: [0.0; 2],
    noise: [0.0, 1.0, 30.0],
    color_base: [0.5; 3],
    color_gray: [0.333; 3],
    color_add: [0.0; 3],
    map_influence: 0.0,
    map_blend: 0.0,
};
/// `pp_zero`, which effects add to
const NOTHING: Effect =
    Effect { noise: [0.0; 3], color_base: [0.0; 3], color_gray: [0.0; 3], ..NO_EFFECT };
impl Shown {
    const NONE: Shown = Shown { look: NO_EFFECT, maps: [None, None] };
}

/// The camera with its effects. C++ reads the first two.
#[repr(C)]
pub struct Cameras {
    seen: Cell<Seen>,
    /// What the hands follow
    of_hands: Cell<Seen>,
    /// It is of the player and not of the level, which is what is seen after each update.
    of_player: bool,
    camera: List<CameraWork>,
    /// Added since the last update
    waiting: List<CameraWork>,
    picture: List<PictureWork>,
    numbers: Cell<u64>,
    shown: RefCell<Shown>,
}

fn place_of(c: &Camera) -> Matrix {
    Matrix { i: c.right, j: c.up, k: c.dir, c: c.at, ..Matrix::IDENTITY }
}
fn at<W>(list: &List<W>, i: usize) -> Option<Entry<W>> {
    list.borrow().get(i).copied()
}
fn place<W>(list: &List<W>, e: Entry<W>) -> Option<usize> {
    list.borrow().iter().position(|x| x.number == e.number)
}
fn take_out<W>(list: &List<W>, e: Entry<W>) {
    list.borrow_mut().retain(|x| x.number != e.number);
}

/// SAFETY: what is in the lists is there until it is released.
impl Entry<CameraWork> {
    fn kind(self) -> i32 {
        unsafe { (*self.work).kind }
    }
    fn traits(self) -> Traits {
        unsafe { (*self.work).does.traits() }
    }
}
impl Entry<PictureWork> {
    fn kind(self) -> i32 {
        unsafe { (*self.work).kind }
    }
}

/// Deletes it.
unsafe fn release_camera(e: Entry<CameraWork>) {
    drop(unsafe { Box::from_raw(e.work) });
}
/// Tells who waits for its end, and deletes it.
unsafe fn release_picture(e: Entry<PictureWork>) {
    unsafe {
        if let Some(then) = (*e.work).then {
            then((*e.work).who);
        }
        drop(Box::from_raw(e.work));
    }
}

impl Cameras {
    pub(crate) fn new(of_player: bool) -> Self {
        let seen = Seen {
            camera: Camera {
                dir: Vec3::new(0.0, 0.0, 1.0),
                up: Vec3::new(0.0, 1.0, 0.0),
                fov: 90.0,
                far: 100.0,
                aspect: 1.0,
                ..Camera::default()
            },
            ..Seen::default()
        };
        Cameras {
            seen: Cell::new(seen),
            of_hands: Cell::new(seen),
            of_player,
            camera: List::default(),
            waiting: List::default(),
            picture: List::default(),
            numbers: Cell::new(0),
            shown: RefCell::new(Shown::NONE),
        }
    }
    fn entry<W>(&self, work: *mut W) -> Entry<W> {
        self.numbers.set(self.numbers.get() + 1);
        Entry { work, number: self.numbers.get() }
    }

    /// `Direction`: where they look, with all effects
    pub(crate) fn direction(&self) -> Vec3 {
        self.seen.get().camera.dir
    }

    // ---- the lists ----

    fn camera_of_kind(&self, kind: i32) -> Option<Entry<CameraWork>> {
        self.camera.borrow().iter().copied().find(|e| e.kind() == kind)
    }
    pub(crate) fn picture_of_kind(&self, kind: i32) -> Option<Entry<PictureWork>> {
        self.picture.borrow().iter().copied().find(|e| e.kind() == kind)
    }
    pub(crate) fn has_camera(&self, kind: i32) -> bool {
        self.camera_of_kind(kind).is_some()
    }
    /// It works from the next update on.
    pub(crate) fn add_camera(&self, work: CameraWork) {
        self.add_camera_at(Box::into_raw(Box::new(work)));
    }
    fn add_camera_at(&self, work: *mut CameraWork) {
        let e = self.entry(work);
        self.waiting.borrow_mut().push(e);
    }
    /// Takes the place of another of its kind.
    pub(crate) fn add_picture(&self, work: *mut PictureWork) {
        let e = self.entry(work);
        self.remove_picture(e.kind());
        self.picture.borrow_mut().push(e);
    }
    fn drop_camera(&self, list: &List<CameraWork>, e: Entry<CameraWork>) {
        take_out(list, e);
        unsafe { release_camera(e) };
    }
    pub(crate) fn remove_camera(&self, kind: i32) {
        if let Some(e) = self.camera_of_kind(kind) {
            self.drop_camera(&self.camera, e);
        }
    }
    /// It stays in the list while others are told.
    pub(crate) fn remove_picture(&self, kind: i32) {
        if let Some(e) = self.picture_of_kind(kind) {
            unsafe { release_picture(e) };
            take_out(&self.picture, e);
        }
    }
    fn remove_hands(&self) {
        for list in [&self.camera, &self.waiting] {
            let mut i = 0;
            while let Some(e) = at(list, i) {
                if e.traits().of_hands {
                    self.drop_camera(list, e);
                } else {
                    i += 1;
                }
            }
        }
    }
    /// What was added since the last update comes in, instead of others of its kind.
    fn admit(&self) {
        let mut i = 0;
        while let Some(e) = at(&self.waiting, i) {
            self.remove_camera(e.kind());
            let mut camera = self.camera.borrow_mut();
            let place = if e.traits().sets_camera { camera.len() } else { 0 };
            camera.insert(place, e);
            i += 1;
        }
        self.waiting.borrow_mut().clear();
    }

    /// `camera_Matrix`: where the camera is, and `hud_camera_Matrix`: what the hands follow
    pub(crate) fn place(&self) -> Matrix {
        place_of(&self.seen.get().camera)
    }
    /// An effect that goes along a motion, which has to be there. `moves_hands`: the hands move with the camera.
    pub(crate) unsafe fn go_along(&self, kind: i32, motion: &CameraMotion, moves_hands: bool) {
        let (life, does) = unsafe { motion.open() };
        self.add_camera(CameraWork { moves_hands, ..CameraWork::new(kind, life, does) });
    }

    // ---- a frame ----

    /// `ProcessCameraEffector`. False: it is over.
    unsafe fn work(&self, e: Entry<CameraWork>, now: &Now) -> bool {
        let work = e.work;
        let does: *mut CameraEffect = unsafe { &raw mut *(*work).does };
        let life = unsafe { &raw mut (*work).life };
        let before = self.seen.get();
        let mut seen = before;
        let goes = unsafe {
            if CameraEffect::is_there(does, *life, now.run) { CameraEffect::update(does, &mut seen, &mut *life, now) } else { Goes::Over }
        };
        if goes == Goes::Over {
            // It may have gone meanwhile.
            if place(&self.camera, e).is_some() {
                unsafe { (*does).stay(&mut seen.camera) };
            }
            self.seen.set(seen);
            return false;
        }
        self.seen.set(seen);
        if goes == Goes::OnWithoutFocus {
            crate::game_around::xr_rs_focus_aim(None);
        }
        if self.of_player {
            let mut hands = self.of_hands.get();
            let moves = place(&self.camera, e).is_some_and(|_| unsafe { (*work).moves_hands });
            parts::hands_follow(&mut hands.camera, &before.camera, &seen.camera, moves);
            self.of_hands.set(hands);
        }
        true
    }

    /// Every effect moves the camera in turn.
    unsafe fn move_camera(&self, now: &Now) {
        if self.of_player {
            self.of_hands.set(self.seen.get());
        }
        if !self.camera.borrow().is_empty() {
            let mut i = 0;
            while let Some(e) = at(&self.camera, i) {
                let goes_on = unsafe { self.work(e, now) };
                // Others may have gone meanwhile, or itself.
                let Some(is_at) = place(&self.camera, e) else { continue };
                i = is_at;
                if goes_on {
                    i += 1;
                } else {
                    self.drop_camera(&self.camera, e);
                }
            }
            let mut seen = self.seen.get();
            seen.camera.straighten();
            self.seen.set(seen);
        }
        if self.of_player {
            let mut hands = self.of_hands.get();
            hands.camera.straighten();
            self.of_hands.set(hands);
        }
    }

    /// What this one makes of the picture. `None`: it is over
    unsafe fn look(e: Entry<PictureWork>, now: &Now) -> Option<Shown> {
        let mut to = Shown { look: NOTHING, maps: [None, None] };
        let w = e.work;
        unsafe {
            if let PictureEffect::Script(script) = &*(*w).does {
                let script = *script; // which can delete it
                return script.look(&mut to.look).then_some(to);
            }
            if !(*w).does.is_there((*w).life) {
                return None;
            }
            let share = (*w).does.update(&mut (*w).look, &NO_EFFECT, &mut (*w).life, now)?;
            to.look.lerp(&NO_EFFECT, &(*w).look, share);
            if let Some((name, map)) = (*w).does.of_file() {
                if to.look.noise[1] <= 0.0 {
                    crate::crash::fatal([b"noise.grain cant be zero! see postprocess ", name].concat());
                }
                to.maps[0] = map.cloned();
            }
        }
        Some(to)
    }

    /// From the last effect to the first
    unsafe fn change_picture(&self, now: &Now) {
        let mut all = Shown::NONE;
        let (mut works, mut alone) = (false, false);
        let there = self.picture.borrow().len();
        for i in (0..there).rev() {
            let Some(e) = at(&self.picture, i) else { continue };
            let Some(one) = (unsafe { Self::look(e, now) }) else {
                // A script can have taken it out.
                if place(&self.picture, e).is_some() {
                    self.remove_picture(e.kind());
                }
                continue;
            };
            works = true;
            let mixes = place(&self.picture, e).is_none_or(|_| unsafe { (*e.work).mixes });
            if !alone {
                match all.look.add(&one.look, all.maps[0].is_some(), one.maps[0].is_some()) {
                    Map::Keep => {}
                    Map::First => all.maps[0] = one.maps[0].clone(),
                    Map::Second => all.maps[1] = one.maps[0].clone(),
                }
                all.look.sub(&NO_EFFECT);
            }
            if !mixes {
                alone = true;
                all = one;
            }
        }
        if !works {
            all = Shown::NONE;
        }
        if all.look.noise[1].is_nan() || all.look.noise[1] < 0.0 {
            all.look.noise[1] = NO_EFFECT.noise[1];
        }
        *self.shown.borrow_mut() = all;
    }

    /// `Update`: the camera goes there. `far`: how far it sees
    pub(crate) unsafe fn looks_from(&self, at: Vec3, dir: Vec3, up: Vec3, fov: f32, aspect: f32, far: f32) {
        self.update(&Wanted { at, dir, up, fov, aspect, far, flags: 0 });
    }

    /// `Update`: the camera goes where the game wants it, and its effects work.
    unsafe fn update(&self, to: &Wanted) {
        let d = data();
        let (dt, [w, h]) = unsafe { ((*d).time.delta, (*d).size) };
        let goal = Goal {
            at: to.at,
            dir: to.dir,
            up: to.up,
            fov: to.fov,
            aspect: to.aspect,
            far: to.far,
            flags: to.flags,
            inertia: psCamInert.get(),
            dt,
            screen: (h as f32 * 0.5) / (w as f32 * 0.5),
        };
        let mut seen = self.seen.get();
        seen.camera.follow(&goal);
        seen.is_apart = false;
        self.seen.set(seen);
        let now = Now::of_frame();
        unsafe {
            self.move_camera(&now);
            self.change_picture(&now);
            if !self.seen.get().is_apart && !self.of_player {
                self.show((*data()).numbers.near);
            }
        }
        self.admit();
    }

    /// `UpdateFromCamera`: as far as the weather lets one see
    pub(crate) unsafe fn see_through(&self, at: Vec3, dir: Vec3, up: Vec3, [fov, aspect]: [f32; 2], flags: u32) {
        self.update(&Wanted { at, dir, up, fov, aspect, far: ffi::xr_rs_weather_far(), flags });
    }

    /// `ApplyDevice`: this is what is drawn.
    pub(crate) unsafe fn show(&self, near: f32) {
        let c = self.seen.get().camera;
        let n = unsafe { &raw mut (*data()).numbers };
        let mut fov = c.fov;
        unsafe {
            // The degrees of the second picture, if that is drawn now
            let second = &mut (*device()).second;
            second.knows_camera = second.is_drawn_in((*data()).frame);
            if let Some(shaders) = crate::persistent::for_shaders().filter(|_| second.knows_camera) {
                fov = shaders.hands[1];
            }
            let m = matrices(&c, fov, near, psHUD_FOV.get(), psCAM_ATTACHED_FOV.get());
            ((*n).position, (*n).direction, (*n).top, (*n).right) = (c.at, c.dir, c.up, c.right);
            ((*n).fov, (*n).aspect) = (fov, c.aspect);
            (*n).view = m.view;
            (*n).project = m.project;
            (*n).project_hud = m.project_hud;
            (*n).project_cam_attached = m.project_attached;
            (*n).project_icons = m.project_icons;
            (*device()).back = Back { view: m.inv_view, project: m.inv_project, project_hud: m.inv_project_hud };
            if crate::interface::main_menu::is_active() {
                return show_no_effect();
            }
        }
        let mut shown = self.shown.borrow_mut();
        shown.look.noise[1] = crate::math::scalar::clamp(shown.look.noise[1], crate::math::EPS_L, 1000.0);
        let name = |i: usize| shown.maps[i].as_ref().map_or(null(), |map| map.as_ptr());
        unsafe { tell_renderer(&shown.look, [name(0), name(1)]) };
    }
}

impl Cameras {
    /// `CCameraManager`
    pub(crate) fn begin(of_player: bool) -> *mut Cameras {
        let new = Box::into_raw(Box::new(Cameras::new(of_player)));
        if of_player { &OF_PLAYER } else { &OF_LEVEL }.store(new, Relaxed);
        new
    }
    /// # Safety
    /// It is from [`begin`](Self::begin).
    pub(crate) unsafe fn end(c: *mut Cameras) {
        for place in [&OF_PLAYER, &OF_LEVEL] {
            let _ = place.compare_exchange(c, null_mut(), Relaxed, Relaxed);
        }
        drop(Box::from_raw(c));
    }
}

/// How the last pass changes the picture from now on
unsafe fn tell_renderer(look: &Effect, maps: [*const c_char; 2]) {
    const EPS_S: f32 = crate::math::EPS_S;
    let mut to = PostEffects::new(look, EPS_S);
    unsafe {
        if !xr_rs_color_maps_show(maps[0], maps[1]) {
            to.map = 0.0; // The tables of colors are not loaded yet.
        }
        crate::graphics::renderer::set_post_effects(&to);
    }
}
/// `ResetPP`
pub(crate) unsafe fn show_no_effect() {
    unsafe { tell_renderer(&Effect { map_blend: 1.0, ..NO_EFFECT }, [null(), null()]) };
}

impl Drop for Cameras {
    /// Deletes the effects, whoever they belong to, without telling anyone.
    fn drop(&mut self) {
        for list in [&self.camera, &self.waiting] {
            for e in list.take() {
                unsafe { release_camera(e) };
            }
        }
        for e in self.picture.take() {
            drop(unsafe { Box::from_raw(e.work) });
        }
    }
}

impl Cameras {
    /// `RequestCamEffectorId`, `RequestPPEffectorId`: a number that no effect has
    pub(crate) fn free_camera(&self) -> i32 {
        free_kind(|kind| self.has_camera(kind))
    }
    pub(crate) fn free_picture(&self) -> i32 {
        free_kind(|kind| self.picture_of_kind(kind).is_some())
    }
}

/// The first number that no effect has
fn free_kind(taken: impl Fn(i32) -> bool) -> i32 {
    (FIRST_FREE_KIND..).find(|&kind| !taken(kind)).unwrap_or(FIRST_FREE_KIND)
}

impl CameraWork {
    pub(crate) fn new(kind: i32, life: f32, does: CameraEffect) -> Self {
        CameraWork { kind, life, moves_hands: true, spare: [0; 7], does: Box::new(does) }
    }
    /// Do the player's hands move with the camera?
    pub(crate) fn with_hands(self, moves_hands: bool) -> CameraWork {
        CameraWork { moves_hands, ..self }
    }
    /// How strong it is. Null if no script has made it
    pub(crate) unsafe fn power(it: *mut CameraWork) -> *mut f32 {
        view_effects::ffi::xr_rs_view_power(&raw mut *(*it).does)
    }
    /// Where a script wants the camera, if this is what follows that
    pub(crate) unsafe fn follow(&mut self, at: Vec3, turn: Vec3, smoothing: u32, shows_hands: bool, moves_hands: bool) {
        if let Some(follow) = view_effects::ffi::xr_rs_view_follow_of(&raw mut *self.does).as_mut() {
            follow.wish(at, turn, smoothing, shows_hands);
        }
        self.moves_hands = moves_hands;
    }
}
impl PictureWork {
    pub(crate) fn new(kind: i32, life: f32, does: Box<PictureEffect>, look: Effect) -> Self {
        PictureWork { kind, life, mixes: true, spare: [0; 7], does, then: None, who: null_mut(), look }
    }
    /// Null for other effects than files
    pub(crate) unsafe fn numbers(it: *mut PictureWork) -> *mut view_effects::parts::Picture {
        view_effects::ffi::xr_rs_look_numbers(&raw mut *(*it).does)
    }
}

/// Those of the player and of the level that is there
static OF_PLAYER: AtomicPtr<Cameras> = AtomicPtr::new(null_mut());
static OF_LEVEL: AtomicPtr<Cameras> = AtomicPtr::new(null_mut());
pub(crate) fn of_player() -> Option<&'static Cameras> {
    // SAFETY: as below
    unsafe { OF_PLAYER.load(Relaxed).as_ref() }
}
pub(crate) fn of_level() -> Option<&'static Cameras> {
    // SAFETY: they leave the place before they go, and only the main thread uses them.
    unsafe { OF_LEVEL.load(Relaxed).as_ref() }
}

/// `AddPPEffector` of the player: a picture from a file, which has to be there, as strong as `strength` says
pub(crate) unsafe fn show_player(kind: i32, name: &CStr, cyclic: bool, strength: &StrengthOf) {
    if let Some(cameras) = OF_PLAYER.load(Relaxed).as_ref() {
        cameras.add_picture(ffi::xr_rs_picture_work_of_file(kind, name.as_ptr(), cyclic, strength));
    }
}
/// `RemovePPEffector` of the player
pub(crate) unsafe fn hide_from_player(kind: i32) {
    if let Some(cameras) = OF_PLAYER.load(Relaxed).as_ref() {
        cameras.remove_picture(kind);
    }
}

pub(crate) fn set_of_player(to: *mut Cameras) {
    OF_PLAYER.store(to, Relaxed);
}

impl Cameras {
    /// The effect of that kind that works. Nobody else changes it while this is used.
    /// Stays at the same place until it is over
    pub(crate) fn add_and_keep(&self, work: CameraWork) -> *mut CameraWork {
        let work = Box::into_raw(Box::new(work));
        self.add_camera_at(work);
        work
    }
    pub(crate) fn remove_this(&self, work: *mut CameraWork) {
        ffi::xr_rs_cameras_remove_this(self, work);
    }
    pub(crate) unsafe fn follows(&self, c: &Cam) {
        self.update(&Wanted { at: c.at, dir: c.dir, up: c.up, fov: c.fov, aspect: c.aspect, far: ffi::xr_rs_weather_far(), flags: c.flags });
    }
    pub(crate) unsafe fn shows(&self, near: f32) {
        self.show(near);
    }
    /// `camera_Matrix`
    pub(crate) fn seen_by_eyes(&self) -> Matrix {
        let s = self.seen.get();
        Matrix { i: s.camera.right, j: s.camera.up, k: s.camera.dir, c: s.camera.at, ..Matrix::IDENTITY }
    }
    /// Where the hands see the world from
    pub(crate) fn seen_by_hands(&self) -> Matrix {
        let s = self.of_hands.get();
        Matrix { i: s.camera.right, j: s.camera.up, k: s.camera.dir, c: s.camera.at, ..Matrix::IDENTITY }
    }
    pub(crate) fn camera(&self, kind: i32) -> Option<&mut CameraWork> {
        // SAFETY: only the main thread has them, and it is there while it is in the list.
        self.camera_of_kind(kind).map(|e| unsafe { &mut *e.work })
    }
    #[allow(clippy::mut_from_ref)]
    pub(crate) fn picture(&self, kind: i32) -> Option<&mut PictureWork> {
        // SAFETY: as above
        self.picture_of_kind(kind).map(|e| unsafe { &mut *e.work })
    }
    /// What a section of the config says
    pub(crate) fn add_named(&self, kind: i32, section: &CStr, strength: &StrengthOf) {
        // SAFETY: a text that is there
        unsafe { ffi::xr_rs_cameras_add_named(self, kind, section.as_ptr(), strength) }
    }
    /// Those of the camera and of the picture
    pub(crate) fn remove(&self, kind: i32) {
        self.remove_camera(kind);
        self.remove_picture(kind);
    }
}

impl CameraWork {
    pub(crate) fn leaves_hands(self) -> Self {
        CameraWork { moves_hands: false, ..self }
    }
    pub(crate) fn does(&mut self) -> &mut CameraEffect {
        &mut self.does
    }
}

impl PictureWork {
    /// It fades with this speed.
    pub(crate) fn stop(&mut self, speed: f32) {
        ffi::xr_rs_picture_work_stop(self, speed);
    }
    /// Somebody is told when it is over.
    pub(crate) fn then(&mut self, then: Then, who: *mut c_void) {
        ffi::xr_rs_picture_work_then(self, then, who);
    }
}

/// `XrRsCameraWanted`: where the game wants the camera
#[repr(C)]
pub struct Wanted {
    at: Vec3,
    dir: Vec3,
    up: Vec3,
    fov: f32,
    aspect: f32,
    far: f32,
    flags: u32,
}

// ---- C interface, declared in src/xrEngine/CameraManager.h ----------------
#[allow(clippy::missing_safety_doc)] // The main thread, with what these gave.
pub(crate) mod ffi {
    use super::*;

    fn work<W>(e: Option<Entry<W>>) -> *mut W {
        e.map_or(null_mut(), |e| e.work)
    }

    #[no_mangle]
    extern "C" fn xr_rs_cameras_new(of_player: bool) -> *mut Cameras {
        Cameras::begin(of_player)
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_cameras_free(c: *mut Cameras) {
        Cameras::end(c);
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_cameras_update(c: &Cameras, to: &Wanted) {
        c.update(to);
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_cameras_show(c: &Cameras, near: f32) {
        c.show(near);
    }
    /// How far the weather lets one see
    #[no_mangle]
    pub(super) unsafe extern "C" fn xr_rs_weather_far() -> f32 {
        crate::environment::seen_from_afar().map_or(0.0, |(far, ..)| far)
    }

    #[no_mangle]
    extern "C" fn xr_rs_camera_work_new(kind: i32, life: f32, does: Box<CameraEffect>) -> *mut CameraWork {
        Box::into_raw(Box::new(CameraWork { kind, life, moves_hands: true, spare: [0; 7], does }))
    }
    /// `Valid`. A script may be told that it is over.
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_camera_work_is_there(w: *mut CameraWork) -> bool {
        CameraEffect::is_there(&raw mut *(*w).does, (*w).life, Now::of_frame().run)
    }
    /// What a section says: an effect of the picture, a camera that moves, or both
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_cameras_add_named(c: &Cameras, kind: i32, section: *const c_char, strength: &StrengthOf) {
        let lines = (*crate::engine_cpp::settings()).lines();
        let named = parts::Named::read(&Section::new(&lines, CStr::from_ptr(section)));
        if !named.picture.is_null() {
            let work = xr_rs_picture_work_of_file(kind, named.picture, named.picture_cyclic, strength);
            (*work).mixes = named.picture_overlaps;
            c.add_picture(work);
        }
        if !named.camera.is_null() {
            let (life, does) = CameraMotion::named(named.camera, named.camera_cyclic, strength).open();
            c.add_camera(CameraWork { moves_hands: named.camera_moves_hands != 0, ..CameraWork::new(kind, life, does) });
        }
    }
    #[no_mangle]
    unsafe extern "C-unwind" fn xr_rs_cameras_add(c: &Cameras, w: *mut CameraWork) {
        c.add_camera_at(w);
    }
    /// Null if none of that kind works. One that was only added since the last update does not count.
    #[no_mangle]
    pub(crate) extern "C-unwind" fn xr_rs_cameras_find(c: &Cameras, kind: i32) -> *mut CameraWork {
        work(c.camera_of_kind(kind))
    }
    #[no_mangle]
    extern "C-unwind" fn xr_rs_cameras_remove(c: &Cameras, kind: i32) {
        c.remove_camera(kind);
    }
    #[no_mangle]
    pub(super) extern "C-unwind" fn xr_rs_cameras_remove_this(c: &Cameras, w: *mut CameraWork) {
        let found = c.camera.borrow().iter().copied().find(|x| x.work == w);
        if let Some(e) = found {
            c.drop_camera(&c.camera, e);
        }
    }
    #[no_mangle]
    pub(crate) extern "C-unwind" fn xr_rs_cameras_remove_hands(c: &Cameras) {
        c.remove_hands();
    }
    #[no_mangle]
    extern "C-unwind" fn xr_rs_cameras_free_kind(c: &Cameras) -> i32 {
        free_kind(|kind| c.has_camera(kind))
    }

    /// `look` is what it looks like in full strength, or null for one that has it in its file.
    #[no_mangle]
    pub(crate) extern "C" fn xr_rs_picture_work_new(kind: i32, life: f32, does: Box<PictureEffect>, look: Option<&Effect>) -> *mut PictureWork {
        let look = look.copied().unwrap_or(Effect { noise: [0.0, 1.0, 10.0], ..NO_EFFECT });
        Box::into_raw(Box::new(PictureWork::new(kind, life, does, look)))
    }
    /// The file has to be there.
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_picture_work_of_file(kind: i32, name: *const c_char, cyclic: bool, strength: &StrengthOf) -> *mut PictureWork {
        let (life, does) = view_effects::picture_of_file(CStr::from_ptr(name), cyclic, strength);
        xr_rs_picture_work_new(kind, life, Box::new(does), None)
    }
    #[no_mangle]
    pub(super) extern "C" fn xr_rs_picture_work_then(w: &mut PictureWork, then: Then, who: *mut c_void) {
        (w.then, w.who) = (Some(then), who);
    }
    #[no_mangle]
    pub(crate) extern "C" fn xr_rs_picture_work_is_there(w: &PictureWork) -> bool {
        w.does.is_there(w.life)
    }
    /// It fades with this speed. One that cannot do that ends at once.
    #[no_mangle]
    pub(crate) extern "C" fn xr_rs_picture_work_stop(w: &mut PictureWork, speed: f32) {
        if !w.does.stop(speed) {
            w.life = 0.0;
        }
    }
    #[no_mangle]
    extern "C-unwind" fn xr_rs_cameras_picture_add(c: &Cameras, w: *mut PictureWork) {
        c.add_picture(w);
    }
    #[no_mangle]
    pub(crate) extern "C-unwind" fn xr_rs_cameras_picture_find(c: &Cameras, kind: i32) -> *mut PictureWork {
        work(c.picture_of_kind(kind))
    }
    #[no_mangle]
    pub(crate) extern "C-unwind" fn xr_rs_cameras_picture_remove(c: &Cameras, kind: i32) {
        c.remove_picture(kind);
    }
    #[no_mangle]
    extern "C-unwind" fn xr_rs_cameras_picture_free_kind(c: &Cameras) -> i32 {
        free_kind(|kind| c.picture_of_kind(kind).is_some())
    }
    /// The effect of a script goes, wherever it is.
    #[no_mangle]
    pub(crate) unsafe extern "C-unwind" fn xr_rs_cameras_picture_gone(who: *mut c_void) {
        let Some(c) = OF_PLAYER.load(Relaxed).as_ref() else { return };
        let found = c.picture.borrow().iter().copied().find(|e| matches!(&*(*e.work).does, PictureEffect::Script(s) if s.is_of(who)));
        if let Some(e) = found {
            take_out(&c.picture, e);
            drop(Box::from_raw(e.work));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fall(kind: i32, life: f32) -> *mut CameraWork {
        Box::into_raw(Box::new(CameraWork::new(kind, life, CameraEffect::fall_for_tests())))
    }
    fn kinds(c: &Cameras) -> Vec<i32> {
        c.camera.borrow().iter().map(|e| e.kind()).collect()
    }

    #[test]
    fn effects_come_with_the_next_update_and_replace_their_kind() {
        let c = Cameras::new(true);
        let first = fall(3, 1.0);
        c.add_camera_at(first);
        c.add_camera_at(fall(4, 1.0));
        assert!(!c.has_camera(3) && kinds(&c).is_empty());
        c.admit();
        assert_eq!(kinds(&c), [4, 3]);
        let second = fall(3, 2.0);
        c.add_camera_at(second);
        c.admit();
        assert_eq!(kinds(&c), [3, 4]);
        assert_eq!(c.camera_of_kind(3).unwrap().work, second);
        c.remove_camera(3);
        c.remove_camera(3);
        assert_eq!(kinds(&c), [4]);
        c.remove_hands();
        assert_eq!(kinds(&c), [4]);
        assert_eq!(free_kind(|kind| kind == FIRST_FREE_KIND), FIRST_FREE_KIND + 1);
    }

    #[test]
    fn an_effect_of_the_picture_that_does_not_mix_stands_alone() {
        unsafe extern "C-unwind" fn look(who: *mut c_void, to: &mut Effect) -> bool {
            let who = who as usize as f32;
            to.blur = who;
            to.noise = [who, 1.0, 1.0];
            who < 10.0
        }
        let script = |who: usize, mixes| {
            let does = Box::new(PictureEffect::Script(crate::view_effects::Script::new(look, who as *mut c_void)));
            Box::into_raw(Box::new(PictureWork { mixes, ..PictureWork::new(who as i32, 1.0, does, NO_EFFECT) }))
        };
        let now = Now::for_tests(0.1);
        let c = Cameras::new(true);
        for (who, mixes) in [(1, true), (2, true), (20, true)] {
            c.add_picture(script(who, mixes));
        }
        unsafe { c.change_picture(&now) };
        assert_eq!(c.shown.borrow().look.blur, 3.0);
        assert_eq!(c.shown.borrow().look.noise[0], 2.0);
        assert_eq!(c.picture.borrow().len(), 2, "20 was over");
        c.add_picture(script(4, false));
        unsafe { c.change_picture(&now) };
        assert_eq!(c.shown.borrow().look.blur, 4.0);
        unsafe { ffi_gone(&c, 4) };
        unsafe { c.change_picture(&now) };
        assert_eq!(c.shown.borrow().look.blur, 3.0);
    }
    unsafe fn ffi_gone(c: &Cameras, who: usize) {
        let e = c.picture_of_kind(who as i32).unwrap();
        take_out(&c.picture, e);
        drop(Box::from_raw(e.work));
    }

    #[test]
    fn hands_follow_only_the_player() {
        let now = Now::for_tests(0.1);
        for of_player in [false, true] {
            let c = Cameras::new(of_player);
            c.add_camera_at(fall(3, 0.0));
            c.admit();
            unsafe { c.move_camera(&now) };
            assert!(kinds(&c).is_empty(), "its time was over");
        }
    }
}
