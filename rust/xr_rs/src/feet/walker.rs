//! `CIKLimbsController`: the feet of somebody in the world. The model tells them when its bones are where the animations want them,
//! which may be on any thread.

use super::ffi::{xr_rs_legs_free, xr_rs_legs_new, xr_rs_legs_play, xr_rs_legs_stand};
use super::ground::Found;
use super::legs::{Legs, Looked};
use super::world::Frame;
use crate::area::{self, target};
use crate::collide_form::pick_bone_and_normal;
use crate::graphics::hands::{self as models, Blend};
use crate::graphics::skeleton::body::Body;
use crate::object::{Kind, Object};
use crate::player::Player;
use crate::ragdoll::support::feet_of;
use crate::whole::everybody;
use core::ffi::{c_void, CStr};

/// The square of how far from the camera feet still look for the ground
const FAR: f32 = 3000.0;

pub(crate) struct Feet {
    object: Object,
    legs: *mut Legs,
}

fn frame_of(object: Object) -> Frame {
    // SAFETY: the engine has its data as long as there are objects.
    let time = unsafe { (*crate::engine_device::data()).time };
    Frame {
        object: object.place(),
        now_ms: time.global_ms,
        frame_ms: time.delta_ms,
        now: time.global,
        frame: time.delta,
        paused: crate::engine_device::is_paused(),
        is_eye: Player::of(object).is_some_and(|player| player.is_current() && player.has_first_eye()),
        align_free: false,
        blend_free: true,
        local_blending: false,
        collide_blend: false,
        warns: crate::game_settings::print_ik_warnings.get() != 0,
        shifts: true,
        random: core::ptr::from_ref(crate::whole::everybody().random()),
    }
}

/// What a ray meets in the level
unsafe extern "C-unwind" fn ray(who: *mut c_void, ray: *mut Found) -> bool {
    const CLIMBS: u32 = 1 << 5;
    const PASSABLE: u32 = 1 << 7;
    const STOPS_CHARACTERS: u32 = 1 << 12;

    let ray = &mut *ray;
    let Some(found) = area::pick(ray.pos, ray.dir, ray.range, target::OBJECT | target::STATIC, &[who]) else { return false };
    ray.at = found.range;
    ray.is_bone = !found.object.is_null();
    (ray.passes, ray.meets) = (false, false);
    let Some(thing) = Object::new(found.object) else {
        if let Some((corners, material)) = area::triangle(found.element) {
            ray.triangle = corners;
            let flags = crate::materials::at(material).map_or(0, |it| it.numbers().flags);
            ray.passes = flags & PASSABLE != 0 && flags & STOPS_CHARACTERS == 0 || flags & CLIMBS != 0;
        }
        return true;
    };
    // Feet go through whoever is alive or has been.
    if !thing.is(Kind::EntityAlive) {
        if let Some((at, normal)) = pick_bone_and_normal(thing.visual(), &thing.place(), found.element as u16, ray.pos, ray.dir, ray.range) {
            (ray.meets, ray.bone_at, ray.bone_normal) = (true, at, normal);
        }
    }
    true
}

fn tell(looked: &Looked, object: Object) {
    const REASONS: [&str; 7] = [
        "",
        "invalid blend state",
        "invalid motion ID",
        "invalid blend timing",
        "invalid blend weight or speed",
        "invalid foot-contact interval",
        "leg blend does not belong to this skeleton",
    ];
    // SAFETY: `Looked::name` gives texts of the model, which is there.
    let text = |text| unsafe { CStr::from_ptr(text) }.to_string_lossy();
    let name = |name: crate::configs::SharedStr| name.c_str().map_or(String::new(), |name| name.to_string_lossy().into_owned());
    crate::engine_cpp::say(format!(
        "! IK skipped: {}; object [{}] id [{}], section [{}], visual [{}], bone [{}], animation [{}], animation_set [{}]",
        REASONS[looked.wrong as usize],
        name(object.name()),
        object.id(),
        name(object.section()),
        name(object.visual_name()),
        text(looked.bone_name),
        text(looked.animation),
        text(looked.file)
    ));
}

/// `IKVisualCallback`: the bones of a model are where the animations want them.
unsafe extern "C-unwind" fn bones_are_ready(model: *const Body) {
    let Some(object) = Object::new(models::watcher(model.cast_mut())).filter(|it| it.is(Kind::PhysicsShellHolder)) else { return };
    let Some(feet) = feet_of(object.support()) else { return };
    if object.body().is_some() {
        return;
    }
    let (Some(center), Some(radius)) = (object.center(), object.radius()) else { return };
    let camera = (*crate::engine_device::data()).numbers.position;
    if !everybody().is_ball_seen(center, radius) || camera.sub(object.position()).square_magnitude() > FAR {
        return;
    }
    let mut looked = Looked::NOTHING;
    let own = models::bones(object.visual().cast());
    xr_rs_legs_stand(&mut *feet.legs, &frame_of(object), own, object.address(), ray, &mut looked);
    if looked.wrong != 0 && looked.tell {
        tell(&looked, object);
    }
}

impl Feet {
    /// # Safety
    /// The object has a model with animations, as long as it has these.
    pub(crate) unsafe fn new(object: Object) -> Feet {
        let model = models::bones(object.visual().cast());
        let legs = Box::into_raw(xr_rs_legs_new(model, &frame_of(object), crate::whole::line_of_config));
        object.watch(bones_are_ready, true);
        Feet { object, legs }
    }

    /// For any thread
    pub(crate) unsafe fn walk_as(&self, blend: *const Blend) {
        xr_rs_legs_play(&*self.legs, blend);
    }
}

impl Drop for Feet {
    fn drop(&mut self) {
        // SAFETY: nobody tells them any more then.
        unsafe {
            self.object.watch_no_more(bones_are_ready);
            xr_rs_legs_free(Some(Box::from_raw(self.legs)));
        }
    }
}
