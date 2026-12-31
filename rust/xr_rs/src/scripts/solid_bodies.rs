//! Bodies that the physics moves, as scripts see them: a shell of elements that joints hold together, the world that they are in, and
//! pushes that go on for a while. Was in `src/xrGame/physics_*_scripted.*` and `PHSimpleCallsScript.cpp`. What scripts have of each of
//! them is in [`crate::physics::for_scripts`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::bind::offer::{known, overload, New, Nothing, Out, Pointer, Read, Text};
use super::bind::whole::Whole;
use super::lua::State;
use crate::leftovers::calls;
use crate::engine_device;
use crate::math::Vec3;
use crate::net_packet::EPS_S;
use crate::physics::for_scripts::{self as bodies, About, By, Held};
use crate::physics::hands;
use crate::solids::rules::steps_in;
use core::ffi::CStr;

/// What scripts have of them
macro_rules! held {
    ($($name:ident)*) => {$(
        #[repr(transparent)]
        pub struct $name(Held);

        impl core::ops::Deref for $name {
            type Target = Held;
            fn deref(&self) -> &Held {
                &self.0
            }
        }
    )*};
}
held! { Shell Element Joint World }

/// `CPHCallOnStepCondition`: holds from a step of the physics on
#[repr(C)]
#[derive(Clone, Copy)]
pub struct When {
    step: u64,
    /// `CPHExpireOnStepCondition`: holds before it, and is over then
    until: bool,
}
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct Until(When);

/// `CPHConstForceAction`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Push {
    shell: *mut Shell,
    force: Vec3,
}
known!(Shell = "cphysics_shell_scripted@", Element = "cphysics_element_scripted@", Joint = "cphysics_joint_scripted@", World = "cphysics_world_scripted@", When, Until, Push);

unsafe fn element(shell: *mut Shell, by: By) -> Pointer<Element> {
    Pointer((*shell).part(by).cast())
}

unsafe fn joint(shell: *mut Shell, by: By) -> Pointer<Joint> {
    Pointer((*shell).joint(by).cast())
}

/// What scripts have of a body. Null if there is none
pub(crate) unsafe fn of_shell(shell: hands::Shell) -> *mut Shell {
    bodies::shell(shell).cast()
}

pub(super) unsafe fn world() -> *mut World {
    bodies::world().cast()
}

impl When {
    unsafe fn now(until: bool) -> Self {
        When { step: bodies::steps_so_far(), until }
    }

    unsafe fn in_steps(&mut self, steps: u64) {
        self.step = bodies::steps_so_far().wrapping_add(steps);
    }

    unsafe fn in_time(&mut self, seconds: f32) {
        self.in_steps(steps_in(seconds, bodies::step()));
    }

    /// As far ahead as `seconds` lies back
    unsafe fn since(&mut self, seconds: f32) {
        self.in_time((*engine_device::data()).time.global - seconds);
    }
}

/// # Safety
/// `l` is where scripts run.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_scripts_solid_bodies(l: *mut State) {
    offer_shell(l);
    offer_element(l);
    offer_joint(l);
    offer_pushes(l);
}

