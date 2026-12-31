//! What C++ knows as `CPhysicsShell`, `CPhysicsElement`, `CPhysicsJoint`, `CODEGeom` and `IPHStaticGeomShell`: an object with its parts
//! and joints, as they are made, kept and freed. Each has its place among the others, which C++ reads in the headers of
//! `src/xrPhysics`, and what [`super::shells`], [`super::parts`], [`super::joints`] and [`super::kinds`] do with it.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::animating::{xr_rs_ph_animator_drop, xr_rs_ph_animator_free_parts, xr_rs_ph_animator_hold, xr_rs_ph_animator_new, Animator};
use super::bones::xr_rs_ph_shell_element;
use super::building::{xr_rs_ph_shell_build, Bone};
use super::for_scripts::Scripted;
use super::figure::Figure;
use super::geometry::*;
use super::grid::Placed;
use super::holders::holders;
use super::joints::{xr_rs_ph_joint_drop, xr_rs_ph_joint_init, GameJoint};
use super::kinds::{xr_rs_ph_still_init, xr_rs_ph_still_rest, Still};
use super::ladder::Rungs;
use super::numbers::{self, Lines};
use super::objects::class;
use super::parts::*;
use super::shapes::Callback;
use super::shells::*;
use super::the_world;
use crate::collide_form::{kind, BoneShape};
use crate::engine_core::memory;
use crate::entities::fields::NetState;
use crate::graphics::hands::{self as models, Bones as Model};
use crate::graphics::skeleton::body::Bones;
use crate::ltx::{get_item, get_item_count};
use crate::math::obb::Obb;
use crate::math::{Matrix, Vec3};
use crate::object::Object;
use core::ffi::{c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::{null, null_mut};
use std::ffi::CString;

/// `CPHSynchronize`: a part or a character, whose place and speeds can be asked for and set
#[repr(C)]
pub struct Synced {
    is_figure: u64,
    what: *mut c_void,
}

impl Synced {
    pub(super) fn part(part: *mut Part) -> Synced {
        Synced { is_figure: 0, what: part.cast() }
    }
    pub(super) fn figure(figure: *mut Figure) -> Synced {
        Synced { is_figure: 1, what: figure.cast() }
    }
    /// Of a part of a shell
    pub(crate) unsafe fn of_part(part: super::hands::Part) -> Synced {
        Synced::part(&raw mut (*part.cast::<OwnPart>()).part)
    }
    /// Of the figure of somebody who walks. None if it is not in the world
    pub(crate) unsafe fn of_mover(mover: *mut super::mover::Mover) -> Option<Synced> {
        super::mover::Mover::is_there(mover).then(|| Synced::figure((*mover).figure))
    }
    pub(crate) unsafe fn now(&self) -> NetState {
        let mut now = core::mem::zeroed();
        self.get(&mut now);
        now
    }
    pub(crate) unsafe fn go_to(&self, state: &NetState) {
        self.set(state);
    }
    pub(crate) unsafe fn get(&self, to: &mut NetState) {
        if self.is_figure == 0 {
            return xr_rs_ph_part_state(&mut *self.what.cast(), to);
        }
        (*self.what.cast::<Figure>()).moment().tell(to);
    }
    pub(crate) unsafe fn set(&self, to: &NetState) {
        if self.is_figure == 0 {
            return xr_rs_ph_part_set_state(&mut *self.what.cast(), to);
        }
        (*self.what.cast::<Figure>()).go_back(&super::figure::Saved::of(to));
    }
}

// ---- a part ----

/// `CPhysicsElement`
#[repr(C)]
pub struct OwnPart {
    sync: Synced,
    pub(super) shapes: *mut PartShapes,
    pub(super) scripted: Scripted,
    pub(crate) part: Part,
    /// `mXFORM`: in its object
    pub(crate) pose: Matrix,
    scale: Vec3,
    /// `m_SelfID`. C++ writes it.
    pub(super) bone: u16,
}
const _: () = assert!(size_of::<OwnPart>() == 464 && offset_of!(OwnPart, part) == 32 && offset_of!(OwnPart, bone) == 460);

impl OwnPart {
    pub(crate) unsafe fn new() -> *mut OwnPart {
        let me = memory::alloc_raw(size_of::<OwnPart>()).cast::<OwnPart>();
        let part = &raw mut (*me).part;
        (&raw mut (*me).sync).write(Synced::part(part));
        (&raw mut (*me).shapes).write(new_shapes());
        (&raw mut (*me).scripted).write(Scripted::NONE);
        (&raw mut (*me).pose).write(Matrix::IDENTITY);
        (&raw mut (*me).scale).write(Vec3::new(1.0, 1.0, 1.0));
        (&raw mut (*me).bone).write(0);
        let speeds = [numbers::MOST_SPEED, numbers::MOST_TURN, numbers::SPEED_SCALE, numbers::TURN_SCALE, numbers::AIR_SPEED, numbers::AIR_TURN];
        xr_rs_ph_part_init(part, me.cast(), &raw mut (*me).pose, &raw const (*me).bone, (*me).shapes, &speeds, &numbers::RESTS);
        me
    }
    unsafe fn free(me: *mut OwnPart) {
        xr_rs_ph_part_drop(&mut (*me).part);
        (&raw mut (*me).scripted).drop_in_place();
        free_shapes((*me).shapes);
        memory::free(me.cast());
    }
    pub(crate) unsafe fn add(&self, kind: i32, form: *const c_void) {
        xr_rs_ph_geoms_add(&mut *self.shapes, kind, form);
    }
}

unsafe fn new_shapes() -> *mut PartShapes {
    xr_rs_ph_geoms_new(crate::materials::index_of(br"objects\small_box"), the_world::on_level())
}
/// With the shapes in it
unsafe fn free_shapes(all: *mut PartShapes) {
    for i in 0..xr_rs_ph_geoms_count(&*all) {
        let shape: *mut GameShape = xr_rs_ph_geoms_at(&*all, i).cast();
        xr_rs_ph_geom_destroy(&mut *shape);
        memory::free(shape.cast());
    }
    xr_rs_ph_geoms_delete(all);
}

/// `CPhysicsElement::SetScale`
pub(crate) unsafe fn xr_rs_ph_part_set_scale(part: &mut OwnPart, scale: &Vec3) {
    let before = part.scale;
    if before != *scale {
        part.scale = *scale;
        xr_rs_ph_part_scale(&mut part.part, &before, scale);
    }
}

// ---- a joint ----

/// `CPhysicsJoint`
#[repr(C)]
pub struct OwnJoint {
    pub(super) scripted: Scripted,
    pub(crate) joint: GameJoint,
    kind: i32,
    is_active: bool,
}
const _: () = assert!(size_of::<OwnJoint>() == 336 && offset_of!(OwnJoint, joint) == 8 && offset_of!(OwnJoint, is_active) == 332);

impl OwnJoint {
    /// `first`, `second`: null for the world
    pub(crate) unsafe fn new(kind: i32, first: *mut OwnPart, second: *mut OwnPart) -> *mut OwnJoint {
        let me = memory::alloc_raw(size_of::<OwnJoint>()).cast::<OwnJoint>();
        (&raw mut (*me).scripted).write(Scripted::NONE);
        (&raw mut (*me).kind).write(kind);
        (&raw mut (*me).is_active).write(false);
        let parts = [first, second].map(|part| if part.is_null() { null_mut() } else { &raw mut (*part).part });
        let (erp, cfm) = numbers::erp_and_cfm();
        xr_rs_ph_joint_init(&raw mut (*me).joint, me.cast(), &raw mut (*me).is_active, kind, &parts, erp, cfm);
        me
    }
    unsafe fn free(me: *mut OwnJoint) {
        xr_rs_ph_joint_drop(&raw mut (*me).joint);
        (&raw mut (*me).scripted).drop_in_place();
        memory::free(me.cast());
    }
}

// ---- an object ----

/// `CPhysicsShell`
#[repr(C)]
pub struct OwnShell {
    pub(crate) placed: Placed,
    pub(super) scripted: Scripted,
    pub(crate) shell: Shell,
    /// Null: no animation moves it.
    pub(super) animator: *mut Animator,
    /// `IKinematics`. C++ writes it. Null: it has none.
    pub(crate) model: Model,
    /// `mXFORM`: in the world
    pub(crate) pose: Matrix,
}
const _: () = assert!(size_of::<OwnShell>() == 440 && offset_of!(OwnShell, shell) == 160 && offset_of!(OwnShell, model) == 368);

impl OwnShell {
    pub(crate) unsafe fn new() -> *mut OwnShell {
        let me = memory::alloc_raw(size_of::<OwnShell>()).cast::<OwnShell>();
        Placed::begin(&raw mut (*me).placed);
        (&raw mut (*me).scripted).write(Scripted::NONE);
        (&raw mut (*me).animator).write(null_mut());
        (&raw mut (*me).model).write(null_mut());
        (&raw mut (*me).pose).write(Matrix::IDENTITY);
        xr_rs_ph_shell_init(&raw mut (*me).shell, me.cast(), &GAME, &raw mut (*me).placed.object, &raw mut (*me).pose);
        me
    }
    /// Its memory stays.
    unsafe fn end(me: *mut OwnShell) {
        (*me).model = null_mut();
        for &part in &(*me).shell.parts {
            OwnPart::free((*part).face.cast());
        }
        for &joint in &(*me).shell.joints {
            OwnJoint::free((*joint).face.cast());
        }
        xr_rs_ph_shell_drop(&raw mut (*me).shell);
        (&raw mut (*me).scripted).drop_in_place();
        Placed::end(&raw mut (*me).placed);
    }
    /// `Deactivate`: out of the world
    pub(crate) unsafe fn leave(&mut self) {
        the_world::forget_shell((&raw mut *self).cast());
        if !self.animator.is_null() {
            Object::of_holder(self.owner().cast()).expect("a body belongs to somebody").work(false);
            xr_rs_ph_animator_drop(core::mem::replace(&mut self.animator, null_mut()));
        }
        xr_rs_ph_shell_leave(&mut self.shell);
    }
    /// `destroy_physics_shell`
    pub(crate) unsafe fn free(me: *mut OwnShell) {
        (*me).leave();
        OwnShell::end(me);
        memory::free(me.cast());
    }
    /// `build_FromKinematics`
    pub(crate) unsafe fn build(&mut self, model: Model) {
        self.model = model;
        xr_rs_ph_shell_build(&mut self.shell, &numbers::springs());
    }
    pub(crate) unsafe fn root(&self) -> &mut OwnPart {
        &mut *(*self.shell.parts[0]).face.cast()
    }
    /// `PhysicsRefObject`
    pub(crate) unsafe fn owner(&self) -> *mut super::holders::Holder {
        (*self.root().shapes).holder.cast()
    }
    pub(crate) unsafe fn add(&mut self, part: *mut OwnPart) {
        xr_rs_ph_shell_add_part(&mut self.shell, &raw mut (*part).part);
    }

    /// `CreateShellAnimator`: an animation moves it, as the config says in this section.
    pub(super) unsafe fn be_animated(&mut self, from: Lines, section: &CStr) {
        self.placed.object.class |= class::ANIMATED;
        let animator = xr_rs_ph_animator_new(&mut self.shell, &*(holders().pose)(self.owner()));
        self.animator = animator;
        let names = if from.has(section, c"controled_bones") { from.text(section, c"controled_bones") } else { c"all" };
        if names == c"all" {
            for &part in &self.shell.parts {
                xr_rs_ph_animator_hold(&mut *animator, part);
            }
        } else {
            for bone in bones_of(self.model, names) {
                let part: *mut OwnPart = xr_rs_ph_shell_element(&self.shell, bone).cast();
                if let Some(part) = part.as_mut() {
                    xr_rs_ph_animator_hold(&mut *animator, &mut part.part);
                }
            }
        }
        if !from.has(section, c"leave_joints") || from.text(section, c"leave_joints") != c"all" {
            xr_rs_ph_animator_free_parts(&*animator);
        }
        Object::of_holder(self.owner().cast()).expect("a body belongs to somebody").work(true);
    }
}

/// The bones that a list of names tells
pub(super) unsafe fn bones_of(model: Model, names: &CStr) -> Vec<u16> {
    let names = names.to_bytes();
    let one = |i| {
        let name = CString::new(get_item(names, i, b',', 64).unwrap_or_default()).unwrap_or_default();
        models::find(model, name.as_ptr())
    };
    (0..get_item_count(names, b',')).map(one).collect()
}

/// How an object asks for what is made here, and for its model
pub(super) static GAME: ShellGame = ShellGame {
    bones,
    animated,
    pose_model,
    new_shell,
    new_part,
    new_joint,
    free_joint,
    bone_data,
    add_shape,
    part_at: offset_of!(OwnPart, part),
    shell_at: offset_of!(OwnShell, shell),
    joint_at: offset_of!(OwnJoint, joint),
};

unsafe extern "C-unwind" fn bones(shell: *mut c_void) -> *const Bones {
    // The bones are the first that a model has.
    (*shell.cast::<OwnShell>()).model.cast()
}
unsafe extern "C-unwind" fn animated(shell: *mut c_void, id: u16, out: *mut Matrix) {
    models::alone((*shell.cast::<OwnShell>()).model, id, u8::MAX, true, out);
}
unsafe extern "C-unwind" fn pose_model(shell: *mut c_void) {
    models::calculate_anew((*shell.cast::<OwnShell>()).model);
}
unsafe extern "C-unwind" fn new_shell() -> *mut Shell {
    &raw mut (*OwnShell::new()).shell
}
unsafe extern "C-unwind" fn new_part(bone: u16) -> *mut Part {
    let part = OwnPart::new();
    (*part).bone = bone;
    &raw mut (*part).part
}
unsafe extern "C-unwind" fn new_joint(kind: i32, first: *mut c_void, second: *mut c_void) -> *mut GameJoint {
    &raw mut (*OwnJoint::new(kind, first.cast(), second.cast())).joint
}
unsafe extern "C-unwind" fn free_joint(joint: *mut c_void) {
    OwnJoint::free(joint.cast());
}
unsafe extern "C-unwind" fn bone_data(shell: *mut c_void, id: u16, out: *mut Bone) {
    let model = (*shell.cast::<OwnShell>()).model;
    out.write(Bone::of(model, id));
}
unsafe extern "C-unwind" fn add_shape(part: *mut c_void, shape: *const BoneShape, offset: *const Matrix) {
    let shape = shape.read_unaligned();
    let form: *const c_void = match shape.kind {
        kind::BOX => (&raw const shape.obb).cast(),
        kind::SPHERE => (&raw const shape.sphere).cast(),
        kind::CYLINDER => (&raw const shape.cylinder).cast(),
        _ => return,
    };
    let new = GameShape::new(shape.kind.into(), form);
    xr_rs_ph_geoms_push(&mut *(*part.cast::<OwnPart>()).shapes, new, offset);
}

// ---- what stands still ----

/// `CPHStaticGeomShell`: something that does not move until it breaks, or a ladder
pub struct OwnStill {
    placed: Placed,
    shapes: *mut PartShapes,
    still: Still,
}

impl OwnStill {
    /// `holder`: whose it is. `ladder`: null if it is none
    pub(crate) unsafe fn new(holder: *mut super::holders::Holder, around: &Obb, ladder: *const Rungs, touched: Option<Callback>) -> *mut OwnStill {
        let me = memory::alloc_raw(size_of::<OwnStill>()).cast::<OwnStill>();
        Placed::begin(&raw mut (*me).placed);
        let shapes = new_shapes();
        (&raw mut (*me).shapes).write(shapes);
        xr_rs_ph_still_init(&raw mut (*me).still, &raw mut (*me).placed.object, shapes, ladder);
        let shapes = &mut *shapes;
        xr_rs_ph_geoms_add(shapes, kind::BOX.into(), core::ptr::from_ref(around).cast());
        xr_rs_ph_geoms_build(shapes);
        xr_rs_ph_geoms_put_static(shapes, &*(holders().pose)(holder));
        (*me).placed.enter(true);
        xr_rs_ph_geoms_set_ref_object(shapes, holder.cast());
        xr_rs_ph_geoms_set_object_contact(shapes, touched);
        (*me).placed.object.class &= !class::DYNAMIC;
        me
    }
    pub(super) unsafe fn be_of(&mut self, material: u16) {
        xr_rs_ph_geoms_set_material(&mut *self.shapes, material);
    }
    pub(crate) unsafe fn free(me: *mut OwnStill) {
        (*me).placed.enter(false);
        xr_rs_ph_still_rest(&raw mut (*me).still);
        xr_rs_ph_geoms_destroy(&mut *(*me).shapes);
        free_shapes((*me).shapes);
        Placed::end(&raw mut (*me).placed);
        memory::free(me.cast());
    }
}

// ---- what stirs fog ----

/// [`crate::game_object::body::stir_fog`] finds them.
pub(crate) mod fog {
    use super::super::ode::step::vector;
    use super::*;
    use crate::graphics::fog::host::{Bodies, Body, Shape};

    /// `sfNoFogCollider`
    const NOT_FOR_FOG: u16 = 1 << 3;
    /// Things, their boxes, people
    static mut FOUND: (Vec<Body>, Vec<Shape>, Vec<Body>) = (Vec::new(), Vec::new(), Vec::new());

    unsafe fn found() -> &'static mut (Vec<Body>, Vec<Shape>, Vec<Body>) {
        &mut *&raw mut FOUND
    }

    pub unsafe fn begin() {
        found().0.clear();
        found().1.clear();
        found().2.clear();
    }
    /// All parts of an object
    pub unsafe fn thing(s: &OwnShell) {
        let (all, boxes, _) = found();
        for &part in &s.shell.parts {
            let part = &*part;
            let mut body = Body { center: vector(&(*part.body).pos), turn: Vec3::ZERO, flow: Vec3::ZERO, boxes: 0 };
            xr_rs_ph_part_speed(part, true, &mut body.turn);
            xr_rs_ph_part_speed(part, false, &mut body.flow);
            let before = boxes.len();
            for i in 0..xr_rs_ph_geoms_count(&*part.shapes) {
                let shape = &mut *xr_rs_ph_geoms_at(&*part.shapes, i).cast::<GameShape>();
                if shape.flags() & NOT_FOR_FOG == 0 {
                    let mut out = Shape { place: Matrix::IDENTITY, size: Vec3::ZERO };
                    xr_rs_ph_geom_box(shape, &mut out.place, &mut out.size);
                    boxes.push(out);
                }
            }
            body.boxes = (boxes.len() - before) as u32;
            all.push(body);
        }
    }
    /// A person has no boxes, and their speed has always been taken for their middle.
    pub unsafe fn person(who: &super::super::people::Person) {
        let speed = who.figure.speed();
        found().2.push(Body { center: speed, turn: Vec3::ZERO, flow: speed, boxes: 0 });
    }
    /// All things, and then all people
    pub unsafe fn end(out: &mut Bodies) {
        let (all, _, people) = found();
        all.append(people);
        *out = Bodies::of(&found().0, &found().1);
    }
}

/// A box, for [`OwnPart::add`]
pub(super) fn form_of<T>(form: &T) -> *const c_void {
    core::ptr::from_ref(form).cast()
}
pub(super) const NOWHERE: *const Rungs = null();

// ---- the other way round. All of them are in what is made here. ----

impl Part {
    pub(super) unsafe fn own(&mut self) -> &mut OwnPart {
        &mut *(&raw mut *self).cast::<u8>().sub(offset_of!(OwnPart, part)).cast()
    }
}

impl GameJoint {
    pub(super) unsafe fn own(&mut self) -> &mut OwnJoint {
        &mut *(&raw mut *self).cast::<u8>().sub(offset_of!(OwnJoint, joint)).cast()
    }
}

impl Shell {
    pub(super) unsafe fn own(&mut self) -> &mut OwnShell {
        &mut *(&raw mut *self).cast::<u8>().sub(offset_of!(OwnShell, shell)).cast()
    }
}
