//! What happens to the helicopter: it comes and goes, it is hit and falls, and a saved game keeps it. `CHelicopter`
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::object::Kind;
use crate::scripts::listeners::Event;
use super::*;
use crate::entities::fields::{ALifeHelicopterFields, VisualFields};
use crate::game_server::events::ev;
use crate::net_packet::{NetPacket, Result};
use crate::physics::contacts::Meeting;
use crate::physics::hands::Toucher;
use crate::physics::made;
use crate::solids::pieces;
use crate::vehicles::joints;
use crate::whole::{is, Deed, What, Whole};
use core::ffi::c_void;
use std::sync::{Mutex, PoisonError};

/// Helicopters that fall, by the addresses of their objects: what touches one of them only knows the object.
static FALLING: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

fn falling<R>(what: impl FnOnce(&mut Vec<(usize, usize)>) -> R) -> R {
    what(&mut FALLING.lock().unwrap_or_else(PoisonError::into_inner))
}

/// `CollisionCallbackAlife`: nothing stops it as long as it flies.
unsafe extern "C-unwind" fn passes(collides: *mut bool, _: bool, _: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    *collides = false;
}

/// `CollisionCallbackDead`: once it falls, it explodes as soon as it touches something.
unsafe extern "C-unwind" fn strikes(collides: *mut bool, is_first: bool, touch: *mut Meeting, _: *mut c_void, _: *mut c_void) {
    *collides = true;
    let mut side = Toucher { holder: null_mut(), was_at: Vec3::ZERO, is_pushed: false };
    let own = if hands::toucher(touch, !is_first, &mut side) { Object::of_holder(side.holder) } else { None };
    let Some(own) = own.map(|own| own.address() as usize) else { return };
    if let Some(h) = falling(|all| all.iter().find(|one| one.0 == own).map(|one| one.1 as *mut Heli)) {
        if !(*h).has_exploded {
            (*h).ready_to_explode = true;
        }
    }
}

/// Nothing holds its body any more.
pub(super) unsafe fn free_shell(h: *mut Heli) {
    let shell = shell(h);
    let own = (*h).me.object.address() as usize;
    falling(|all| {
        all.retain(|one| one.0 != own);
        all.push((own, h as usize));
    });
    hands::lead_bones(shell, true);
    hands::tell_touch(shell, Some(strikes));
    made::mark_level((*h).me.shell());
}

impl Drop for Heli {
    fn drop(&mut self) {
        let own = self.me.object.address() as usize;
        falling(|all| all.retain(|one| one.0 != own));
    }
}

/// `Load`
unsafe fn read_all(h: *mut Heli, deed: Deed) {
    let me = (*h).me;
    me.usual(deed);
    load(h);
    let section = deed.text();
    me.with_section_of_game(section, |from| {
        crate::condition::read_immunities(&from.other(from.ask_text(c"immunities_sect", true).unwrap_or_default()), false, &mut (*h).immunities);
        (*h).launcher.read(from);
        (*h).rocket = from.ask_text(c"rocket_class", true).unwrap_or_default().to_owned();
    });
    let (at, muzzle) = (&raw const (*h).muzzle_at, &raw const (*h).muzzle);
    (*h).trigger.load(section, at, muzzle);
    // Its section has just said how far bullets spread without a trail.
    use_trail(h, (*h).enemy.has_trail);
}

/// `net_Spawn`
unsafe fn appear(h: *mut Heli, deed: Deed) -> bool {
    let me = (*h).me;
    begin(h);
    if !me.usual(deed) {
        return false;
    }
    me.skeleton_comes(deed);
    for _ in 0..4 {
        launcher::spawn(me.object, &(*h).rocket);
    }
    let model = me.model();
    assert!(!model.is_null(), "a helicopter has no model with bones");
    let ini = models::settings(model);
    find_bones(h);
    me.read_blast(ini);
    (*me.explosion()).blast.by = me.object.id();
    joints::take(model, (*h).gun_bones, &raw const (*h).gun);
    let record = me.record(deed);
    let moves = models::moves(model);
    if !moves.is_null() {
        models::play_needed(moves, record.of::<VisualFields>().startup_animation.c_str().unwrap_or_default().as_ptr());
        models::calculate(model, true);
    }
    (*h).trigger.have_light(true);
    me.show(true, true);
    be_heard(h, record.of::<ALifeHelicopterFields>().engine_sound.c_str().unwrap_or_default());
    if health(h) > 0.0 {
        me.work(true);
    }
    if me.has_section(ini, c"destroyed") {
        pieces::load(me.pieces(), ini, c"destroyed", true);
    }
    models::keep_near(me.object.visual().cast(), true);
    true
}