unsafe fn offer_shell(l: *mut State) {
    type S = *mut Shell;
    Whole::<Shell>::new(c"physics_shell")
        .functions(vec![
            (c"apply_force", vec![overload(|s: S, x: f32, y: f32, z: f32| {
                hands::force((*s).shell(), &Vec3::new(x, y, z));
                Nothing
            })]),
            (c"apply_torque", vec![overload(|s: S, x: f32, y: f32, z: f32| {
                hands::torque((*s).shell(), &Vec3::new(x, y, z));
                Nothing
            })]),
            (c"apply_rel_torque", vec![overload(|s: S, x: f32, y: f32, z: f32| {
                hands::own_torque((*s).shell(), &Vec3::new(x, y, z));
                Nothing
            })]),
            (c"set_force_exact_integration", vec![overload(|s: S| {
                (*s).be_exact();
                Nothing
            })]),
            (c"get_element_by_bone_name", vec![overload(|s: S, name: Text| element(s, By::BoneName(CStr::from_ptr(name.0))))]),
            (c"get_element_by_bone_id", vec![overload(|s: S, bone: u16| element(s, By::Bone(bone)))]),
            (c"get_element_by_order", vec![overload(|s: S, i: u16| {
                if i < (*s).part_count() { Ok(element(s, By::Order(i))) } else { Err("The body has no element with this number") }
            })]),
            (c"get_elements_number", vec![overload(|s: S| f64::from((*s).part_count()))]),
            (c"get_joint_by_bone_name", vec![overload(|s: S, name: Text| joint(s, By::BoneName(CStr::from_ptr(name.0))))]),
            (c"get_joint_by_bone_id", vec![overload(|s: S, bone: u16| joint(s, By::Bone(bone)))]),
            (c"get_joint_by_order", vec![overload(|s: S, i: u16| {
                if i < (*s).joint_count() { Ok(joint(s, By::Order(i))) } else { Err("The body has no joint with this number") }
            })]),
            (c"get_joints_number", vec![overload(|s: S| f64::from((*s).joint_count()))]),
            (c"block_breaking", vec![overload(|s: S| {
                (*s).block_breaking(true);
                Nothing
            })]),
            (c"unblock_breaking", vec![overload(|s: S| {
                (*s).block_breaking(false);
                Nothing
            })]),
            (c"is_breaking_blocked", vec![overload(|s: S| (*s).is_breaking_blocked())]),
            (c"is_breakable", vec![overload(|s: S| hands::is_breakable((*s).shell()))]),
            (c"get_linear_vel", vec![overload(|s: S, to: Out<Vec3>| {
                hands::speed((*s).shell(), to.0);
                Nothing
            })]),
            (c"set_linear_vel", vec![overload(|s: S, speed: Out<Vec3>| {
                hands::set_speed((*s).shell(), speed.0);
                Nothing
            })]),
            (c"get_angular_vel", vec![overload(|s: S, to: Out<Vec3>| {
                hands::spin((*s).shell(), to.0);
                Nothing
            })]),
            (c"set_angular_vel", vec![overload(|s: S, speed: Out<Vec3>| {
                hands::set_spin((*s).shell(), speed.0);
                Nothing
            })]),
            (c"freeze", vec![overload(|s: S| {
                (*s).freeze(true);
                Nothing
            })]),
            (c"unfreeze", vec![overload(|s: S| {
                (*s).freeze(false);
                Nothing
            })]),
            (c"set_scale", vec![
                overload(|s: S, scale: Vec3| {
                    (*s).set_scale(&scale);
                    Nothing
                }),
                overload(|s: S, scale: f32| {
                    (*s).set_scale(&Vec3::new(scale, scale, scale));
                    Nothing
                }),
            ]),
            (c"get_scale", vec![overload(|s: S| {
                New((*s).scale())
            })]),
            (c"get_mass", vec![overload(|s: S| hands::shell_mass((*s).shell()))]),
            // What cannot be divided by changes nothing.
            (c"set_velocity_divisors", vec![overload(|s: S, linear: f32, angular: f32| {
                if linear >= EPS_S && angular >= EPS_S {
                    hands::keep_speed((*s).shell(), linear, angular);
                }
                Nothing
            })]),
            (c"set_air_resistance", vec![overload(|s: S, linear: f32, angular: f32| {
                if linear >= 0.0 && angular >= 0.0 {
                    hands::resist_air((*s).shell(), linear, angular);
                }
                Nothing
            })]),
            (c"set_dynamic_limits", vec![overload(|s: S, linear: f32, angular: f32| {
                (*s).limit_speed(linear, angular);
                Nothing
            })]),
        ])
        .register(l, None);
}

