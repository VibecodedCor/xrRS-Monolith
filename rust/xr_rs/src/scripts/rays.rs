//! What scripts do with rays through the level: the class `ray_pick`, what a ray has hit (`rq_result`) with the material of the wall there,
//! and `level.ray_pick`, `level.pick_material` and `level.get_target_result`. The ray itself is [`area::pick`].

use super::bind::offer::{fields, free, known, offer_in, overload, Choice, New, Out, Pointer, Text};
use super::bind::whole::Whole;
use super::lua::State;
use super::owners::Try;
use super::records::GameObject;
use super::objects::there;
use super::sight;
use super::surroundings::level;
use crate::area::{self, Found as Hit};
use crate::cdb::{LevelModel, Tri};
use crate::materials::{self, Material};
use crate::math::Vec3;
use crate::object::Object;
use crate::the_level;
use core::ffi::{c_int, c_void};
use core::ptr::{null, null_mut};

/// What a ray goes through and what stops it, `collide::rq_target`
const TARGETS: [(&core::ffi::CStr, c_int); 7] =
    [(c"rqtNone", 0), (c"rqtObject", 1), (c"rqtStatic", 2), (c"rqtShape", 4), (c"rqtObstacle", 8), (c"rqtBoth", 3), (c"rqtDyn", 13)];
const WALLS: i32 = 2;

/// `rq_result`. The numbers of the material are 0 until something was hit.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Found {
    object: Pointer<GameObject>,
    range: f32,
    element: i32,
    material: Text,
    flags: u32,
    friction: f32,
    damping: f32,
    spring: f32,
    bounce_start_velocity: f32,
    bouncing: f32,
    flotation: f32,
    shoot: f32,
    shoot_mp: f32,
    bounce_damage: f32,
    injurious: f32,
    transparency: f32,
    occlusion: f32,
    density: f32,
}

/// `ray_pick`
pub struct Ray {
    start: Vec3,
    way: Vec3,
    range: f32,
    targets: i32,
    found: Found,
    ignored: Vec<*mut c_void>,
}

/// These classes only have numbers
pub struct TargetKinds;
pub struct Whose;
known!(Found, Ray, TargetKinds = "rq_target@collide@", Whose = "ETraceTarget@");

/// What scripts have of an object, or null
///
/// # Safety
/// It is there, or null.
pub(crate) unsafe fn object_for_scripts(object: *mut c_void) -> Pointer<GameObject> {
    Object::new(object).map_or(Pointer(null_mut()), |object| object.for_scripts())
}

/// The triangle of the level with this number
fn face<'a>(number: i32) -> Option<(&'a LevelModel, &'a Tri)> {
    let level = area::level()?;
    Some((level, level.tris().get(usize::try_from(number).ok()?)?))
}

/// What it is of
fn material_of(number: i32) -> Option<&'static Material> {
    materials::at((face(number)?.1.dummy & 0x3fff) as u16)
}

const NOTHING: Found = Found {
    object: Pointer(null_mut()),
    range: 0.0,
    element: 0,
    material: Text(null()),
    flags: 0,
    friction: 0.0,
    damping: 0.0,
    spring: 0.0,
    bounce_start_velocity: 0.0,
    bouncing: 0.0,
    flotation: 0.0,
    shoot: 0.0,
    shoot_mp: 0.0,
    bounce_damage: 0.0,
    injurious: 0.0,
    transparency: 0.0,
    occlusion: 0.0,
    density: 0.0,
};

impl Found {
    /// The object stays if this is a wall. For an object the number is one of its bones, but the material is still that of the triangle
    /// with this number, as scripts have always got it.
    unsafe fn set(&mut self, hit: &Hit) {
        let object = object_for_scripts(hit.object);
        if !object.0.is_null() {
            self.object = object;
        }
        (self.range, self.element) = (hit.range, hit.element);
        if let Some(material) = material_of(hit.element) {
            let n = material.numbers();
            *self = Found {
                object: self.object,
                range: self.range,
                element: self.element,
                material: Text(material.name()),
                flags: n.flags,
                friction: n.friction,
                damping: n.damping,
                spring: n.spring,
                bounce_start_velocity: n.bounce_start_velocity,
                bouncing: n.bouncing,
                flotation: n.flotation,
                shoot: n.shoot,
                shoot_mp: n.shoot_mp,
                bounce_damage: n.bounce_damage,
                injurious: n.injurious,
                transparency: n.transparency,
                occlusion: n.occlusion,
                density: n.density,
            };
        }
    }
}

fn pick(start: &Vec3, way: &Vec3, range: f32, targets: i32, ignored: &[*mut c_void]) -> Try<Option<Hit>> {
    level()?;
    Ok(area::pick(*start, *way, range, targets as u32, ignored))
}

/// Nobody for nil
unsafe fn ignored(object: Pointer<GameObject>) -> Option<*mut c_void> {
    there(object.0).map(|object| object.cast())
}

impl Ray {
    fn new() -> Ray {
        Ray { start: Vec3::ZERO, way: Vec3::ZERO, range: 0.0, targets: 0, found: NOTHING, ignored: Vec::new() }
    }

    unsafe fn ignore(&mut self, object: Pointer<GameObject>) {
        if let Some(object) = ignored(object).filter(|object| !self.ignored.contains(object)) {
            self.ignored.push(object);
        }
    }

    unsafe fn query(&mut self) -> Try<bool> {
        self.found = NOTHING;
        let hit = pick(&self.start, &self.way, self.range, self.targets, &self.ignored)?;
        if let Some(hit) = &hit {
            self.found.set(hit);
        }
        Ok(hit.is_some())
    }

