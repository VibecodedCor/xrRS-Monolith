//! All covers of the level that is played: the places at walls and other obstacles, and the smart covers, which come with
//! their objects and drive away the places in them. Was `CCoverManager` (`src/xrGame/cover_manager.cpp`) and `smart_cover.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::cover_tables::{Scripts, Try};
use super::smart_covers::{Cover, CoverPoint, Description, Name, Traits, SMART};
use crate::collide_form::Form;
use crate::configs::{stop, SharedStr};
use crate::entities::fields::{Entity, SmartCoverFields};
use crate::math::{Matrix, Vec3};
use crate::navigation::covers::{cover_points, Tree};
use crate::navigation::here;
use crate::object::Object;
use crate::rules::smart_covers::{is_inside, Shape};
use crate::scripts::bind::offer::{Any, Text};
use crate::scripts::engine::engine;
use crate::scripts::lua::{lua, TABLE};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::null;
use std::rc::Rc;
use std::sync::{PoisonError, RwLock};

pub struct Covers {
    /// By the addresses of what follows, which stays until the level is over
    pub tree: Tree,
    _points: Box<[CoverPoint]>,
    smart: Vec<Box<Cover>>,
    /// Those in use
    descriptions: Vec<Rc<Description>>,
}

// SAFETY: a description never changes, and only the game's own thread adds covers.
unsafe impl Send for Covers {}
unsafe impl Sync for Covers {}

static HERE: RwLock<Option<Covers>> = RwLock::new(None);

/// Does something with the covers, if a level was loaded.
pub fn here<R>(act: impl FnOnce(&Covers) -> R) -> Option<R> {
    HERE.read().unwrap_or_else(PoisonError::into_inner).as_ref().map(act)
}

/// A smart cover that comes
struct New {
    scripts: Scripts,
    /// Which description it has
    description: *const c_char,
    /// The name of its object
    name: Name,
    form: *const Matrix,
    point: CoverPoint,
    traits: Traits,
    /// What belongs to its object, and how far that goes
    shapes: *const Shape,
    shape_count: u32,
    radius: f32,
    /// Where on the stack the table is that says which loopholes can be used. 0: none
    open: c_int,
}

impl Covers {
    /// `compute_static_cover`
    fn of_level() -> Option<Covers> {
        here::level(|level, _| {
            let points = cover_points(level).into_iter().map(|cell| CoverPoint { position: level.position(cell), cell });
            let points: Box<[CoverPoint]> = points.collect();
            let mut tree = Tree::new(level.header.min, level.header.max, level.header.cell_size * 0.5);
            for point in &points {
                tree.insert(&raw const *point as usize, point.position);
            }
            Covers { tree, _points: points, smart: Vec::new(), descriptions: Vec::new() }
        })
    }

    /// `CCoverManager::smart_cover`
    pub fn smart(&self, name: Name) -> Option<&Cover> {
        self.smart.iter().find(|cover| cover.name == name).map(|cover| &**cover)
    }

    /// The covers at most this far away on the map, in the order in which searches find them
    fn around(&self, place: Vec3, radius: f32) -> Vec<&CoverPoint> {
        let mut all = Vec::new();
        self.tree.around(place, radius, &mut all);
        // SAFETY: only what stays is in the tree. A smart cover begins with its place.
        all.into_iter().map(|cover| unsafe { &*(cover as *const CoverPoint) }).collect()
    }

    /// `remove_nearby_covers`: what lies in the object of a smart cover is no place to hide any more.
    fn clear_around(&mut self, cover: &Cover, radius: f32, is_inside: impl Fn(Vec3) -> bool) {
        let form = cover.form();
        for loophole in cover.open() {
            let mut gone = Vec::new();
            for it in self.around(form.transform_tiny(loophole.place), radius + 1.0) {
                if it.cell & SMART == 0 && is_inside(it.position) {
                    gone.push((&raw const *it as usize, it.position));
                }
            }
            for (cover, place) in gone {
                self.tree.remove(cover, place);
            }
        }
    }

    /// `add_smart_cover`
    unsafe fn add(&mut self, new: &New, description: Rc<Description>, open: &[Name]) -> *const Cover {
        let cell_at = |place| here::level(|level, _| level.vertex_id(place)).unwrap_or(u32::MAX);
        let cover = Box::new(Cover::new(description, new.name, new.point, new.form, new.traits, |name| open.contains(&name), cell_at));
        let shapes = if new.shape_count == 0 { &[] } else { core::slice::from_raw_parts(new.shapes, new.shape_count as usize) };
        let form = cover.form();
        self.clear_around(&cover, new.radius, |place| is_inside(&form, shapes, place));
        let at: *const Cover = &raw const *cover;
        self.tree.insert(at as usize, cover.point.position);
        self.smart.push(cover);
        at
    }
}

