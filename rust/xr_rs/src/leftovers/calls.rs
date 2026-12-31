//! Calls that wait until their moment comes, `CPHCommander`: those of scripts (`level.add_call`), the pushes that bodies
//! get for a while, and the marks and particles of contacts between bodies and the level. Contacts come from the thread
//! of the physics, so each list has its own lock. It is held while a call runs, and calls add and remove others, and
//! themselves.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ops::Deref;
use std::ptr::null;
use std::rc::Rc;

use crate::engine_device::data;
use crate::graphics::marking::xr_rs_mark_wall;
use crate::graphics::painter::xr_rs_painter_drop_shader;
use crate::graphics::shaders::Shader;
use crate::math::{Matrix, Vec3};
use crate::physics::hands;
use crate::reactions::shown::burst;
use crate::scripts::calls::{Function, Kept};
use crate::scripts::lua::State;
use crate::turn::Turn;

/// `CPhysicsShell`
pub type Shell = *mut c_void;
/// Counted for whoever has it
pub type Picture = *mut Shader;
/// `CDB::TRI`
pub type Triangle = *mut c_void;

/// How wide the mark of a contact is
const MARK_SIZE: f32 = 0.09;

/// `Device.dwTimeGlobal`
fn now() -> u32 {
    // SAFETY: it stays, and only a number is read.
    unsafe { (&raw const (*data()).time.global_ms).read_volatile() }
}

/// Places on the stack of a script: `condition` answers whether `action` is due. Both get `object`, which is 0 if there
/// is none.
#[derive(Clone, Copy)]
pub struct Asked {
    pub object: c_int,
    pub condition: c_int,
    pub action: c_int,
}

enum Call {
    /// Of a script. It runs once.
    Script { object: Option<Kept>, condition: Function, action: Function },
    /// `set_fastcall`: a script asks for it with every frame until it answers true. Each object has one.
    EachFrame { of: u16, asks: Function, value: Kept },
    /// Pushes a body until the step, or once from it on
    Push { shell: Shell, force: Vec3, step: u64, until: bool },
    Dust(Particles),
    /// Stays for a while after it was seen, so that there are not many at one place
    Splash(Particles, u32, RefCell<bool>),
    Mark { picture: Picture, at: Vec3, triangle: Triangle },
}

struct Particles {
    name: *const c_char,
    place: Matrix,
}

impl Particles {
    /// They fly along the normal.
    fn new(name: *const c_char, normal: Vec3, at: Vec3) -> Self {
        let (j, i) = normal.orthonormal_basis();
        Particles { name, place: Matrix { i, j, k: normal, c: at, ..Matrix::IDENTITY } }
    }

    fn play(&self) {
        burst(unsafe { CStr::from_ptr(self.name) }, &self.place, true, false)
    }
}

/// How long a splash keeps others away, in milliseconds
const SPLASH_TIME: u32 = 3000;
/// Two splashes nearer than this, seen from above, are one.
const SPLASH_DISTANCE: f32 = 0.2;

/// The function gets the object if there is one.
unsafe fn ask(function: &Function, object: Option<&Kept>) -> bool {
    match object {
        Some(object) => function.ask((object,)),
        None => function.ask(()),
    }
}

impl Call {
    /// Does it if it is due, and tells whether it is over.
    unsafe fn run(&self, steps: u64) -> bool {
        match self {
            Call::Script { object, condition, action } => {
                let is_due = ask(condition, object.as_ref());
                if is_due {
                    match object {
                        Some(object) => action.call((object,)),
                        None => action.call(()),
                    }
                }
                is_due
            }
            Call::EachFrame { asks, value, .. } => asks.ask((value,)),
            Call::Push { shell, force, step, until } => {
                let is_over = steps > *step;
                if *until || is_over {
                    hands::force(*shell, force);
                }
                is_over || shell.is_null() || !hands::is_active(*shell)
            }
            Call::Dust(particles) => {
                particles.play();
                true
            }
            Call::Splash(particles, gone_at, is_played) => {
                if !is_played.replace(true) {
                    particles.play();
                }
                now() > *gone_at
            }
            Call::Mark { picture, at, triangle } => {
                xr_rs_mark_wall(*picture, at, MARK_SIZE, triangle.cast(), 0.0, null());
                true
            }
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if let Call::Mark { picture, .. } = self {
            unsafe { xr_rs_painter_drop_shader(*picture) }
        }
    }
}

pub struct Calls {
    turn: Turn,
    waiting: RefCell<Vec<Rc<Call>>>,
}

// SAFETY: everything below takes the turn first, and no call leaves the list but to be dropped within it.
unsafe impl Sync for Calls {}

/// `ph_commander`: marks and particles of contacts
pub static CONTACTS: Calls = Calls::new();
/// `ph_commander_scripts`
pub static SCRIPTS: Calls = Calls::new();
/// `ph_commander_physics_worldstep`: with every step of the physics
pub static STEPS: Calls = Calls::new();

impl Calls {
    const fn new() -> Self {
        Calls { turn: Turn::new(), waiting: RefCell::new(Vec::new()) }
    }

    fn place(&self, call: &Rc<Call>) -> Option<usize> {
        self.waiting.borrow().iter().position(|other| Rc::ptr_eq(other, call))
    }

    fn add(&self, call: Call) {
        let _turn = self.turn.take();
        self.waiting.borrow_mut().push(Rc::new(call));
    }

