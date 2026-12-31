//! Small shadows of lamps, from Screen Space Shaders (`phase_ssfx_sss_ext`): which eight lamps have them, and the drawing.

use super::super::effects::{self, LightInput};
use super::canvas::*;
use super::View;
use crate::graphics::lamp::Lamp;
use crate::graphics::lighting::Kind;
use crate::graphics::settings::ps_r2_shadow_omnipart_vischeck;
use crate::math::{Matrix, Vec3, Vec4};
use core::cell::UnsafeCell;
use core::ptr::null_mut;

const SLOTS: usize = 8;
type Light = *mut Lamp;

/// What stays from one picture to the next
struct Slots {
    lights: [Light; SLOTS],
    /// The lamps are chosen anew after this picture.
    until: u32,
}
struct Main(UnsafeCell<Slots>);
// SAFETY: only for the thread that draws
unsafe impl Sync for Main {}
static KEPT: Main = Main(UnsafeCell::new(Slots { lights: [null_mut(); SLOTS], until: 0 }));

/// The lamp goes.
pub unsafe fn forget(lamp: Light) {
    for has in &mut (*KEPT.0.get()).lights {
        if *has == lamp {
            *has = null_mut();
        }
    }
}

/// The lamps of a picture and its camera
pub struct Lamps<'a> {
    pub lights: &'a [Light],
    pub frame: u32,
    pub view: Matrix,
    pub camera: Vec3,
}
impl Lamps<'_> {
    fn away(&self, lamp: &Lamp) -> f32 {
        self.camera.distance_to(lamp.position)
    }
}
impl Lamp {
    fn is_lit(&self) -> bool {
        self.active && self.seen.visible
    }
    /// All six, if this is one of them
    unsafe fn parts<'a>(&self) -> Option<&'a [Light; 6]> {
        self.whole.as_ref().map(|whole| &whole.sides)
    }
}
/// All six get that slot.
unsafe fn tell(parts: Option<&[Light; 6]>, slot: i8) {
    for &part in parts.into_iter().flatten().filter(|part| !part.is_null()) {
        (*part).mark.slot = slot;
    }
}

/// The lamps that may have a slot, the most important first
unsafe fn candidates(lamps: &Lamps, reach: f32) -> Vec<Light> {
    let mut found: Vec<(bool, f32, Light)> = Vec::new();
    let mut seen: Vec<Light> = Vec::new();
    for &light in lamps.lights {
        let (first, whole) = ((*light).first, (*light).number == 0);
        // Of six parts any one will do, as the first may not be seen.
        if (whole || !first.is_null() && !seen.contains(&first)) && (*light).light.range > 1.5 {
            seen.push(if whole { light } else { first });
            if (*light).distance < 800.0 && (*light).is_lit() {
                let away = lamps.away(&*light);
                (*light).mark.distance = away;
                if away <= (*light).light.range * reach {
                    let chosen = if first.is_null() { light } else { first };
                    (*chosen).mark.outside = away > (*light).light.range;
                    found.push((false, (*chosen).distance, chosen));
                }
            }
        }
        if core::mem::take(&mut (*light).mark.tell) {
            tell((*light).parts(), (*light).mark.slot);
        }
    }
    for f in &mut found {
        f.0 = (*f.2).mark.outside;
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap_or(core::cmp::Ordering::Equal)));
    found.into_iter().map(|f| f.2).collect()
}

unsafe fn give(slots: &mut [Light; SLOTS], light: Light, far: &mut Vec<Light>) {
    let mut free = None;
    for (i, &has) in slots.iter().enumerate() {
        if has.is_null() {
            free = Some(i);
            continue;
        }
        if (*has).mark.outside && !far.contains(&has) {
            far.push(has);
        }
        if has == light {
            return;
        }
    }
    if let Some(slot) = free {
        slots[slot] = light;
        (*light).mark.slot = slot as i8;
        (*light).mark.tell |= (*light).light.kind == Kind::Side;
    } else if !(*light).mark.outside {
        // In place of the farthest whose light does not reach the eye
        let (mut most, mut slot) = (0.0, -1);
        for &light in far.iter() {
            let mark = &(*light).mark;
            if mark.distance > most {
                (most, slot) = (mark.distance, mark.slot);
            }
        }
        if slot >= 0 {
            let old = slots[slot as usize];
            match (*old).parts() {
                Some(parts) => tell(Some(parts), -1),
                None => (*old).mark.slot = -1,
            }
            slots[slot as usize] = light;
            (*light).mark.slot = slot;
        }
    }
}

/// Where the lamps are and how far each has faded out
unsafe fn choose(lamps: &Lamps, slots: &mut Slots, reach: f32) -> [Vec4; SLOTS] {
    let fresh = (lamps.frame > slots.until).then(|| {
        slots.until = lamps.frame + 2;
        let found = candidates(lamps, reach);
        let mut far = Vec::new();
        for &light in &found {
            give(&mut slots.lights, light, &mut far);
        }
        found
    });
    slots.lights.each_mut().map(|slot| {
        let nothing = Vec4::new(0.0, 0.0, 0.0, 0.0);
        if slot.is_null() {
            return nothing;
        }
        let lamp = &mut **slot;
        let gone = match &fresh {
            Some(found) => !found.contains(slot),
            None => {
                lamp.mark.distance = lamps.away(lamp);
                false
            }
        };
        let lit = match lamp.parts() {
            // A lamp with six parts counts as lit if any of them is.
            Some(parts) if ps_r2_shadow_omnipart_vischeck.get() != 0 && !lamp.first.is_null() => parts.iter().any(|&part| (*part).is_lit()),
            _ => lamp.is_lit(),
        };
        if gone || !lit || lamp.mark.distance > lamp.range * reach {
            lamp.mark.tell |= lamp.kind == Kind::Side;
            lamp.mark.slot = -1;
            *slot = null_mut();
            return nothing;
        }
        effects::light(&LightInput { view: lamps.view, position: lamp.position, distance: lamp.distance, eye_distance: lamp.mark.distance, range: lamp.range, reach })
    })
}

const LIGHTS: &core::ffi::CStr = c"lights_data";

/// # Safety
/// The lamps are there, and nothing else uses them meanwhile.
pub unsafe fn small_shadows(host: &Host, view: &View, lamps: &Lamps) {
    let c = &Canvas::new(host, view);
    let size = size_of::<[Vec4; SLOTS]>() as u32;
    // Four lamps at a time, both times from the same numbers
    c.over(Target::SssLampsTemp, Depth::None, WHITE, Shader::SssLamps, 0);
    if !view.enlarges() {
        c.movement();
    }
    c.matrix(c"m_prev_to_curr", WhichMatrix::PreviousToCurrent).vector(c"ssfx_sss", &view.shadows).whole_number(c"id_offset", 0);
    let to = c.memory(LIGHTS, size).cast::<[Vec4; SLOTS]>();
    if !to.is_null() {
        let numbers = choose(lamps, &mut *KEPT.0.get(), 1.0 + view.shadows.w);
        // Memory of the graphics card for as many numbers as were asked for, only to be written
        to.write_unaligned(numbers);
    }
    c.finish();
    c.copy(Target::SssLamps, Target::SssLampsTemp);

    c.over(Target::SssLampsTemp, Depth::None, WHITE, Shader::SssLamps, 1);
    c.movement().whole_number(c"id_offset", 1);
    c.memory(LIGHTS, size);
    c.finish();
    c.copy(Target::SssLamps2, Target::SssLampsTemp);
    c.over(Target::SssLampsTemp, Depth::None, WHITE, Shader::SssLamps, 2).finish();
}
