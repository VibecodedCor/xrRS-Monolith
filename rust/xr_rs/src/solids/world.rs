//! What the things of [`super`] that are in Rust as a whole do with their objects.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::collide_form::xr_rs_form_of_model;
use crate::engine_device::card;
use crate::materials::index_of_name;
use crate::math::{Matrix, Vec3};
use crate::object::Object;
use crate::reactions::bone_effects;
use crate::scheduler::Planned;
use crate::scripts::listeners::Event;
use crate::configs::SharedStr;
use crate::things::change_model;
use crate::whole::{everybody, Deed, Me};
use core::ffi::CStr;
use core::mem::size_of;
use core::ptr::null_mut;

/// `XrRsWholeStruck` in `src/xrGame/xr_rs_whole_solids.h`: how hard, which way and where something ran into it, and the number of what it was
#[repr(C)]
pub struct Struck {
    pub power: f32,
    pub dir: *const Vec3,
    pub at: *const Vec3,
    pub source: u16,
}

const _: () = assert!(size_of::<Struck>() == 32);

/// Of [`What::Bumped`](crate::whole::What::Bumped)
pub unsafe fn struck<'a>(deed: Deed) -> &'a Struck {
    &*deed.with().cast()
}

impl Me {
    /// `shedule.t_min`, `shedule.t_max`: the milliseconds between two times that it thinks
    pub unsafe fn pace(self, time: u32) {
        Planned::set_pace(self.object.planned(), time, time);
    }

    /// A script has taken it over.
    pub unsafe fn has_script(self) -> bool {
        self.object.has_binder()
    }

    /// It is where the camera looks.
    pub unsafe fn may_be_seen(self) -> bool {
        let ball = (*self.object.in_tree()).body().sphere;
        everybody().is_ball_seen(ball.p, ball.r)
    }

    /// The triangles of its model are what can be hit.
    pub unsafe fn be_hit_by_mesh(self) {
        self.object.set_shape(null_mut());
        self.object.set_shape(xr_rs_form_of_model(self.object.address(), true));
    }

    /// It has no model any more, and nobody else gets that one.
    pub unsafe fn drop_model(self) {
        let object = self.object;
        object.set_shape(null_mut());
        let model = object.visual();
        object.set_visual(null_mut());
        card::give_back(model.cast(), true);
        change_model(object, SharedStr::NULL);
    }

    /// Scripts hear that it is hit.
    pub unsafe fn tell_hit(self, deed: Deed) {
        self.object.tell_hit(deed.blow());
    }

    /// Scripts hear that it is destroyed.
    pub unsafe fn tell_death(self, by: Option<Object>) {
        self.object.tell_death(by);
    }

    /// Scripts hear that its animation has come to its end, or to its start.
    pub unsafe fn tell_animation_end(self, is_end: bool) {
        self.object.tell(Event::ScriptAnimation, (is_end,));
    }

    /// `LoadParticles`: which bones can have effects
    pub unsafe fn load_effects(self) {
        bone_effects::load(self.object, self.model());
    }

    /// `StartParticles`, on all bones that can have them
    pub unsafe fn start_effects(self, name: &CStr, place: &Matrix) {
        bone_effects::show_turned(self.object, name, place);
    }

    pub unsafe fn has_effects(self) -> bool {
        bone_effects::play(self.object)
    }

    /// The number of a material
    pub unsafe fn material(self, name: &CStr) -> u16 {
        index_of_name(name.to_bytes())
    }
}