    /// Runs all that are due. Those that are added meanwhile get their turn too. `steps`: how many the physics made
    pub fn update(&self, steps: u64) {
        let _turn = self.turn.take();
        let mut next = 0;
        loop {
            let Some(call) = self.waiting.borrow().get(next).cloned() else { return };
            let is_over = unsafe { call.run(steps) };
            if let Some(at) = self.place(&call) {
                next = at + !is_over as usize;
                if is_over {
                    let gone = self.waiting.borrow_mut().remove(at);
                    drop(gone);
                }
            }
        }
    }

    /// Scripts may be asked for that, and Lua cleans up when something goes, so nothing is borrowed.
    fn has(&self, is_wanted: impl Fn(&Call) -> bool) -> bool {
        let all = self.waiting.borrow().clone();
        all.iter().any(|call| is_wanted(call))
    }

    fn remove(&self, is_wanted: impl Fn(&Call) -> bool) {
        let _turn = self.turn.take();
        let all = self.waiting.borrow().clone();
        for call in all.into_iter().filter(|call| is_wanted(call)) {
            if let Some(at) = self.place(&call) {
                let gone = self.waiting.borrow_mut().remove(at);
                drop(gone);
            }
        }
    }

    pub fn clear(&self) {
        self.remove(|_| true)
    }
}

/// Those of scripts
impl Asked {
    unsafe fn is(self, l: *mut State, call: &Call) -> bool {
        let Call::Script { object, condition, action } = call else { return false };
        let same_object = match object {
            Some(object) => self.object != 0 && *object == Kept::of(l, self.object),
            None => self.object == 0,
        };
        same_object && action.0 == Kept::of(l, self.action) && condition.0 == Kept::of(l, self.condition)
    }

    /// `level.add_call`. `unique`: not if there is the same already
    ///
    /// # Safety
    /// They are on the stack of `l`, here and below.
    pub unsafe fn add(self, l: *mut State, unique: bool) {
        let _turn = SCRIPTS.turn.take();
        if unique && SCRIPTS.has(|call| self.is(l, call)) {
            return;
        }
        let kept = |at| Kept::of(l, at);
        SCRIPTS.add(Call::Script {
            object: (self.object != 0).then(|| kept(self.object)),
            condition: Function(kept(self.condition)),
            action: Function(kept(self.action)),
        });
    }

    pub unsafe fn remove(self, l: *mut State) {
        SCRIPTS.remove(|call| self.is(l, call))
    }
}

/// `level.remove_calls_for_object`
pub unsafe fn remove_of(l: *mut State, object: c_int) {
    let object = Kept::of(l, object);
    SCRIPTS.remove(|call| matches!(call, Call::Script { object: Some(of), .. } if *of == object))
}

/// `set_fastcall` for the object with this number
pub unsafe fn each_frame(l: *mut State, of: u16, asks: c_int, value: c_int) {
    let call = Call::EachFrame { of, asks: Function(Kept::of(l, asks)), value: Kept::of(l, value) };
    xr_rs_calls_forget_object(of);
    SCRIPTS.add(call);
}

/// Pushes the body with every step of the physics until `step`, or once after it.
pub fn push(shell: Shell, force: Vec3, step: u64, until: bool) {
    STEPS.add(Call::Push { shell, force, step, until })
}

/// The body goes.
pub fn forget_shell(shell: Shell) {
    STEPS.remove(|call| matches!(call, Call::Push { shell: of, .. } if *of == shell))
}

/// Those of contacts. The name has to stay.
pub fn dust(name: *const c_char, normal: Vec3, at: Vec3) {
    CONTACTS.add(Call::Dust(Particles::new(name, normal, at)))
}

/// Not where there is one already
pub fn splash(name: *const c_char, normal: Vec3, at: Vec3) {
    let _turn = CONTACTS.turn.take();
    let is_here = |call: &Call| {
        let Call::Splash(there, ..) = call else { return false };
        let d = there.place.c.sub(at);
        d.x * d.x + d.z * d.z < SPLASH_DISTANCE * SPLASH_DISTANCE
    };
    if !CONTACTS.has(is_here) {
        let gone_at = now().wrapping_add(SPLASH_TIME);
        CONTACTS.add(Call::Splash(Particles::new(name, normal, at), gone_at, RefCell::new(false)));
    }
}

/// Takes the picture.
pub fn mark(picture: Picture, at: Vec3, triangle: Triangle) {
    CONTACTS.add(Call::Mark { picture, at, triangle })
}

// ---- C interface, declared for C++ in src/xrGame/xr_rs_calls.h ----

/// `XrRsCalls`
#[repr(C)]
#[derive(Clone, Copy)]
pub enum Which {
    Contacts,
    Scripts,
    Steps,
}

impl Deref for Which {
    type Target = Calls;
    fn deref(&self) -> &Calls {
        match self {
            Which::Contacts => &CONTACTS,
            Which::Scripts => &SCRIPTS,
            Which::Steps => &STEPS,
        }
    }
}

/// Not for those of the steps, which the physics updates itself
pub(crate) fn update(which: Which) {
    which.update(0)
}

#[no_mangle]
pub extern "C-unwind" fn xr_rs_calls_clear(which: Which) {
    which.clear()
}

/// The object with this number goes, and `set_fastcall` for it ends.
#[no_mangle]
pub extern "C-unwind" fn xr_rs_calls_forget_object(id: u16) {
    SCRIPTS.remove(|call| matches!(call, Call::EachFrame { of, .. } if *of == id))
}