unsafe fn offer_element(l: *mut State) {
    type E = *mut Element;
    Whole::<Element>::new(c"physics_element")
        .functions(vec![
            (c"apply_force", vec![overload(|e: E, x: f32, y: f32, z: f32| {
                (*e).force_part(&Vec3::new(x, y, z));
                Nothing
            })]),
            (c"apply_torque", vec![overload(|e: E, x: f32, y: f32, z: f32| {
                (*e).turn_part(&Vec3::new(x, y, z));
                Nothing
            })]),
            (c"is_breakable", vec![overload(|e: E| (*e).part_breaks())]),
            (c"get_linear_vel", vec![overload(|e: E, to: Out<Vec3>| {
                (*e).part_speed(false, to.0);
                Nothing
            })]),
            (c"get_angular_vel", vec![overload(|e: E, to: Out<Vec3>| {
                (*e).part_speed(true, to.0);
                Nothing
            })]),
            (c"get_mass", vec![overload(|e: E| (*e).part_mass())]),
            (c"get_density", vec![overload(|e: E| (*e).part_density())]),
            (c"get_volume", vec![overload(|e: E| (*e).part_volume())]),
            (c"fix", vec![overload(|e: E| {
                (*e).fix_part(true);
                Nothing
            })]),
            (c"release_fixed", vec![overload(|e: E| {
                (*e).fix_part(false);
                Nothing
            })]),
            (c"is_fixed", vec![overload(|e: E| (*e).is_part_fixed())]),
            (c"global_transform", vec![overload(|e: E| {
                New((*e).part_place())
            })]),
        ])
        .register(l, None);
}

unsafe fn offer_joint(l: *mut State) {
    type J = *mut Joint;
    unsafe fn anchor(j: J, about: About, x: f32, y: f32, z: f32) -> Nothing {
        (*j).set_anchor(about, x, y, z);
        Nothing
    }
    unsafe fn axis(j: J, about: About, x: f32, y: f32, z: f32, axis: i32) -> Nothing {
        (*j).set_axis(about, x, y, z, axis);
        Nothing
    }
    Whole::<Joint>::new(c"physics_joint")
        .functions(vec![
            (c"get_bone_id", vec![overload(|j: J| f64::from((*j).bone_of_joint()))]),
            (c"get_first_element", vec![overload(|j: J| Pointer((*j).part_of_joint(false).cast::<Element>()))]),
            // Scripts have always had to spell it like this.
            (c"get_stcond_element", vec![overload(|j: J| Pointer((*j).part_of_joint(true).cast::<Element>()))]),
            (c"set_anchor_global", vec![overload(|j: J, x: f32, y: f32, z: f32| anchor(j, About::World, x, y, z))]),
            (c"set_anchor_vs_first_element", vec![overload(|j: J, x: f32, y: f32, z: f32| anchor(j, About::First, x, y, z))]),
            (c"set_anchor_vs_second_element", vec![overload(|j: J, x: f32, y: f32, z: f32| anchor(j, About::Second, x, y, z))]),
            (c"get_axes_number", vec![overload(|j: J| f64::from((*j).axis_count()))]),
            (c"set_axis_spring_dumping_factors", vec![overload(|j: J, spring: f32, damping: f32, axis: i32| {
                (*j).set_springs(spring, damping, Some(axis));
                Nothing
            })]),
            (c"set_joint_spring_dumping_factors", vec![overload(|j: J, spring: f32, damping: f32| {
                (*j).set_springs(spring, damping, None);
                Nothing
            })]),
            (c"set_axis_dir_global", vec![overload(|j: J, x: f32, y: f32, z: f32, n: i32| axis(j, About::World, x, y, z, n))]),
            (c"set_axis_dir_vs_first_element", vec![overload(|j: J, x: f32, y: f32, z: f32, n: i32| axis(j, About::First, x, y, z, n))]),
            (c"set_axis_dir_vs_second_element", vec![overload(|j: J, x: f32, y: f32, z: f32, n: i32| axis(j, About::Second, x, y, z, n))]),
            (c"set_limits", vec![overload(|j: J, low: f32, high: f32, axis: i32| {
                (*j).set_limits(low, high, axis);
                Nothing
            })]),
            (c"set_max_force_and_velocity", vec![overload(|j: J, force: f32, speed: f32, axis: i32| {
                (*j).drive(force, speed, axis);
                Nothing
            })]),
            // These two give both numbers back, whatever the script gave for them. The first could never be called before.
            (c"get_max_force_and_velocity", vec![overload(|j: J, force: f32, speed: f32, axis: i32| {
                let (mut force, mut speed) = (force, speed);
                (*j).motor(axis, &mut force, &mut speed);
                (force, speed)
            })]),
            (c"get_limits", vec![overload(|j: J, low: f32, high: f32, axis: i32| {
                let (mut low, mut high) = (low, high);
                (*j).limits(axis, &mut low, &mut high);
                (low, high)
            })]),
            (c"get_axis_angle", vec![overload(|j: J, axis: i32| (*j).angle(axis))]),
            (c"get_axis_dir", vec![overload(|j: J, axis: i32, to: Out<Vec3>| {
                (*j).axis(axis, to.0);
                Nothing
            })]),
            (c"get_anchor", vec![overload(|j: J, to: Out<Vec3>| {
                (*j).anchor(to.0);
                Nothing
            })]),
            (c"is_breakable", vec![overload(|j: J| (*j).joint_breaks())]),
        ])
        .register(l, None);
}

