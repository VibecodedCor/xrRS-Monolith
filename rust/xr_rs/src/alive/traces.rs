//! What wounds leave behind: blood on walls and on others, drops of it, and fire on the body. From `CEntityAlive`.
//!
//! What the sections `bloody_marks` and `entity_fire_particles` say is the same for all, so it is read once.

use crate::configs::log;
use crate::cpp_list::List;
use crate::graphics::kept_shaders::{xr_rs_marks_add, xr_rs_marks_free, Marks};
use crate::reactions::bone_effects::{xr_rs_bone_effects_nearest, xr_rs_bone_effects_set_time, xr_rs_bone_effects_start_along};
use crate::math::random::random_dir;
use crate::condition::{number, Condition};
use crate::game_sound::{item, item_count};
use crate::graphics::hands as models;
use crate::hit::{kind, Blow, Wound, NO_BONE};
use crate::math::random::Shared;
use crate::math::scalar::clamp;
use crate::math::Vec3;
use crate::num::atoi;
use crate::object::Object;
use crate::weather_config::{Config, Section};
use crate::whole::everybody;
use core::ffi::CStr;
use core::cell::UnsafeCell;
use core::ptr::NonNull;
use std::ffi::CString;
use std::sync::{Arc, PoisonError, RwLock};

/// `SMALL_ENTITY_RADIUS`: blood of somebody smaller makes marks of half the size.
const SMALL: f32 = 0.6;

#[derive(Debug, PartialEq)]
pub struct Traces {
    mark_smallest: f32,
    mark_largest: f32,
    /// How far blood flies
    distance: f32,
    /// A hit of this power leaves the largest mark.
    nominal_hit: f32,
    /// Smaller wounds do not drip.
    stop_blood: f32,
    drop_size: f32,
    /// The longest and the shortest time between two drops. Without it nobody drips: the original stopped the game at the first drop.
    pauses: Option<(f32, f32)>,

    start_burn: f32,
    stop_burn: f32,
    min_burn_time: u32,
    fires: Vec<CString>,
}

static TRACES: RwLock<Option<Arc<Traces>>> = RwLock::new(None);

/// What was read, or what counts before that
fn known() -> Arc<Traces> {
    let known = TRACES.read().unwrap_or_else(PoisonError::into_inner);
    known.clone().unwrap_or_default()
}

/// Pictures of blood, for hits and for drops, the same for all. Only the main thread leaves blood.
struct Pictures(UnsafeCell<[Marks; 2]>);
// SAFETY: see above
unsafe impl Sync for Pictures {}
static PICTURES: Pictures = Pictures(UnsafeCell::new([List::EMPTY; 2]));

impl Pictures {
    fn of(&self, is_drop: bool) -> *mut Marks {
        self.0.get().cast::<Marks>().wrapping_add(is_drop.into())
    }
}

/// `LoadTraces`: before the first one who bleeds
pub unsafe fn read_once(settings: &Config) {
    if TRACES.read().unwrap_or_else(PoisonError::into_inner).is_some() {
        return;
    }
    let blood = Section::new(settings, c"bloody_marks");
    let read = Traces::read(&blood, &Section::new(settings, c"entity_fire_particles"), |name, is_drop| unsafe {
        xr_rs_marks_add(PICTURES.of(is_drop), name.as_ptr())
    });
    keep(Some(read));
    for line in [c"blood_drop_time_max", c"blood_drop_time_min"] {
        if blood.ask_text(line, false).is_none() {
            log(&[b"! [bloody_marks] has no line '", line.to_bytes(), b"', so wounds do not drip"].concat());
        }
    }
}

/// `UnloadTraces`
pub unsafe fn forget() {
    for is_drop in [false, true] {
        xr_rs_marks_free(PICTURES.of(is_drop));
    }
    keep(None);
}

fn keep(traces: Option<Traces>) {
    *TRACES.write().unwrap_or_else(PoisonError::into_inner) = traces.map(Arc::new);
}

impl Default for Traces {
    fn default() -> Self {
        Self {
            mark_smallest: 0.0,
            mark_largest: 0.0,
            distance: 0.0,
            nominal_hit: 0.0,
            stop_blood: 0.1,
            drop_size: 0.03,
            pauses: Some((0.0, 0.0)),
            start_burn: 0.3,
            stop_burn: 0.1,
            min_burn_time: 10_000,
            fires: Vec::new(),
        }
    }
}

/// The items of a list, each as `_GetItem` finds it
fn items(list: &[u8]) -> impl Iterator<Item = CString> + '_ {
    (0..item_count(list)).map(|i| CString::new(item(list, i, 256)).unwrap_or_default())
}

