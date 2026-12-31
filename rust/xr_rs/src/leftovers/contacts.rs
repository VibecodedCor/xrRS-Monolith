//! What a contact between a body and the level looks and sounds like, `physics_game.cpp`: a mark, a sound, dust or a
//! splash. The physics tells of each contact, from its own thread. Marks and particles wait in [`calls`](super::calls).
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::calls;
use crate::graphics::kept_shaders::xr_rs_mark_any;
use crate::materials::{self, xr_rs_materials_meet};
use crate::object::{Kind, Object};
use crate::physics::shapes::{touch_of_level, LevelTouch};
use crate::physics::tri_collider::Contact;
use crate::cdb::Tri;
use crate::whole;

const SOUND_DISTANCE: f32 = 70.0;
const PARTICLES_DISTANCE: f32 = 70.0;
/// Not a limit of the physics, only for the loudness
const MASS_LIMIT: f32 = 10000.0;
/// `collide_volume_min`, `collide_volume_max`
const VOLUME: [f32; 2] = [0.0, 200.0];
/// `default_l_limit`
const SPEED_LIMIT: f32 = 150.0;

const PASSABLE: u32 = 1 << 7;
const LIQUID: u32 = 1 << 9;

/// The speeds from which on there is something
struct Least {
    mark: f32,
    particles: f32,
    /// For the loudness alone: a sound needs what the material of the body says.
    volume: f32,
}
/// `EffectPars`, `CharacterEffectPars`
const THING: Least = Least { mark: 30.0, particles: 15.0, volume: 10.0 };
const CHARACTER: Least = Least { mark: 100.0, particles: 60.0, volume: 20.0 };

/// Whether particles are due. For a splash less is enough, unless it is somebody walking.
fn raises(liquid: bool, character: bool, speed: f32, least: f32) -> bool {
    speed > least || (liquid && !character && speed > least / 4.0)
}

fn volume(speed: f32, [quietest, loudest]: [f32; 2], speed_limit: f32, least: f32) -> f32 {
    quietest + speed * (loudest - quietest) / (MASS_LIMIT.sqrt() * speed_limit - least)
}

/// `TContactShotMark`: something touches a triangle of the level. The physics calls it.
unsafe fn touches(triangle: *const Tri, contact: *mut Contact, least: &Least) {
    let Some(LevelTouch { at, normal, speed, level_material, material, holder, has_attachment, is_character }) = touch_of_level(triangle, contact) else { return };
    // The one of the level first
    let Some(pair) = xr_rs_materials_meet(level_material, material).as_ref() else { return };
    let ground = materials::at(level_material).map_or(0, |it| it.numbers().flags);
    let least_for_sound = materials::at(material).map_or(f32::INFINITY, |it| it.numbers().collision_sound_velocity);
    let is_liquid = ground & LIQUID != 0;
    let is_hard = has_attachment || ground & PASSABLE == 0;

    let distance = at.sub((*crate::engine_device::data()).numbers.position).square_magnitude();
    if speed > least.mark && !pair.marks().is_empty() {
        let marks = pair.marks();
        calls::mark(xr_rs_mark_any(marks.as_ptr(), marks.len() as u32), at, triangle.cast_mut().cast());
    }
    if distance < SOUND_DISTANCE * SOUND_DISTANCE && !pair.collision_sounds().is_empty() {
        if !is_hard && !holder.is_null() {
            // Only who is or was alive has a sound of its own there.
            if let Some(who) = Object::of_holder(holder).filter(|who| who.is(Kind::EntityAlive)) {
                crate::ragdoll::support::sound_at(crate::ragdoll::support::of(who), pair, &at);
            }
        } else if is_hard && speed > least_for_sound {
            whole::any(pair.collision_sounds()).play_loud(&at, volume(speed, VOLUME, SPEED_LIMIT, least.volume));
        }
    }
    if distance < PARTICLES_DISTANCE * PARTICLES_DISTANCE && !pair.dust().is_empty() {
        let name = whole::any(pair.dust()).c_text(); // drawn whether it is needed or not
        if raises(is_liquid, is_character, speed, least.particles) {
            (if is_liquid { calls::splash } else { calls::dust })(name, normal, at);
        }
    }
}

/// What the physics call for each contact of a thing with the level: `ContactShotMark`
pub(crate) unsafe extern "C-unwind" fn thing_touches(triangle: *const Tri, contact: *mut Contact) {
    touches(triangle, contact, &THING);
}
/// The same of characters: `CharacterContactShotMark`
pub(crate) unsafe extern "C-unwind" fn character_touches(triangle: *const Tri, contact: *mut Contact) {
    touches(triangle, contact, &CHARACTER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_splashes_only_of_things() {
        assert!(raises(true, false, 5.0, 15.0) && !raises(true, true, 5.0, 15.0) && !raises(false, false, 5.0, 15.0));
        assert!(raises(true, true, 16.0, 15.0) && !raises(true, false, 3.0, 15.0));
    }

    #[test]
    fn loudness_grows_with_speed() {
        assert_eq!(volume(0.0, [0.5, 200.0], 150.0, 10.0), 0.5);
        assert!(volume(100.0, [0.0, 200.0], 150.0, 10.0) > volume(50.0, [0.0, 200.0], 150.0, 10.0));
    }
}
