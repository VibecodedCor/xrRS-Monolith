//! What an explosion does and in which order: `CExplosive::Explode`, its part of `UpdateCL`, `ExplodeWaveProcess` and
//! `CWalmarkManager`, from `src/xrGame/Explosive.cpp` and `wallmark_manager.cpp`. The numbers are in [`super::explosive`], what a blast does
//! to an object in [`crate::hit`].
//!
//! The level, what is near and the bodies are asked here. What is asked may run a script or come
//! back for the same explosive, so nothing of it is borrowed over a question.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an explosive of the game and its object, which are there as long as it is used.

use super::explosive::{flag, Explosion, BURNS, OVER};
use super::magazine::Numbers;
use super::missile::Missile;
use super::small::{goes_away, usual_material};
use crate::area::{self, target, Found, RayDefs};
use crate::bullet::Force;
use crate::bullet_list::{cartridge, Shot};
use crate::camera_lists;
use crate::cars::{life::initiator, Car};
use crate::cdb::{ray_query, OPT_ONLYFIRST};
use crate::engine_device::data;
use crate::game_server::events::ev;
use crate::game_sound::calls::Ini;
use crate::gear::blasts;
use crate::gear::shapes::Mark;
use crate::grass::xr_rs_grass_blast;
use crate::graphics::settings::ps_ssfx_int_grass_params_2;
use crate::helicopter::Heli;
use crate::hit::{blast_effect, fragment, push, Blast, Blow, Charge, PackedPlace, Push, Source, World};
use crate::math::random::Random;
use crate::math::{Box3, Matrix, Vec3};
use crate::mutants::settings::needed;
use crate::net_packet::NetPacket;
use crate::object::{Kind, Object};
use crate::physics::hands;
use crate::shots::shoot;
use crate::weather_config::Section;
use crate::graphics::marking::mark_level;
use crate::graphics::kept_shaders::{xr_rs_marks_add, Marks};
use crate::physics::made::room_for_explosion;
use crate::things::controlled;
use crate::view_effects::ffi::StrengthOf;
use crate::whole::{config, config_of, everybody, send_hit};
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null;

/// `effExplodeHit`
const EXPLOSION: i32 = 54;
/// `BLASTED_OBJ_PROCESSED_PER_FRAME`
const REACHED_IN_A_FRAME: u32 = 3;

/// `Initiator`: who has it on his conscience
unsafe fn who_did_it(e: *mut Explosion, object: Object) -> u16 {
    match object.whole::<Car>() {
        Some(car) => initiator(car),
        None if (*e).blast.by == NOBODY => object.id(),
        None => (*e).blast.by,
    }
}
const NOBODY: u16 = u16::MAX;

/// `OnBeforeExplosion`
unsafe fn begins(e: *mut Explosion, object: Object) {
    unsafe {
        if !(*e).script.is_empty() {
            let script = (*e).script.clone();
            object.tell_scripts(&script);
        }
        (*e).blast.is_hidden = false;
        if (*e).blast.hides {
            hide(e, object);
        }
    }
}

/// `OnAfterExplosion`: the object goes, too.
unsafe fn is_over(e: *mut Explosion, object: Object) {
    unsafe {
        (*e).end();
        goes_away(object);
    }
}

/// `frags`: what every splinter of one explosion is like
fn splinter(e: &Explosion, (weapon, by, material): (u16, u16, u16), numbers: &Numbers, dir: Vec3, number: i32) -> Shot {
    let blast = &e.blast;
    let flags = [
        (cartridge::TRACER, blast.frag_tracer),
        (cartridge::RICOCHET, blast.frag_ricochets),
        (cartridge::MAGNETIC_BEAM, blast.frag_beam),
    ];
    Shot {
        pos: blast.at,
        dir,
        speed: blast.frag_speed,
        force: Force { power: blast.frag_hit, impulse: blast.frag_impulse },
        distance: blast.frag_reach,
        air_resistance: blast.frag_air,
        hit_type: blast.frag_hit_type,
        number,
        // The list of bullets fills these in.
        id: 0,
        frame: 0,
        time: 0,
        parent: by,
        weapon,
        material,
        cartridge_flags: flags.iter().filter(|f| f.1).map(|f| f.0).sum(),
        one_tracer_in_five: blast.frag_one_tracer_in_five,
        sends_hit: true,
        aimed: false,
        is_silenced: false,
        shows_silenced: false,
        section: null(),
        numbers,
    }
}