impl Traces {
    /// `LoadBloodyWallmarks` and `LoadFireParticles`. `picture` gets each picture of blood: one for hits, or a drop.
    pub(crate) fn read(blood: &Section, fire: &Section, mut picture: impl FnMut(&CStr, bool)) -> Self {
        items(blood.text(c"wallmarks")).for_each(|name| picture(&name, false));
        let mark_smallest = number(blood, c"min_size");
        let mark_largest = number(blood, c"max_size");
        let distance = number(blood, c"dist");
        let nominal_hit = number(blood, c"nominal_hit");
        items(blood.text(c"blood_drops")).for_each(|name| picture(&name, true));
        let pause = |key| blood.ask_text(key, false).map(|_| number(blood, key));
        let _ = number(blood, c"start_blood_size"); // has to be there, but nobody uses it
        Self {
            mark_smallest,
            mark_largest,
            distance,
            nominal_hit,
            stop_blood: number(blood, c"stop_blood_size"),
            drop_size: number(blood, c"blood_drop_size"),
            pauses: pause(c"blood_drop_time_max").zip(pause(c"blood_drop_time_min")),
            fires: items(fire.text(c"fire_particles")).collect(),
            start_burn: number(fire, c"start_burn_size"),
            stop_burn: number(fire, c"stop_burn_size"),
            min_burn_time: atoi(fire.text(c"min_burn_time")) as u32,
        }
    }

    fn fire(&self, wound: &Wound) -> &CStr {
        usize::try_from(wound.fire).ok().and_then(|i| self.fires.get(i)).map_or(c"", |name| name)
    }

    /// Half to one and a half times `min_burn_time`
    fn burn_time(&self, random: &Shared) -> u32 {
        (self.min_burn_time as f32 * random.rand_f_range(0.5, 1.5)) as i64 as u32
    }

    fn mark_size(&self, power: f32, radius: f32) -> f32 {
        let size = self.mark_largest * (power / self.nominal_hit) * if radius < SMALL { 0.5 } else { 1.0 };
        clamp(size, self.mark_smallest, self.mark_largest)
    }
}

/// Whose blood and fire it is
pub struct World {
    it: Object,
    radius: f32,
}

// SAFETY of all: the object is there as long as one of these.
impl World {
    /// # Safety
    /// It is a `CEntityAlive`, and stays as long as this.
    pub unsafe fn of(it: Object) -> World {
        let radius = if it.visual().is_null() { 0.0 } else { it.bounds_now().r };
        World { it, radius }
    }

    fn random(&self) -> &'static Shared {
        everybody().random()
    }

    /// `PlaceBloodWallmark`: blood flies until it meets something, and leaves a picture there.
    fn stain(&self, from: Vec3, dir: Vec3, distance: f32, size: f32, is_drop: bool) {
        // SAFETY: the pictures and the level stay as long as somebody bleeds.
        unsafe { stain(self.it, from, dir, distance, size, is_drop) }
    }

    /// Lights a fire on it, until it is told to go out. Returns the bone that burns.
    unsafe fn burn(&self, fire: &CStr, bone: u16) -> u16 {
        let effects = self.it.effects();
        let bone = xr_rs_bone_effects_nearest(effects, models::bones(self.it.visual().cast()), bone);
        xr_rs_bone_effects_start_along(effects, fire.as_ptr(), bone, &Vec3::new(0.0, 1.0, 0.0), self.it.id(), u32::MAX);
        bone
    }

    /// The fire goes out in so many milliseconds.
    unsafe fn put_out(&self, fire: &CStr, bone: u16, time: u32) {
        xr_rs_bone_effects_set_time(self.it.effects(), fire.as_ptr(), bone, time);
    }

    /// `StartFireParticles`: if the burn is large enough
    fn set_on_fire(&self, traces: &Traces, wound: &mut Wound) {
        if !(wound.sizes[kind::BURN as usize] > traces.start_burn) {
            return;
        }
        wound.fire = self.random().rand_i_range(0, traces.fires.len() as i32);
        let _ = traces.burn_time(self.random()); // drawn, but nobody uses it
        wound.particle_bone = unsafe { self.burn(traces.fire(wound), wound.bone) };
    }
}

#[cfg(windows)]
use on_walls::stain;
#[cfg(windows)]
mod on_walls {
    use super::PICTURES;
    use crate::area::{self, target};
    use crate::graphics::game::level::{xr_rs_mark_model, xr_rs_mark_wall};
    use crate::graphics::hands as models;
    use crate::graphics::kept_shaders::xr_rs_mark_any;
    use crate::graphics::painter::xr_rs_painter_drop_shader;
    use crate::graphics::settings::r_blood_decals_on_objects;
    use crate::materials::{self, Material};
    use crate::math::Vec3;
    use crate::object::Object;
    use core::ptr::null;