unsafe fn offer_pushes(l: *mut State) {
    type W = *mut When;
    Whole::<When>::new(c"phcondition_callonstep")
        .made_by(|| When::now(false))
        .functions(vec![
            (c"set_step", vec![overload(|w: W, step: u64| {
                (*w).step = step;
                Nothing
            })]),
            (c"set_steps_interval", vec![overload(|w: W, steps: u64| {
                (*w).in_steps(steps);
                Nothing
            })]),
            (c"set_global_time_ms", vec![overload(|w: W, time: u32| {
                (*w).since(time as f32 / 1000.0);
                Nothing
            })]),
            (c"set_global_time_s", vec![overload(|w: W, time: f32| {
                (*w).since(time);
                Nothing
            })]),
            (c"set_time_interval_ms", vec![overload(|w: W, time: u32| {
                (*w).in_time(time as f32 / 1000.0);
                Nothing
            })]),
            (c"set_time_interval_s", vec![overload(|w: W, time: f32| {
                (*w).in_time(time);
                Nothing
            })]),
        ])
        .register(l, None);
    Whole::<Until>::new(c"phcondition_expireonstep").made_by(|| Until(When::now(true))).derived_from::<When>(0).register(l, None);
    // Scripts could never make one, and so not add one below: C++ asked for a body that they have no class for.
    Whole::<Push>::new(c"phaction_constforce")
        .made_or_refused_by(|shell: Pointer<Shell>, force: Read<Vec3>| {
            if shell.0.is_null() { Err("There is no body to push") } else { Ok(Push { shell: shell.0, force: *force.0 }) }
        })
        .register(l, None);
    Whole::<World>::new(c"physics_world")
        .functions(vec![
            (c"set_gravity", vec![overload(|_: *mut World, gravity: f32| {
                bodies::set_gravity(gravity);
                Nothing
            })]),
            (c"gravity", vec![overload(|_: *mut World| bodies::gravity())]),
            (c"add_call", vec![overload(|_: *mut World, when: Out<When>, push: Read<Push>| {
                let (when, push) = (*when.0, *push.0);
                calls::push((*push.shell).shell(), push.force, when.step, when.until);
                Nothing
            })]),
        ])
        .register(l, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_until_is_a_when() {
        assert_eq!((size_of::<When>(), size_of::<Until>(), size_of::<Push>()), (16, 16, 24));
    }
}