/// `CCartridge` with nothing in it, and what the config says of splinters
fn splinter_numbers(e: &Explosion) -> Numbers {
    Numbers {
        distance: 1.0,
        spread: 1.0,
        hit: 1.0,
        impulse: 1.0,
        armor_piercing: e.blast.frag_pierces,
        air_resistance: e.blast.frag_air,
        speed: 1.0,
        recoil: 1.0,
        pellets: 1,
        wear: 1.0,
        mark_size: e.blast.mark_size,
        color: e.blast.frag_color,
        tracer_silenced: 0,
    }
}

/// `CWalmarkManager`: marks on the walls nearby
unsafe fn leave_marks(pictures: &mut Marks, from: Vec3, rules: &Section) {
    let (reach, size): (f32, f32) = (needed(rules, c"dist"), needed(rules, c"size"));
    let mut left: u32 = needed(rules, c"max_count");
    let Some(level) = area::level() else { return };
    let mut walls = Vec::new();
    level.box_query(from, Vec3::splat(reach), 0, &mut |hit| walls.push((hit.id, hit.verts)));
    for (id, triangle) in walls {
        if left == 0 {
            break;
        }
        let mut mark = Mark { from, triangle, reach, place: Vec3::ZERO, dir: Vec3::ZERO, free: 0.0, is_there: 0 };
        mark.decide();
        if mark.is_there == 0 {
            continue;
        }
        let mut behind = false;
        if let Some(level) = level.view().filter(|_| mark.free > 0.0) {
            ray_query(level, from, mark.dir, mark.free, OPT_ONLYFIRST, &mut |_| behind = true);
        }
        if !behind {
            if pictures.is_empty() {
                xr_rs_marks_add(pictures, needed::<*const c_char>(rules, c"wallmarks"));
            }
            mark_level(pictures, &mark.place, size, id);
            left -= 1;
        }
    }
}

/// `CExplosive::IsExploding`
pub(crate) unsafe fn is_going_on(e: *mut Explosion) -> bool {
    (*e).blast.flags & flag::EXPLODES != 0
}

/// `CExplosive::Explode`
pub unsafe fn explode(e: *mut Explosion, object: Object) {
    unsafe {
        (*e).blast.flags |= flag::EXPLODES;
        object.work(true);
        let strength = ps_ssfx_int_grass_params_2.get();
        xr_rs_grass_blast(object.id(), &(*e).blast.at, &Vec3::new(0.0, -99.0, 0.0), 1.33, strength[1], strength[0], (*e).blast.radius * 2.0);
        begins(e, object);
        if let Some(grenade) = object.whole::<Missile>() {
            Missile::tells_end(grenade);
        }
        Explosion::sound(e, object);
        leave_marks(&mut (*e).marks, (*e).blast.at, &Section::new(&config(), c"explosion_marks"));
        (*e).show(&object.speed());

        let who = (object.id(), who_did_it(e, object), usual_material());
        let numbers = splinter_numbers(&*e);
        for i in 0..(*e).blast.frags {
            // One at a time: other threads draw from the same generator.
            let dir = fragment(&mut *everybody().random_unlocked());
            let mut shot = splinter(&*e, who, &numbers, dir, i + 1);
            shoot(&mut shot);
        }
        if !object.is_local() {
            return;
        }

        let mut near = Vec::new();
        area::each_near((*e).blast.at, (*e).blast.radius, |thing| {
            if thing.is(Kind::PhysicsShellHolder) && thing.id() != object.id() {
                near.push(thing);
            }
        });
        (*e).waiting = near;
        if !(*e).is_whole {
            make_room(object, || ((*e).blast.size, (*e).blast.at) = room_for_explosion(object, (*e).blast.size, (*e).blast.at));
        }
        if let Some(player) = controlled() {
            let shakes = blasts::shake(player.position(), (*e).blast.at);
            if shakes > 0.0 && *(*e).shakes_by != *c"$no_effector" {
                if let Some(cameras) = camera_lists::of_player() {
                    let strength = StrengthOf::fixed(shakes.clamp(0.001, 1.5));
                    camera_lists::ffi::xr_rs_cameras_add_named(cameras, EXPLOSION, (*e).shakes_by.as_ptr(), &strength);
                }
            }
        }
    }
}