    /// Blood flies until it meets something, and leaves a picture there.
    pub(super) unsafe fn stain(it: Object, from: Vec3, dir: Vec3, distance: f32, size: f32, is_drop: bool) {
        let on_objects = r_blood_decals_on_objects.get() != 0;
        let ignored = [it.address()];
        let Some(struck) = area::pick(from, dir, distance, target::OBJECT | target::STATIC, if on_objects { &[] } else { &ignored }) else { return };
        let takes_blood = |material| materials::at(material).is_some_and(Material::takes_blood);
        let end = from.mad(dir, struck.range);
        let pictures = &*PICTURES.of(is_drop);
        let any = || xr_rs_mark_any(pictures.as_ptr(), pictures.len() as u32);
        if let Some(whom) = Object::new(struck.object) {
            let look = whom.visual();
            let bones = if on_objects && !look.is_null() { models::bones(look.cast()) } else { return };
            if bones.is_null() {
                return;
            }
            if takes_blood(models::material(bones, struck.element as u16)) {
                let picture = any();
                xr_rs_mark_model(picture, &raw const (*whom.form()).place, &*bones, &end, &dir, size, 0.0);
                xr_rs_painter_drop_shader(picture);
            }
            // The bone is taken for a triangle here too, as it always was: it leaves blood on walls near a body.
        }
        let Some(wall) = area::level().and_then(|level| level.tris().get(usize::try_from(struck.element).ok()?)) else { return };
        if takes_blood(wall.material()) {
            let picture = any();
            xr_rs_mark_wall(picture, &end, size, wall, 0.0, null());
            xr_rs_painter_drop_shader(picture);
        }
    }
}
#[cfg(not(windows))]
unsafe fn stain(_: Object, _: Vec3, _: Vec3, _: f32, _: f32, _: bool) {}

/// A place on a bone of an object, in the world
pub fn on_bone(it: Object, bone: u16, place: Vec3) -> Vec3 {
    let place = match NonNull::new(it.visual()).map(|look| unsafe { models::bones(look.as_ptr().cast()) }) {
        // SAFETY: the model has its bones as long as the object has it.
        Some(bones) if !bones.is_null() => unsafe { (*models::bone_now(bones, bone)).transform_tiny(place) },
        _ => place,
    };
    it.place().transform_tiny(place)
}

/// Of `CEntityAlive::Hit`: the wound that it made burns, and blood flies.
pub fn hit(world: &World, wound: Option<&mut Wound>, strike: &Blow) {
    let traces = known();
    let burns = matches!(strike.kind, kind::BURN | kind::LIGHT_BURN);
    if let Some(wound) = wound.filter(|wound| burns && wound.healed == 0) {
        world.set_on_fire(&traces, wound);
    }
    let bleeds = !burns && !matches!(strike.kind, kind::TELEPATIC | kind::RADIATION | kind::CHEMICAL_BURN);
    if bleeds && strike.bone != NO_BONE {
        let start = on_bone(world.it, strike.bone, { strike.place.0 });
        world.stain(start, strike.dir, traces.distance, traces.mark_size(strike.power, world.radius), false);
    }
}

/// Of `CEntityAlive::net_Spawn`: old burns burn again.
pub fn begin(world: &World, body: &mut Condition) {
    let traces = known();
    body.wounds.iter_mut().filter(|wound| wound.healed == 0).for_each(|wound| world.set_on_fire(&traces, wound));
}

/// `UpdateFireParticles` and `UpdateBloodDrops`: the fire of burns that have almost healed goes out, and open wounds drip.
pub fn go_on(world: &World, body: &mut Condition, now: f32) {
    let traces = known();
    let alive = body.health > 0.0;
    for wound in body.wounds.iter().filter(|wound| wound.healed == 0 && wound.particle_bone != NO_BONE) {
        let size = wound.sizes[kind::BURN as usize];
        if size > 0.0 && (size < traces.stop_burn || !alive) {
            let time = traces.burn_time(world.random());
            unsafe { world.put_out(traces.fire(wound), wound.particle_bone, time) };
        }
    }
    if !alive {
        return;
    }
    let Some((longest_pause, shortest_pause)) = traces.pauses else { return };
    for wound in body.wounds.iter_mut().filter(|wound| wound.healed == 0 && wound.bone != NO_BONE) {
        let size = wound.sizes[kind::WOUND as usize] + wound.sizes[kind::FIRE_WOUND as usize];
        if size < traces.stop_blood || !(wound.drop_time < now) {
            continue;
        }
        let over = size - traces.stop_blood;
        let share = if over < 1.0 { over } else { 1.0 };
        let pause = longest_pause - (longest_pause - shortest_pause) * share;
        wound.drop_time = now + pause * world.random().rand_f_range(0.8, 1.2);
        let off = random_dir(world.random()).mul(0.15);
        let start = on_bone(world.it, wound.bone, Vec3::new(0.0, 0.0, 0.0)).add(off);
        world.stain(start, Vec3::new(0.0, -1.0, 0.0), traces.distance, traces.drop_size, true);
    }
}