    /// How the wall stands that was hit. The first triangle of a level has none.
    unsafe fn normal(&self) -> Vec3 {
        if !self.found.object.0.is_null() || self.found.element == 0 || !the_level::is_there() {
            return Vec3::ZERO;
        }
        face(self.found.element).map_or(Vec3::ZERO, |(level, face)| {
            let [a, b, c] = face.verts.map(|corner| level.verts()[corner as usize]);
            Vec3::normal_of(a, b, c)
        })
    }
}

/// `level.get_target_result`
unsafe fn target(who: Choice) -> Try<New<Found>> {
    let mut found = NOTHING;
    if let Some(pick) = sight::target(who)?.filter(|pick| pick.hit != 0.0) {
        found.set(pick.found());
    }
    Ok(New(found))
}

/// `level.pick_material`
unsafe fn material(start: Vec3, way: Vec3, range: f32, ignores: Pointer<GameObject>) -> Try<Text> {
    let hit = pick(&start, &way, range, WALLS, ignored(ignores).as_slice())?;
    let material = hit.filter(|hit| hit.object.is_null()).and_then(|hit| material_of(hit.element));
    Ok(Text(material.map_or(c"$null".as_ptr(), |it| it.name())))
}

/// # Safety
/// Lua is there.
pub(super) unsafe fn offer(l: *mut State) {
    Whole::<Whose>::new(c"ETraceTarget").constants(&[(c"Actor", 3), (c"Camera", 0), (c"Weapon", 1), (c"Device", 2)]).register(l, None);
    Whole::<TargetKinds>::new(c"rq_target").constants(&TARGETS).register(l, None);
    Whole::<Found>::new(c"rq_result")
        .made_by(|| NOTHING)
        .fields(fields!(Found; ;
            c"object" => object, c"range" => range, c"element" => element, c"material_name" => material, c"material_flags" => flags,
            c"material_phfriction" => friction, c"material_phdamping" => damping, c"material_phspring" => spring,
            c"material_phbounce_start_velocity" => bounce_start_velocity, c"material_phbouncing" => bouncing,
            c"material_flotation_factor" => flotation, c"material_shoot_factor" => shoot, c"material_shoot_factor_mp" => shoot_mp,
            c"material_bounce_damage_factor" => bounce_damage, c"material_injurious_speed" => injurious,
            c"material_vis_transparency_factor" => transparency, c"material_snd_occlusion_factor" => occlusion,
            c"material_density_factor" => density))
        .register(l, None);
    Whole::<Ray>::new(c"ray_pick")
        .made_by(Ray::new)
        .made_by(|start: Out<Vec3>, way: Out<Vec3>, range: f32, Choice(targets): Choice, ignores: Pointer<GameObject>| unsafe {
            Ray { start: *start.0, way: *way.0, range, targets, found: NOTHING, ignored: ignored(ignores).into_iter().collect() }
        })
        .functions(vec![
            (
                c"set_position",
                vec![overload(|ray: *mut Ray, at: Out<Vec3>| unsafe {
                    (*ray).start = *at.0;
                })],
            ),
            (
                c"set_direction",
                vec![overload(|ray: *mut Ray, way: Out<Vec3>| unsafe {
                    (*ray).way = *way.0;
                })],
            ),
            (
                c"set_range",
                vec![overload(|ray: *mut Ray, range: f32| unsafe {
                    (*ray).range = range;
                })],
            ),
            (
                c"set_flags",
                vec![overload(|ray: *mut Ray, Choice(targets): Choice| unsafe {
                    (*ray).targets = targets;
                })],
            ),
            (c"set_ignore_object", vec![overload(|ray: *mut Ray, object: Pointer<GameObject>| unsafe { (*ray).ignore(object) })]),
            (c"query", vec![overload(|ray: *mut Ray| unsafe { (*ray).query() })]),
            (c"get_result", vec![overload(|ray: *mut Ray| New(unsafe { (*ray).found }))]),
            (c"get_object", vec![overload(|ray: *mut Ray| unsafe { (*ray).found.object })]),
            (c"get_distance", vec![overload(|ray: *mut Ray| unsafe { (*ray).found.range })]),
            (c"get_element", vec![overload(|ray: *mut Ray| f64::from(unsafe { (*ray).found.element }))]),
            (c"get_multiply_add", vec![overload(|ray: *mut Ray| New(unsafe { (*ray).start.mad((*ray).way, (*ray).found.range) }))]),
            (c"get_normal", vec![overload(|ray: *mut Ray| New(unsafe { (*ray).normal() }))]),
        ])
        .register(l, None);
    offer_in(
        l,
        c"level",
        &[
            (c"get_target_result", free(|| unsafe { target(Choice(0)) })),
            (c"get_target_result", free(|who: Choice| unsafe { target(who) })),
            (
                c"ray_pick",
                free(|start: Vec3, way: Vec3, range: f32, Choice(targets): Choice, found: Out<Found>, ignores: Pointer<GameObject>| unsafe {
                    let hit = pick(&start, &way, range, targets, ignored(ignores).as_slice())?;
                    if let Some(hit) = &hit {
                        (*found.0).set(hit);
                    }
                    Try::Ok(hit.is_some())
                }),
            ),
            (
                c"pick_material",
                free(|start: Vec3, way: Vec3, range: f32, ignores: Pointer<GameObject>| unsafe { material(start, way, range, ignores) }),
            ),
        ],
    );
}