/// `ActivateExplosionBox`: its own body is not in the way.
unsafe fn make_room(object: Object, look: impl FnOnce()) {
    let body = object.body().filter(|&body| unsafe { hands::is_active(body) });
    if let Some(body) = body {
        unsafe { hands::collide(body, false) };
    }
    look();
    if let Some(body) = object.body().filter(|&body| unsafe { hands::is_active(body) }) {
        unsafe { hands::collide(body, true) };
    }
}

struct Rays {
    /// What the rays go to, and through
    to: Object,
}

impl World for Rays {
    fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&Found, f32) -> bool) {
        // SAFETY: what is hit is still in the level.
        area::each_hit(ray, self.to.address(), |hit| meet(hit, unsafe { area::stops_shots(hit) }));
    }
    fn random(&mut self) -> &mut Random {
        unsafe { &mut *everybody().random_unlocked() }
    }
}

/// What the blast needs to know of something nearby. None if there is nothing to see of it.
unsafe fn meets(e: *const Explosion, object: Object, thing: Object) -> Option<Blast> {
    let bounds = thing.bounds()?;
    let empty = Source { kind: 1, size: Vec3::ZERO, place: Matrix::IDENTITY, bounds: Box3 { min: Vec3::ZERO, max: Vec3::ZERO } };
    unsafe {
        let source = match (*e).is_whole {
            true => Source { kind: 2, place: object.place(), bounds: object.bounds().unwrap_or(empty.bounds), ..empty },
            false => Source { size: (*e).blast.size, ..empty },
        };
        let volume = thing.body().filter(|&body| hands::is_active(body)).map_or(f32::INFINITY, |body| hands::volume(body));
        Some(Blast { center: (*e).blast.at, radius: (*e).blast.radius, source, place: thing.place(), bounds, volume })
    }
}

/// `ExplodeWaveProcess`: the blast reaches some of what is nearby.
unsafe fn reach(e: *mut Explosion, object: Object) {
    unsafe {
        (*e).waiting.retain(|thing| !thing.goes());
        for _ in 0..REACHED_IN_A_FRAME {
            let Some(&thing) = (*e).waiting.last() else { return };
            if let Some((blast, center)) = meets(e, object, thing).zip(thing.center()) {
                let effect = blast_effect(&mut Rays { to: thing }, &blast);
                let b = &(*e).blast;
                let push = push(&Charge { center: b.at, power: b.hit, impulse: b.impulse, up: b.up }, center, effect);
                if push.sent != 0 {
                    strike(e, object, thing, &push, center);
                }
            }
            (*e).waiting.pop();
        }
    }
}

unsafe fn strike(e: *mut Explosion, object: Object, thing: Object, push: &Push, center: Vec3) {
    unsafe {
        let blow = Blow {
            who_id: who_did_it(e, object),
            weapon_id: object.id(),
            dir: push.dir,
            power: push.power,
            impulse: push.impulse,
            kind: (*e).blast.hit_type,
            bone: 0,
            place: PackedPlace(center),
            ..Blow::NONE
        };
        send_hit(thing.id(), &blow);
    }
}

