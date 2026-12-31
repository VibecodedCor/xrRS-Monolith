//! `interactive_motion` and `imotion_position`: somebody dies the way an animation shows. The animation moves the bones and the body goes
//! where they are, as long as [`dying`](super::dying) finds that it can. Then the physics have the body, as fast as it was.
//!
//! The model calls this back while it calculates its bones, so everything in it can be changed by whoever has it.

use super::dying::{self, Dying, Falls, LAST_STEP};
use crate::graphics::hands::{self as models, Blend, Bones, Calculated, Callback, Instance, Moves, Tie, CUSTOM};
use crate::math::Matrix;
use crate::physics::contacts::Meeting;
use crate::physics::hands::{self as bodies, Shell};
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `XrRsDeathGame`: what the game does for the object that dies
#[repr(C)]
pub struct Game {
    /// `processing_activate`, `processing_deactivate`
    pub(crate) work: unsafe extern "C-unwind" fn(shell: Shell, on: bool),
    /// `XFORM`
    pub(crate) place: unsafe extern "C" fn(shell: Shell) -> *mut Matrix,
    /// `anim_bone_fix::callback`: holds a bone as it was in the bone above
    pub(crate) held: Callback,
}

/// `XrRsDeath`
pub struct Death {
    game: &'static Game,
    who: Cell<Who>,
    dying: Cell<Dying>,
    /// Which way it falls
    angle: Cell<f32>,
    /// What leads it, and the model knows it. Null if nothing does
    blend: Cell<*mut Blend>,
    /// Who was told of new bones before
    told: Cell<Option<Calculated>>,
    kept: RefCell<[Vec<(*mut Blend, Blend)>; 2]>,
    /// `fl_use_death_motion`, `fl_switch_dm_toragdoll`, `fl_started`
    is_led: Cell<bool>,
    is_let_go: Cell<bool>,
    is_started: Cell<bool>,
    /// The bones are being calculated for this: otherwise its animation stands still.
    goes_on: Cell<bool>,
}

#[derive(Clone, Copy)]
struct Who {
    shell: Shell,
    model: Bones,
    moves: Moves,
    motion: u32,
}

/// The deepest that a body was in something since it was looked at last, as the bits of a number
static DEPTH: AtomicU32 = AtomicU32::new(0);

unsafe extern "C-unwind" fn touches(_collides: *mut bool, _is_first: bool, touch: *mut Meeting, _one: *mut c_void, _other: *mut c_void) {
    let depth = (*touch).depth();
    if depth > f32::from_bits(DEPTH.load(Relaxed)) {
        DEPTH.store(depth.to_bits(), Relaxed);
    }
}

/// The animation is over.
unsafe extern "C-unwind" fn has_ended(blend: *mut Blend) {
    (*(*blend).callback_param.cast::<Death>()).is_let_go.set(true);
}

/// `rootbone_callback`: the first bone, turned the way the body falls
unsafe extern "C-unwind" fn turn_root(bone: *mut Instance) {
    let death = &*(*bone).callback_param().cast::<Death>();
    if death.goes_on.get() {
        models::turned(death.who.get().moves, bone, 0, death.blend.get(), &dying::turned(death.angle.get()));
    }
}

