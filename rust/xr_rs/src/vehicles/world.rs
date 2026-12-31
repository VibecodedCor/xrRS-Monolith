//! What cars, the helicopter and seats have in common
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::ride::Mouse;
use super::seats;
use crate::player::Player;
use crate::cars::yes;
use crate::engine_settings::{psMouseInvert, psMouseSens, psMouseSensVerticalK};
use crate::game_settings::g_fov;
use crate::interface::overlay::xr_rs_overlay_ahead;
use crate::items::{explosion, explosive::{self, Explosion}};
use crate::player_cameras::{Eyes, LOOKS_ALONG, STAYS_ON, TURNS_ALONG};
use crate::reactions::bone_effects;
use crate::weather_config::Section;
use crate::math::{Vec2, Vec3};
use crate::object::Object;
use crate::solids::{pieces::Pieces, Solid};
use crate::whole::Me;
use core::ffi::{c_void, CStr};
use core::mem::size_of;

/// `XrRsVehicleShot`
#[repr(C)]
pub struct Shot {
    pub from: Vec3,
    pub dir: Vec3,
    pub owner: u16,
    pub has_shells: bool,
    /// For its tracer
    pub number: i32,
}

/// `XrRsCarView`: through what the memory of a car sees
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct View {
    pub at: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
    /// Degrees
    pub fov: f32,
    pub aspect: f32,
    pub range: f32,
}

const _: () = {
    assert!(size_of::<Shot>() == 32 && size_of::<View>() == 48);
};

/// For a car, the helicopter or a seat
impl Me {
    /// Particles begin on a bone, or all that are there end.
    pub unsafe fn puff(self, particles: Option<&CStr>, bone: u16) {
        let (object, own) = (self.object, self.object.id());
        match particles {
            Some(name) => bone_effects::show(object, name, bone, own, bone_effects::FOREVER),
            None => bone_effects::let_end(object, own, bone),
        }
    }

    /// How a car or the helicopter explodes
    pub unsafe fn explosion(self) -> *mut Explosion {
        explosive::of(self.object).expect("it can explode")
    }

    pub unsafe fn pieces(self) -> *mut Pieces {
        self.object.pieces().expect("its class says so")
    }

    /// What its model says of how it explodes
    pub unsafe fn read_blast(self, ini: *mut c_void) {
        explosion::read_of(self.explosion(), ini, c"explosion");
    }
    /// It explodes where it is.
    pub unsafe fn blast(self) {
        explosion::announce(self.explosion(), self.object, self.object.position(), Vec3::new(0.0, 1.0, 0.0));
    }

    /// How far away is what the player looks at
    pub unsafe fn aim_range(self) -> f32 {
        (*xr_rs_overlay_ahead()).hit
    }

    /// `attach_Actor`, `detach_Actor`
    pub unsafe fn seat(self, who: Option<Object>) {
        seats::seat(self.object, who);
    }
    pub unsafe fn set_hint(self, hint: Option<&CStr>) {
        seats::set_hint(self.object, hint);
    }
    pub unsafe fn lock(self, from: &Section) {
        seats::lock(self.object, yes(from, c"lock_enter"), yes(from, c"lock_exit"));
    }

    /// Its body, if it has one
    pub fn body(self) -> *mut Solid {
        self.solid
    }
}

// ---- cameras -----------------------------------------------------------------------------

/// Which camera [`Camera::new`] makes. The first three are those of a car.
pub const FIRST: u32 = 0;
pub const CHASES: u32 = 1;
pub const FREE: u32 = 2;
pub const ON_SEAT: u32 = 3;

/// `kLEFT`, `kRIGHT`, `kUP` and `kDOWN`
const WAYS: [i32; 4] = [0, 1, 2, 3];

/// One of [`Eyes`], which C++ looks at too
pub struct Camera(*mut Eyes);

impl Camera {
    pub unsafe fn new(of: Me, which: u32, section: &CStr) -> Camera {
        let flags = match which {
            FIRST => TURNS_ALONG | STAYS_ON,
            CHASES => TURNS_ALONG,
            FREE => 0,
            _ => TURNS_ALONG | STAYS_ON | LOOKS_ALONG,
        };
        let number = if which < ON_SEAT { which as i32 } else { 0 };
        let camera = Camera(Box::into_raw(Eyes::new(of.object, matches!(which, FIRST | ON_SEAT), flags, number)));
        camera.load(section);
        camera
    }

    #[allow(clippy::mut_from_ref)]
    fn it(&self) -> &mut Eyes {
        // SAFETY: it is there as long as this, and nothing here calls anybody who looks at it.
        unsafe { &mut *self.0 }
    }

    pub fn raw(&self) -> *mut c_void {
        self.0.cast()
    }

    pub unsafe fn load(&self, section: &CStr) {
        self.it().read(section);
    }

    /// Left and right, up and down
    pub fn turned(&self) -> Vec2 {
        self.it().turned()
    }

    pub fn turn_to(&self, turned: Vec2) {
        self.it().turn_to(turned);
    }

    pub fn place(&self) -> Vec3 {
        self.it().place()
    }

    pub fn dir(&self) -> Vec3 {
        self.it().dir()
    }

    /// As long as a key is down
    pub unsafe fn move_by(&self, key: u32) {
        self.it().go(key as i32, 0.0);
    }

    /// `OnMouseMove`. `vertical`: how much more or less that is up and down
    pub unsafe fn hear(&self, dx: i32, dy: i32, vertical: f32) {
        let mut mouse = Mouse { vertical, ..self.mouse(dx, dy) };
        mouse.decide();
        let [left, right, up, down] = WAYS;
        if dx != 0 {
            self.it().go(if mouse.right < 0.0 { left } else { right }, mouse.right.abs());
        }
        if dy != 0 {
            self.it().go(if mouse.up > 0.0 { up } else { down }, mouse.up.abs());
        }
    }

    /// What the mouse would turn it by
    pub unsafe fn mouse(&self, dx: i32, dy: i32) -> Mouse {
        Mouse {
            dx,
            dy,
            fov: self.it().fov(),
            usual_fov: g_fov.get(),
            sens: psMouseSens.get(),
            sens_scale: 1.0,
            vertical: psMouseSensVerticalK.get(),
            is_inverted: psMouseInvert.get() & 1,
            right: 0.0,
            up: 0.0,
        }
    }

    /// It looks from there now, and the level is seen through it.
    pub unsafe fn look(&self, from: Vec3, aside: Vec3, fov: f32) {
        self.it().look(from, aside, fov);
    }

    /// The player sees through it. `nearest`: what is nearer is not seen. Below 0: as usual
    pub unsafe fn show(&self, nearest: f32) {
        self.it().show(nearest);
    }

    /// Whoever sits there has the head where this looks.
    pub unsafe fn turn_head(&self, player: Object) {
        let Vec2 { x, y } = self.turned();
        if let Some(player) = Player::of(player) {
            player.turns_head(-x, -y);
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: it is of this alone.
        drop(unsafe { Box::from_raw(self.0) });
    }
}