/// `HideExplosive`: nothing is left of it but the explosion.
unsafe fn hide(e: *mut Explosion, object: Object) {
    object.show(false);
    object.enable(false);
    unsafe {
        if let Some(body) = object.body() {
            hands::wake(body, false);
            hands::collide(body, false);
        }
        (*e).blast.is_hidden = true;
    }
}

/// `FindNormal`: which way the ground below it faces
pub fn ground(object: Object) -> Vec3 {
    // SAFETY: the object is there.
    let radius = object.radius().unwrap_or(0.0);
    let from = object.center().unwrap_or(object.position());
    area::pick(from, Vec3::new(0.0, -1.0, 0.0), radius, target::OBJECT | target::STATIC, &[])
        .filter(|hit| hit.object.is_null())
        .and_then(|hit| area::triangle(hit.element))
        .map_or(Vec3::new(0.0, 1.0, 0.0), |([a, b, c], _)| Vec3::normal_of(a, b, c))
}

/// `UpdateCL`
pub unsafe fn frame(e: *mut Explosion, object: Object) {
    unsafe {
        // Most explosives only wait.
        if (*e).blast.flags & flag::EXPLODES == 0 {
            return;
        }
        let (work, hides) = (*e).frame((*data()).time.delta, &object.position());
        if work == OVER {
            object.work(false);
            if object.whole::<Heli>().is_none() {
                is_over(e, object);
            }
        } else if work == BURNS {
            if hides {
                hide(e, object);
            }
            reach(e, object);
        }
    }
}

/// `GenExplodeEvent`: everybody hears that it explodes there.
pub unsafe fn announce(e: *mut Explosion, object: Object, at: Vec3, facing: Vec3) {
    unsafe {
        if !object.is_local() {
            return;
        }
        let by = who_did_it(e, object);
        object.send_event(ev::GRENADE_EXPLODE, |packet| {
            let told = packet.w_u16(by).and_then(|()| packet.w_vec3([at.x, at.y, at.z])).and_then(|()| packet.w_vec3([facing.x, facing.y, facing.z]));
            told.expect("a number and two places");
        });
        (*e).blast.flags |= flag::EVENT_SENT;
    }
}

/// `OnEvent`: what [`announce`] has sent
pub unsafe fn hears(e: *mut Explosion, object: Object, packet: *mut NetPacket, event: u32) {
    unsafe {
        if event != u32::from(ev::GRENADE_EXPLODE) || (*e).blast.flags & flag::EXPLODES != 0 {
            return;
        }
        const SHORT: &str = "the event of an explosion is too short";
        let by = (*packet).r_u16().expect(SHORT);
        let [at, facing] = [0, 1].map(|_| {
            let [x, y, z] = (*packet).r_vec3().expect(SHORT);
            Vec3::new(x, y, z)
        });
        (*e).blast.by = by;
        (*e).blast.aim(at, facing);
        explode(e, object);
        (*e).blast.left = (*e).blast.whole;
    }
}

/// `net_Relcase`
pub unsafe fn forget(e: *mut Explosion, thing: Object) {
    let e = unsafe { &mut *e };
    if e.blast.by == thing.id() {
        e.blast.by = u16::MAX;
    }
    if let Some(at) = e.waiting.iter().position(|&waits| waits == thing) {
        e.waiting.remove(at);
    }
}

/// `Load`
pub unsafe fn read(e: *mut Explosion, name: &CStr) {
    (*e).read(&Section::new(&config(), name), Ini::SETTINGS, name);
}

/// Of a model or of a spawned thing
pub(crate) unsafe fn read_of(e: *mut Explosion, ini: *mut c_void, name: &CStr) {
    unsafe {
        let config = config_of(ini);
        (*e).read(&Section::new(&config, name), Ini::of(crate::engine_core::configs::config_of(ini.cast())), name);
    }
}