/// `SpawnInitPhysics`
unsafe fn embody(h: *mut Heli) {
    let shell = (*h).me.make_shell(false);
    if health(h) > 0.0 {
        hands::lead_bones(shell, false);
        hands::tell_touch(shell, Some(passes));
        hands::hush_level(shell);
        hands::wake(shell, false);
    }
}

/// `net_Destroy`
unsafe fn vanish(h: *mut Heli, deed: Deed) {
    let me = (*h).me;
    me.usual(deed);
    (*h).trigger.have_light(false);
    me.skeleton_goes();
    pieces::forget(me.pieces());
    let own = me.object.address() as usize;
    falling(|all| all.retain(|one| one.0 != own));
    leave(h);
}

/// `Hit`
unsafe fn hit(h: *mut Heli, deed: Deed) {
    let me = (*h).me;
    let blow = deed.blow();
    let is_own = blow.who == Some(me.object);
    if is_hit(h, blow.power, blow.bone as i16, blow.kind, is_own) {
        if let Some(who) = blow.who.filter(|who| [Kind::Actor, Kind::Stalker, Kind::CustomZone].iter().any(|&kind| who.is(kind))) {
            me.object.tell(Event::HelicopterHit, (blow.power, blow.impulse, f64::from(blow.kind), f64::from(who.id())));
        }
        pieces::be_hit(me.pieces(), blow);
    }
}

// ---- saved games -------------------------------------------------------------------------

/// `save`
unsafe fn save(h: *mut Heli, packet: &mut NetPacket) -> Result<()> {
    let h = &*h;
    let m = &h.movement;
    packet.w_s16(m.kind as i16)?;
    packet.w_u32(m.first as u32)?;
    packet.w_string_z(&h.path_name)?;
    for number in [m.max_speed, m.speeds_up, m.slows_down, m.speed_there] {
        packet.w_float(number)?;
    }
    packet.w_vec3(m.target.into())?;
    packet.w_float(m.speed)?;
    packet.w_float(m.acceleration)?;
    packet.w_vec3(m.place.into())?;
    packet.w_float(m.heading)?;
    packet.w_float(m.pitch)?;
    packet.w_vec3(m.center.into())?;
    packet.w_float(m.radius)?;
    packet.w_u8(m.is_reversed.into())?;
    packet.w_float(m.range)?;
    if m.kind == kind::PATROL {
        packet.w_s32(m.vertex)?;
    }

    packet.w_s16(h.body.kind as i16)?;
    packet.w_u8(h.body.looks.into())?;
    packet.w_vec3(h.body.turned.into())?;

    let e = &h.enemy;
    packet.w_s16(e.kind as i16)?;
    packet.w_vec3(e.place.into())?;
    packet.w_u16(e.id)?;
    packet.w_float(e.longest_trail)?;
    packet.w_u8(e.has_trail.into())?;

    packet.w_vec3(h.me.object.position().into())?;
    packet.w_float(h.gun_tolerance)?;
    packet.w_u8(h.uses_rockets.into())?;
    packet.w_u8(h.uses_gun.into())?;
    for number in [h.rocket_range.x, h.rocket_range.y, h.gun_range.x, h.gun_range.y] {
        packet.w_float(number)?;
    }
    packet.w_u32(h.rocket_pause)?;
    packet.w_u8(h.both_sides.into())
}

/// What is in a saved game
struct Saved(Me, Deed);

impl Saved {
    unsafe fn bytes<const N: usize>(&self) -> [u8; N] {
        core::array::from_fn(|_| self.0.byte(self.1))
    }
    unsafe fn yes(&self) -> bool {
        self.0.byte(self.1) != 0
    }
    unsafe fn short(&self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }
    /// An `s16` that says which of some kinds
    unsafe fn kind(&self) -> u32 {
        self.short() as i16 as u32
    }
    unsafe fn long(&self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }
    unsafe fn number(&self) -> f32 {
        f32::from_bits(self.long())
    }
    unsafe fn place(&self) -> Vec3 {
        let [x, y, z] = core::array::from_fn(|_| self.number());
        Vec3::new(x, y, z)
    }
    unsafe fn text(&self) -> Vec<u8> {
        let mut text = Vec::new();
        loop {
            match self.0.byte(self.1) {
                0 => return text,
                letter => text.push(letter),
            }
        }
    }
}