/// Scripts may ask for covers while they are read, so nothing is held then.
unsafe fn add_smart(new: &New) -> Try<*const Cover> {
    let name = CStr::from_ptr(new.description);
    let id = (new.scripts.keep)(Text(new.description));
    let known = here(|covers| covers.descriptions.iter().find(|it| it.name() == id).cloned()).ok_or("there is no level")?;
    let description = match known {
        Some(it) => it,
        None => Rc::new(new.scripts.description(name)?),
    };
    let open = if new.open == 0 { Vec::new() } else { new.scripts.names(Any { l: new.scripts.l, at: new.open }).map_err(|why| format!("available loopholes: {why}"))? };
    let mut covers = HERE.write().unwrap_or_else(PoisonError::into_inner);
    let covers = covers.as_mut().ok_or("there is no level")?;
    if !covers.descriptions.iter().any(|it| Rc::ptr_eq(it, &description)) {
        covers.descriptions.push(description.clone());
    }
    Ok(covers.add(new, description, &open))
}

/// The covers of the level that is played now. Those of the last one are gone then.
#[no_mangle]
pub extern "C" fn xr_rs_covers_begin() {
    let covers = Covers::of_level();
    *HERE.write().unwrap_or_else(PoisonError::into_inner) = covers;
}

#[no_mangle]
pub extern "C" fn xr_rs_covers_end() {
    *HERE.write().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The object of a smart cover comes into the level. `record`: a `CSE_SmartCover`
///
/// # Safety
/// The object has its shape and its place, and scripts are open.
pub unsafe fn bring(object: Object, known: &SmartCoverFields, record: *mut c_void) {
    unsafe extern "C-unwind" fn find(name: Text) -> bool {
        engine().find(CStr::from_ptr(name.0).to_bytes(), TABLE)
    }
    unsafe extern "C" fn keep(text: Text) -> Name {
        let kept = crate::scripts::names::Name::of(text);
        Name::of((*(&raw const kept).cast::<SharedStr>()).value.cast())
    }
    // Without a simulation, as in the editor, there are no covers.
    if crate::alife::game::life().is_null() {
        return;
    }
    let l = engine().vm();
    let top = (lua().gettop)(l);
    let is_choosy = Entity::new(record.cast()).loopholes().map(|own| own.push()).is_some();
    let form = Form::of(object.shape()).expect("it has just got its shape");
    let shapes = form.zone_shapes();
    let new = New {
        scripts: Scripts { l, find, keep },
        description: known.description.c_text(),
        name: Name::of(object.name().value.cast()),
        form: (&raw const (*object.form()).place).cast(),
        point: CoverPoint { position: object.position(), cell: (*object.stands_on()).cell & !SMART },
        traits: Traits {
            enter_distance: known.enter_min_enemy_distance,
            exit_distance: known.exit_min_enemy_distance,
            can_fire: known.is_combat_cover != 0 || known.can_fire != 0,
            is_combat: known.is_combat_cover != 0,
            spare: [0; 2],
        },
        shapes: shapes.as_ptr().cast(),
        shape_count: shapes.len() as u32,
        radius: form.ball_in_world().r,
        open: if is_choosy { top + 1 } else { 0 },
    };
    let problem = add_smart(&new).err();
    (lua().settop)(l, top);
    if let Some(why) = problem {
        let [name, description] = [object.name(), known.description].map(|text| String::from_utf8_lossy(text.text()).into_owned());
        stop(format!("smart cover {name} [{description}]: {why}").as_bytes());
    }
}

/// The smart cover with this name, or null
#[no_mangle]
pub extern "C" fn xr_rs_covers_smart(name: Name) -> *const Cover {
    here(|covers| covers.smart(name).map_or(null(), |cover| cover)).unwrap_or(null())
}

/// The cells of all covers around a place
pub(crate) fn covers_near(place: Vec3, radius: f32) -> Vec<u32> {
    here(|covers| covers.around(place, radius).into_iter().map(|it| it.cell & !SMART).collect()).unwrap_or_default()
}