impl Falls for Death {
    fn keep(&self, place: usize) {
        // SAFETY of all these: whoever dies is there as long as it is led.
        let playing = unsafe { models::playing(self.who.get().moves) };
        self.kept.borrow_mut()[place] = playing.into_iter().map(|blend| (blend, unsafe { *blend })).collect();
    }
    fn put_back(&self, place: usize) {
        for &(blend, was) in &self.kept.borrow()[place] {
            unsafe { *blend = was };
        }
    }
    fn play(&self, seconds: f32) {
        unsafe { models::step(self.who.get().moves, seconds, true, true) };
        self.bones();
        unsafe { bodies::wake(self.who.get().shell, false) };
    }
    /// `force_calculate_bones`
    fn bones(&self) {
        let model = self.who.get().model;
        self.hold_bones(false);
        unsafe {
            models::branch(model, 0, &Matrix::IDENTITY);
            if let Some(told) = self.told.get() {
                let root = models::root(model);
                models::set_root(model, 0);
                told(model);
                models::set_root(model, root);
            }
        }
        self.hold_bones(true);
    }
    fn pose(&self) {
        unsafe { bodies::to_bones(self.who.get().shell) }
    }
    fn depth(&self) -> f32 {
        DEPTH.store(0, Relaxed);
        unsafe { bodies::look_around(self.who.get().shell) };
        f32::from_bits(DEPTH.load(Relaxed))
    }
    fn let_go(&self) {
        self.is_let_go.set(true);
    }
    fn is_let_go(&self) -> bool {
        self.is_let_go.get()
    }
}

/// SAFETY of all: what [`Death::set_up`] got is there until [`Death::end`].
impl Death {
    fn new(game: &'static Game) -> Death {
        let nobody = Who { shell: null_mut(), model: null_mut(), moves: null_mut(), motion: u32::MAX };
        Death {
            game,
            who: Cell::new(nobody),
            dying: Cell::default(),
            angle: Cell::new(0.0),
            blend: Cell::new(null_mut()),
            told: Cell::new(None),
            kept: RefCell::default(),
            is_led: Cell::new(false),
            is_let_go: Cell::new(false),
            is_started: Cell::new(false),
            goes_on: Cell::new(false),
        }
    }

    /// `disable_bone_calculation`: the bones that nobody asked to be called for, but for the first, stay where they are.
    fn hold_bones(&self, on: bool) {
        let model = self.who.get().model;
        for bone in 1..unsafe { models::bone_count(model) } {
            if self.tie(bone).whom.is_null() {
                unsafe { models::hold(model, bone, on) };
            }
        }
    }
    fn tie(&self, bone: u16) -> Tie {
        let mut tie = Tie { kind: 0, call: None, whom: null_mut(), overwrites: false };
        unsafe { models::tie_of(self.who.get().model, bone, &mut tie) };
        tie
    }
    fn with_dying(&self, act: impl FnOnce(&mut Dying, &Death)) {
        let mut dying = self.dying.get();
        act(&mut dying, self);
        self.dying.set(dying);
    }

    /// `play`. `instead` is the `IUpdateTracksCallback` that calls [`xr_rs_death_go_on`].
    unsafe fn play_from(&self, frame: f32, instead: *mut c_void) {
        let Who { shell, model, moves, motion } = self.who.get();
        let this: *mut c_void = (&raw const *self).cast_mut().cast();
        models::play_told(moves, motion, true, has_ended, this);

        self.is_started.set(true);
        self.told.set(models::on_ready(model));
        models::set_on_ready(model, None);
        models::set_instead(moves, instead);
        let is_mine = |&blend: &*mut Blend| (*blend).callback_param == this && (*blend).bone_or_part == 0;
        let mine = models::playing(moves).into_iter().rfind(is_mine);
        self.blend.set(mine.unwrap_or(null_mut()));
        match mine {
            Some(blend) => self.with_dying(|dying, _| dying.begin((*blend).time_total, (*blend).time_current, (*blend).speed)),
            None => self.is_let_go.set(true),
        }
        bodies::hear_touch(shell, true, touches);
        if !self.is_led.get() {
            return;
        }

        (self.game.work)(shell, true);
        bodies::wake(shell, false);
        bodies::lead_bones(shell, false);
        models::tie(model, 0, CUSTOM, turn_root, this, true); // the root may be another bone
        *bodies::frame(shell) = *(self.game.place)(shell);
        self.goes_on.set(false);
        self.hold_bones(true);
        self.with_dying(|dying, body| dying.look(body));
        if !self.is_let_go.get() {
            self.with_dying(|dying, body| dying.go_on(frame, body));
        }
        if self.is_let_go.get() {
            self.free();
        }
    }