/// `load`
unsafe fn restore(h: *mut Heli, deed: Deed) {
    let from = Saved((*h).me, deed);
    let m = &raw mut (*h).movement;
    (*m).kind = from.kind();
    (*m).first = from.long() as i32;
    (*h).path_name = from.text();
    (*m).max_speed = from.number();
    (*m).speeds_up = from.number();
    (*m).slows_down = from.number();
    (*m).speed_there = from.number();
    (*m).target = from.place();
    (*m).speed = from.number();
    (*m).acceleration = from.number();
    (*m).place = from.place();
    (*m).heading = from.number();
    (*m).pitch = from.number();
    (*m).center = from.place();
    (*m).radius = from.number();
    (*m).is_reversed = from.yes();
    (*m).range = from.number();
    let mut path = null();
    if (*m).kind == kind::PATROL {
        path = find_mended(&(*h).path_name, true);
        (*m).vertex = from.long() as i32;
    }

    (*h).body.kind = from.kind();
    (*h).body.looks = from.yes();
    (*h).body.turned = from.place();

    let e = &raw mut (*h).enemy;
    (*e).kind = from.kind();
    (*e).place = from.place();
    (*e).id = from.short();
    (*e).longest_trail = from.number();
    (*e).has_trail = from.yes();

    (*h).me.object.set_position(from.place());
    (*h).gun_tolerance = from.number();
    go_on_with(h, path);
    (*h).uses_rockets = from.yes();
    (*h).uses_gun = from.yes();
    for range in [&raw mut (*h).rocket_range, &raw mut (*h).gun_range] {
        *range = Vec2::new(from.number(), from.number());
    }
    (*h).rocket_pause = from.long();
    (*h).both_sides = from.yes();
}

impl Whole for Heli {
    const IS: u32 = is::WITHOUT_SHADOW;
    const WANTS: u32 = What::Reads.bit() | What::BeginsAgain.bit();

    unsafe fn new(me: Me) -> Heli {
        me.object.show_to_ai(true);
        Heli::make(me)
    }

    unsafe fn does(h: *mut Heli, deed: Deed) -> bool {
        let me = (*h).me;
        match deed.what {
            What::Comes => return appear(h, deed),
            What::Body => embody(h),
            What::Goes => vanish(h, deed),
            What::Reads => read_all(h, deed),
            What::BeginsAgain => {
                me.usual(deed);
                reset(h);
            }
            What::Frame => {
                me.usual(deed);
                frame(h);
            }
            What::Think if !me.object.is_enabled() => {}
            What::Think => {
                me.usual(deed);
                if (*me.pieces()).is_destroyed() {
                    pieces::think(me.pieces(), me.solid);
                } else {
                    me.skeleton_thinks();
                }
                ready_weapons(h);
            }
            What::SaveState => {
                me.usual(deed);
                me.skeleton_saves(deed);
            }
            What::Event => {
                me.usual(deed);
                if let what @ (ev::TAKE | ev::REJECT | ev::LAUNCH_ROCKET) = deed.which as u16 {
                    let rocket = deed.packet().r_u16().expect("a helicopter is not told which rocket");
                    match what {
                        ev::TAKE => launcher::attach(&raw mut (*h).launcher, me.object, rocket),
                        _ => launcher::detach(&raw mut (*h).launcher, rocket, what == ev::LAUNCH_ROCKET),
                    }
                }
            }
            What::Hit => hit(h, deed),
            What::Pushed => {
                if health(h) <= 0.0 {
                    me.usual(deed);
                }
            }
            What::Save => save(h, deed.packet()).expect("a helicopter is too large for its packet"),
            What::Load => restore(h, deed),
            _ => return me.usual(deed),
        }
        true
    }

    unsafe fn skeleton(it: *mut Heli) -> Option<*mut Skeleton> {
        Some(&raw mut (*it).skeleton)
    }

    unsafe fn pieces(it: *mut Heli) -> Option<*mut Pieces> {
        Some(&raw mut (*it).pieces)
    }
}