    /// `update`: a frame
    unsafe fn update(&self) {
        if self.is_let_go.get() {
            return;
        }
        let model = self.who.get().model;
        self.goes_on.set(true);
        models::forget(model);
        models::calculate(model, false);
        self.goes_on.set(false);
        if self.is_let_go.get() {
            self.free();
        }
    }

    /// `switch_to_free`: the physics have it from now on.
    unsafe fn free(&self) {
        self.end();
        let Who { shell, model, .. } = self.who.get();
        bodies::shown(shell, (self.game.place)(shell));
        models::calculate_anew(model);
    }

    /// `state_end`
    unsafe fn end(&self) {
        let Who { shell, model, moves, .. } = self.who.get();
        self.is_let_go.set(false);
        self.is_led.set(false);
        self.is_started.set(false);

        (self.game.work)(shell, false);
        bodies::wake(shell, true);
        bodies::forget_forces(shell);
        bodies::follow_bones(shell, LAST_STEP, 10.0);
        bodies::hear_touch(shell, false, touches);
        self.goes_on.set(true);
        self.hold_bones(false);
        models::set_on_ready(model, self.told.get());
        models::untie(model, 0);

        // Bones that are held stay so, though the body leads its own again.
        let held = (0..models::bone_count(model)).map(|bone| (bone, self.tie(bone)));
        let held: Vec<(u16, Tie)> = held.filter(|(_, tie)| tie.call.is_some_and(|call| call as usize == self.game.held as usize)).collect();
        bodies::lead_bones(shell, true);
        for (bone, tie) in held {
            models::tie_as(model, bone, &Tie { kind: CUSTOM, overwrites: true, ..tie });
        }
        models::set_instead(moves, null_mut());

        let root = models::root(model);
        if root != 0 {
            let hide = |bone| {
                *models::bone_now(model, bone) = Matrix::IDENTITY;
                models::show(model, bone, false, false);
            };
            hide(0);
            let body = models::find(model, c"bip01".as_ptr());
            if body != u16::MAX && body != root {
                hide(body);
            }
        }
        models::calculate_anew(model);
    }
}

#[no_mangle]
pub extern "C" fn xr_rs_death_new(game: &'static Game) -> Box<Death> {
    Box::new(Death::new(game))
}

/// Whoever is led is let go first.
///
/// # Safety
/// The body and its model are still there if it is led.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_death_delete(death: *mut Death) {
    if (*death).is_started.get() {
        (*death).end();
    }
    drop(Box::from_raw(death));
}

/// # Safety
/// `model` is that of the shell, and stays as long as this is led, or until [`xr_rs_death_delete`].
#[no_mangle]
pub unsafe extern "C" fn xr_rs_death_set_up(death: &Death, shell: Shell, model: Bones, motion: u32, angle: f32) {
    death.who.set(Who { shell, model, moves: models::moves(model), motion });
    death.angle.set(angle);
    death.is_led.set(true);
}

/// # Safety
/// It has been set up.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_death_play(death: &Death, frame: f32, instead: *mut c_void) {
    death.play_from(frame, instead)
}

/// # Safety
/// It has been played.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_death_update(death: &Death) {
    death.update()
}

/// The model wants to move its animations on. False if it is to do that itself
///
/// # Safety
/// It has been played.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_death_go_on(death: &Death, frame: f32) -> bool {
    let goes_on = death.goes_on.get();
    if goes_on {
        death.with_dying(|dying, body| dying.go_on(frame, body));
    }
    goes_on
}

#[no_mangle]
pub extern "C" fn xr_rs_death_is_led(death: &Death) -> bool {
    death.is_led.get()
}

/// Only for the rig `oracle/rules`: how long the animation still leads the body
#[no_mangle]
pub extern "C" fn xr_rs_death_left(death: &Death) -> f32 {
    death.dying.get().left
}
