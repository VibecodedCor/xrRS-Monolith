//! What a hit does to somebody, how wounds and radiation wear them down, and whom a blast reaches.
//! Ported from `src/xrGame/EntityCondition.cpp`, `Wound.cpp`, `hit_immunity.cpp` and
//! `Explosive.cpp`.
//!
//! Somebody's numbers and wounds are in a [`Condition`]. The objects, their armour and the scripts stay in C++;
//! [`Life`] and [`World`] ask for them.

use crate::area::{target, Found, RayDefs};
use crate::cdb::OPT_CULL;
use crate::condition::Condition;
use crate::math::random::Random;
use crate::math::scalar::{clamp, is_zero, min};
use crate::math::{Box3, Matrix, Vec3, EPS, EPS_L, EPS_S};
use crate::net_packet::{self, NetPacket};
use core::ptr::null_mut;

/// `ALife::EHitType`
pub mod kind {
    pub const BURN: u32 = 0;
    pub const SHOCK: u32 = 1;
    pub const CHEMICAL_BURN: u32 = 2;
    pub const RADIATION: u32 = 3;
    pub const TELEPATIC: u32 = 4;
    pub const WOUND: u32 = 5;
    pub const FIRE_WOUND: u32 = 6;
    pub const STRIKE: u32 = 7;
    pub const EXPLOSION: u32 = 8;
    /// A hit of a knife that kills at once. It counts as [`WOUND`].
    pub const WOUND_2: u32 = 9;
    pub const LIGHT_BURN: u32 = 10;
    pub const COUNT: usize = 11;
}

/// `MIN_HEALTH`
const MIN_HEALTH: f32 = -0.01;
/// `WOUND_MAX`
const WOUND_MAX: f32 = 10.0;
/// `CWound::m_Wounds`: how bad a wound is, by kind of hit.
pub type Sizes = [f32; kind::COUNT];

/// `SEntityBody`: the numbers of `CEntityCondition` without the health.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Body {
    pub(crate) power: f32,
    pub(crate) radiation: f32,
    pub(crate) psy_health: f32,
    pub(crate) morale: f32,
    pub(crate) power_max: f32,
    pub(crate) radiation_max: f32,
    pub(crate) psy_health_max: f32,
    pub(crate) morale_max: f32,
    /// What the next update adds.
    pub(crate) delta_health: f32,
    pub(crate) delta_power: f32,
    pub(crate) delta_radiation: f32,
    pub(crate) delta_psy_health: f32,
    pub(crate) delta_circumspection: f32,
    pub(crate) delta_morale: f32,
    pub(crate) health_restore_boost: f32,
    pub(crate) bleed_speed: f32,
    pub(crate) min_wound_size: f32,
    /// How much of a hit goes into health, and how much into power.
    pub(crate) health_hit_part: f32,
    pub(crate) power_hit_part: f32,
    /// Boosters. An immunity counts per share, a protection as it is.
    pub(crate) burn_immunity: f32,
    pub(crate) shock_immunity: f32,
    pub(crate) radiation_immunity: f32,
    pub(crate) telepatic_immunity: f32,
    pub(crate) chemical_burn_immunity: f32,
    pub(crate) explosion_immunity: f32,
    pub(crate) strike_immunity: f32,
    pub(crate) fire_wound_immunity: f32,
    pub(crate) wound_immunity: f32,
    pub(crate) radiation_protection: f32,
    pub(crate) telepatic_protection: f32,
    pub(crate) chemical_burn_protection: f32,
    /// By the last hit.
    pub(crate) health_lost: f32,
    /// Who has more health than this survives any hit with `last_chance_health`, and cannot be
    /// harmed for a while.
    pub(crate) kill_hit_threshold: f32,
    pub(crate) last_chance_health: f32,
    pub(crate) invulnerable_time: f32,
    pub(crate) invulnerable_time_delta: f32,
    /// Seconds since the last update, in game time.
    pub(crate) delta_time: f32,
    pub(crate) hit_bone_scale: f32,
    pub(crate) wound_bone_scale: f32,
    pub(crate) last_time: u64,
    pub(crate) bleeding: u8,
    pub(crate) time_valid: u8,
    pub(crate) can_be_harmed: u8,
}

impl Body {
    /// `SetMaxPower`
    pub(crate) fn set_max_power(&mut self, x: f32) {
        self.power_max = clamp(x, 0.1, 1.0);
    }
}

/// `SConditionChangeV`: what a second changes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub(crate) radiation: f32,
    pub(crate) psy_health: f32,
    pub(crate) circumspection: f32,
    pub(crate) morale: f32,
    pub(crate) radiation_health: f32,
    pub(crate) bleeding: f32,
    pub(crate) wound_incarnation: f32,
    pub(crate) health_restore: f32,
}

/// Somebody who can be hurt. Scripts may change everything in here whenever they are called.
#[derive(Clone, Copy)]
pub struct Subject {
    who: *mut Condition,
    on_server: bool,
    asleep: bool,
}

// SAFETY of all of these: whoever makes a `Subject` keeps the condition alive during the call. The borrow
// ends before C++ is called again.
impl Subject {
    pub(crate) fn new(who: *mut Condition, on_server: bool, asleep: bool) -> Self {
        Self { who, on_server, asleep }
    }
    fn body(&mut self) -> &mut Body {
        unsafe { &mut (*self.who).body }
    }
    fn health(&mut self) -> &mut f32 {
        unsafe { &mut (*self.who).health }
    }
    fn wounds(&mut self) -> &mut [Box<Wound>] {
        unsafe { &mut (*self.who).wounds }
    }
    fn wound(&mut self, bone: u16) -> &mut Wound {
        unsafe { (*self.who).wound_of(bone) }
    }
    fn immunity(&self, kind: u32) -> f32 {
        unsafe { (&(*self.who).immunities)[kind as usize] }
    }
    /// `change_v`
    fn change(&self) -> Change {
        unsafe { (*self.who).change_v(self.asleep) }
    }
    /// `CanBeHarmed`
    fn can_be_harmed(&mut self) -> bool {
        self.on_server && self.body().can_be_harmed != 0
    }
}

/// The engine packs its vectors to single bytes, so this one lies right behind a number of two.
#[repr(C, packed(2))]
#[derive(Clone, Copy, Debug)]
pub struct PackedPlace(pub Vec3);

/// `SHit`: a hit on its way, `src/xrGame/Hit.h`. Scripts may change it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Blow {
    pub time: u32,
    pub packet: u16,
    pub whom: u16,
    pub power: f32,
    pub dir: Vec3,
    pub who: Option<crate::object::Object>,
    pub who_id: u16,
    pub weapon_id: u16,
    /// [`NO_BONE`]: none
    pub bone: u16,
    /// On the bone
    pub place: PackedPlace,
    pub impulse: f32,
    /// [`kind`]
    pub kind: u32,
    pub armor_piercing: f32,
    pub add_wound: bool,
    pub is_aimed: bool,
    pub bullet_id: u32,
    pub sender_id: u32,
}

impl Blow {
    /// Nobody hits nobody.
    pub const NONE: Blow = Blow {
        time: 0,
        packet: 0,
        whom: 0,
        power: 0.0,
        dir: Vec3::ZERO,
        who: None,
        who_id: 0,
        weapon_id: 0,
        bone: NO_BONE,
        place: PackedPlace(Vec3::ZERO),
        impulse: 0.0,
        kind: 0,
        armor_piercing: 0.0,
        add_wound: false,
        is_aimed: false,
        bullet_id: u32::MAX,
        sender_id: 0,
    };

    /// `SHit::Read_Packet_Cont`: all that [`Self::packet`] says that there is
    pub fn hear(&mut self, from: &mut NetPacket) -> net_packet::Result<()> {
        const WITH_SENDER: u16 = crate::game_server::events::ev::HIT_STATISTIC;
        self.who_id = from.r_u16()?;
        self.weapon_id = from.r_u16()?;
        self.dir = from.r_dir()?.into();
        self.power = from.r_float()?;
        self.bone = from.r_u16()?;
        self.place = PackedPlace(from.r_vec3()?.into());
        self.impulse = from.r_float()?;
        self.is_aimed = from.r_u16()? != 0;
        self.kind = from.r_u16()?.into();
        if self.kind == kind::FIRE_WOUND {
            self.armor_piercing = from.r_float()?;
        }
        self.bullet_id = from.r_u32()?;
        if self.packet == WITH_SENDER {
            self.sender_id = from.r_u32()?;
        }
        Ok(())
    }

    /// `SHit::Write_Packet_Cont`, without what the statistics want
    pub fn tell(&self, packet: &mut NetPacket) -> net_packet::Result<()> {
        packet.w_u16(self.who_id)?;
        packet.w_u16(self.weapon_id)?;
        packet.w_dir(self.dir.into())?;
        packet.w_float(self.power)?;
        packet.w_u16(self.bone)?;
        packet.w_vec3({ self.place.0 }.into())?;
        packet.w_float(self.impulse)?;
        packet.w_u16(self.is_aimed.into())?;
        packet.w_u16(self.kind as u16)?;
        if self.kind == kind::FIRE_WOUND {
            packet.w_float(self.armor_piercing)?;
        }
        packet.w_u32(self.bullet_id)
    }

    /// `SHit::Read_Packet_Cont`. Who it was is a number for now.
    fn read(&mut self, packet: &mut NetPacket) -> net_packet::Result<()> {
        self.who_id = packet.r_u16()?;
        self.weapon_id = packet.r_u16()?;
        self.dir = packet.r_dir()?.into();
        self.power = packet.r_float()?;
        self.bone = packet.r_u16()?;
        self.place = PackedPlace(packet.r_vec3()?.into());
        self.impulse = packet.r_float()?;
        self.is_aimed = packet.r_u16()? != 0;
        self.kind = packet.r_u16()?.into();
        if self.kind == kind::FIRE_WOUND {
            self.armor_piercing = packet.r_float()?;
        }
        self.bullet_id = packet.r_u32()?;
        Ok(())
    }
}

// ---- C interface: src/xrGame/Hit.h ----

/// The hit in an event. What comes after it in the packet can still be read by others as if it had not been.
///
/// # Safety
/// `packet` is one of C++, and `to` has room for a hit.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hit_read(to: *mut Blow, packet: &mut NetPacket) {
    let at = packet.r_pos;
    let mut blow = Blow::NONE;
    blow.read(packet).expect("an event of a hit is too short");
    packet.r_pos = at;
    to.write(blow);
}

/// `ApplyScriptHit`: what scripts have made of it
///
/// # Safety
/// Whoever the scripts say did it is there.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_hit_take(blow: &mut Blow, told: &crate::scripts::records::Hit) {
    told.apply(blow);
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(Blow, power) == 8 && offset_of!(Blow, dir) == 12 && offset_of!(Blow, who) == 24 && offset_of!(Blow, who_id) == 32);
    assert!(offset_of!(Blow, bone) == 36 && offset_of!(Blow, place) == 38 && offset_of!(Blow, impulse) == 52 && offset_of!(Blow, kind) == 56);
    assert!(offset_of!(Blow, is_aimed) == 65 && size_of::<Blow>() == 80);
};

/// `SHit`, as far as it matters to a condition
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub power: f32,
    pub kind: u32,
    pub bone: u32,
    pub add_wound: u32,
}

/// The ways to lose the last health, for `Life::losing`.
mod loss {
    /// `OnHitHealthLoss`: not the last.
    pub const HIT: u32 = 0;
    pub const CRITICAL_HIT: u32 = 1;
    pub const CRITICAL_WOUND: u32 = 2;
    pub const CRITICAL_RADIATION: u32 = 3;
}

/// What a hit and an update ask of the game, always in the same order.
pub trait Life {
    /// `HitOutfitEffect`: the power that gets through the armour, and whether it still wounds.
    fn armor(&mut self, power: f32, add_wound: bool) -> (f32, bool);
    /// Tells the scripts, which may change the power and the kind. `part` of the power goes into
    /// health.
    fn before(&mut self, power: f32, part: f32) -> (f32, u32);
    /// The engine's random numbers: `::Random` itself, from which other threads draw meanwhile.
    fn random(&mut self) -> &mut Random;
    /// Tells the object that it loses health, in one of the ways of `loss`.
    fn losing(&mut self, how: u32, health: f32);
}

// ---- hits --------------------------------------------------------------------------------

/// `CEntityCondition::ConditionHit`: the wound that the hit made or made worse, null if none. `None` if there is no
/// such kind of hit.
pub fn hit(s: &mut Subject, g: &mut impl Life, h: &Hit) -> Option<*mut Wound> {
    let (mut power, mut wounds) = g.armor(h.power, h.add_wound != 0);
    let b = *s.body();
    let (protection, boost) = match h.kind {
        kind::BURN | kind::LIGHT_BURN => (None, b.burn_immunity),
        kind::SHOCK => (None, b.shock_immunity),
        kind::CHEMICAL_BURN => (Some(b.chemical_burn_protection), b.chemical_burn_immunity),
        kind::RADIATION => (Some(b.radiation_protection), b.radiation_immunity),
        kind::TELEPATIC => (Some(b.telepatic_protection), b.telepatic_immunity),
        kind::WOUND => (None, b.wound_immunity),
        kind::FIRE_WOUND => (None, b.fire_wound_immunity),
        kind::STRIKE => (None, b.strike_immunity),
        kind::EXPLOSION => (None, b.explosion_immunity),
        _ => return None,
    };
    // Whether it matters which bone it is
    let by_bone = matches!(h.kind, kind::BURN | kind::LIGHT_BURN | kind::WOUND | kind::FIRE_WOUND);
    wounds &= matches!(h.kind, kind::WOUND | kind::FIRE_WOUND | kind::EXPLOSION);

    if let Some(protection) = protection {
        power -= protection;
        if power < 0.0 {
            power = 0.0;
        }
    }
    let immunity = if h.kind == kind::LIGHT_BURN { kind::BURN } else { h.kind };
    power *= s.immunity(immunity) - boost;

    let part = match h.kind {
        kind::RADIATION => 1.0,
        _ if by_bone => b.health_hit_part * b.hit_bone_scale,
        _ => b.health_hit_part,
    };
    let (power, new_kind) = g.before(power, part);

    if h.kind == kind::RADIATION {
        s.body().delta_radiation += power;
        return Some(null_mut());
    }
    let harmed = s.can_be_harmed();
    let b = s.body();
    if h.kind == kind::TELEPATIC {
        b.delta_psy_health += -power;
    }
    b.health_lost = power * b.health_hit_part;
    if by_bone {
        b.health_lost *= b.hit_bone_scale;
    }
    b.delta_health -= if harmed { b.health_lost } else { 0.0 };
    b.delta_power -= power * b.power_hit_part;

    // Only the living are wounded.
    if wounds && *s.health() > 0.0 {
        let power = power * s.body().wound_bone_scale;
        return Some(add_wound(s, g.random(), power, new_kind, h.bone as u16));
    }
    Some(null_mut())
}

/// `CEntityCondition::AddWound`: makes the wound of that bone worse, by about `power`. If there is none, there is now.
pub fn add_wound(s: &mut Subject, random: &mut Random, power: f32, kind: u32, bone: u16) -> *mut Wound {
    let power = power * random.rand_f_range(0.5, 1.5);
    let wound = s.wound(bone);
    wound.add(power, kind);
    wound
}

/// `CEntityCondition::HitPowerEffect`: how much power an effort costs with this outfit, helmet and
/// backpack.
pub fn power_loss(loss: f32, worn: [Option<f32>; 3], factor: f32, bias: f32) -> f32 {
    let mut share = 0.0;
    for loss in worn {
        share += loss.unwrap_or(EPS);
    }
    share /= 3.0;
    share *= factor;
    share += bias;
    loss * clamp(share, 0.0, 1.0)
}

// ---- wounds ------------------------------------------------------------------------------

/// `CWound`: C++ gets its address, and it stays there until the wound is gone.
#[repr(C)]
#[derive(Clone, Debug)]
pub struct Wound {
    pub(crate) sizes: Sizes,
    /// `m_fDropTime`: when the next drop of blood falls.
    pub(crate) drop_time: f32,
    pub(crate) bone: u16,
    /// The one that burns, [`NO_BONE`] if none does.
    pub(crate) particle_bone: u16,
    /// Which of the fires burns, -1 if none does.
    pub(crate) fire: i32,
    pub(crate) healed: u8,
}

/// `BI_NONE`
pub const NO_BONE: u16 = 0xffff;

impl Wound {
    pub fn new(bone: u16) -> Self {
        Self { sizes: [0.0; kind::COUNT], drop_time: 0.0, bone, particle_bone: NO_BONE, fire: -1, healed: 0 }
    }
    /// `CWound::AddHit`
    pub fn add(&mut self, power: f32, kind: u32) {
        if let Some(size) = self.sizes.get_mut(kind as usize) {
            *size = clamp(*size + power, 0.0, WOUND_MAX);
        }
    }
    /// `CWound::TotalSize`
    pub fn total(&self) -> f32 {
        self.sizes.iter().fold(0.0, |sum, size| sum + size)
    }
    /// `CWound::Incarnation`
    pub fn heal(&mut self, by: f32, min_size: f32) {
        if is_zero(self.total(), EPS_S) {
            self.sizes = [0.0; kind::COUNT];
        } else {
            for size in &mut self.sizes {
                *size -= by;
                if *size < min_size {
                    *size = 0.0;
                }
            }
        }
    }
}

/// `CEntityCondition::BleedingSpeed`
pub fn bleeding(wounds: &[Box<Wound>], speed: f32) -> f32 {
    let total = wounds.iter().fold(0.0, |sum, wound| sum + wound.total());
    clamp(total * speed, 0.0, 10.0)
}

/// `CEntityCondition::ChangeBleeding`
pub fn heal(wounds: &mut [Box<Wound>], by: f32, min_size: f32) {
    for wound in wounds {
        wound.heal(by, min_size);
        if is_zero(wound.total(), EPS_S) {
            wound.healed = 1;
        }
    }
}

// ---- time --------------------------------------------------------------------------------

/// `CEntityCondition::UpdateConditionTime`. `now` is in milliseconds.
pub fn pass_time(b: &mut Body, now: u64) {
    b.delta_time = 0.0;
    if b.time_valid != 0 {
        if now > b.last_time {
            b.delta_time = (now - b.last_time) as f32 / 1000.0;
        }
    } else {
        b.time_valid = 1;
        b.delta_health = 0.0;
        b.delta_power = 0.0;
        b.delta_radiation = 0.0;
        b.delta_circumspection = 0.0;
        b.delta_morale = 0.0;
    }
    b.last_time = now;
}

/// `CEntityCondition::UpdateCondition`. `now` is in seconds.
pub fn update(s: &mut Subject, g: &mut impl Life, now: f32) {
    if *s.health() <= 0.0 {
        return;
    }
    let mut critical = false;

    let left = s.body().delta_health + *s.health();
    if left <= 0.0 {
        critical = true;
        g.losing(loss::CRITICAL_HIT, 0.0);
    } else if s.body().delta_health < 0.0 {
        g.losing(loss::HIT, left);
    }

    // `UpdateHealth`
    let (harmed, change) = (s.can_be_harmed(), s.change());
    let speed = s.body().bleed_speed;
    let blood = bleeding(s.wounds(), speed);
    let b = s.body();
    let blood = blood * b.delta_time * change.bleeding;
    b.bleeding = (!is_zero(blood, EPS_S)).into();
    b.delta_health -= if harmed { blood } else { 0.0 };
    b.delta_health += b.delta_time * (change.health_restore + b.health_restore_boost);
    let (by, min_size) = (change.wound_incarnation * b.delta_time, b.min_wound_size);
    heal(s.wounds(), by, min_size);

    if !critical && s.body().delta_health + *s.health() <= 0.0 {
        critical = true;
        g.losing(loss::CRITICAL_WOUND, 0.0);
    }

    // `UpdateRadiation`
    let (harmed, change) = (s.can_be_harmed(), s.change());
    let b = s.body();
    if b.radiation > 0.0 {
        b.delta_radiation -= change.radiation * b.delta_time;
        b.delta_health -= if harmed { change.radiation_health * b.radiation * b.delta_time } else { 0.0 };
    }

    if !critical && s.body().delta_health + *s.health() <= 0.0 {
        g.losing(loss::CRITICAL_RADIATION, 0.0);
    }

    // `UpdatePsyHealth`, `UpdateEntityMorale`
    let (mut health, change) = (*s.health(), s.change());
    // SAFETY: as in `Subject`
    let max_health = unsafe { (*s.who).max_health };
    let b = s.body();
    b.delta_psy_health += change.psy_health * b.delta_time;
    if b.morale < b.morale_max {
        b.delta_morale += change.morale * b.delta_time;
    }

    if now > b.invulnerable_time {
        if health > b.kill_hit_threshold && health + b.delta_health < 0.0 {
            health = b.last_chance_health;
            b.invulnerable_time = now + b.invulnerable_time_delta;
        } else {
            health += b.delta_health;
        }
    }
    b.power = clamp(b.power + b.delta_power, 0.0, b.power_max);
    b.radiation = clamp(b.radiation + b.delta_radiation, 0.0, b.radiation_max);
    b.morale = clamp(b.morale + b.delta_morale, 0.0, b.morale_max);
    b.psy_health = clamp(b.psy_health + b.delta_psy_health, 0.0, b.psy_health_max);
    b.delta_health = 0.0;
    b.delta_power = 0.0;
    b.delta_radiation = 0.0;
    b.delta_psy_health = 0.0;
    b.delta_circumspection = 0.0;
    b.delta_morale = 0.0;
    *s.health() = clamp(health, MIN_HEALTH, max_health);
}

// ---- blasts ------------------------------------------------------------------------------

/// `TEST_RAYS_PER_OBJECT`
const RAYS: u32 = 5;
/// `exp_dist_extinction_factor`: how many times weaker a blast is at the end of its radius.
const EXTINCTION: f32 = 3.0;

/// Where the rays of a blast start from.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Source {
    /// 0: at the centre of the blast, 1: in a box of `size` around it, 2: in the bounds of an
    /// object.
    pub kind: u32,
    pub size: Vec3,
    pub place: Matrix,
    pub bounds: Box3,
}

impl Source {
    fn point(&self, center: Vec3, r: &mut Random) -> Vec3 {
        match self.kind {
            0 => center,
            1 => Vec3::random_point_in_box(self.size.mul(0.5), r).add(center),
            _ => {
                let (middle, half) = self.bounds.center_half_size();
                // The middle is added after turning. So the engine does.
                self.place.transform_tiny(Vec3::random_point_in_box(half, r)).add(middle)
            }
        }
    }
}

/// A blast and an object nearby.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Blast {
    pub center: Vec3,
    pub radius: f32,
    pub source: Source,
    /// The object.
    pub place: Matrix,
    pub bounds: Box3,
    /// Of its active physics shell, infinite if there is none.
    pub volume: f32,
}

/// What a blast asks of the game.
pub trait World {
    /// `CObjectSpace::RayQuery` against everything but the object, the nearest first. With each hit
    /// comes the `fShootFactor` of the material.
    fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&Found, f32) -> bool);
    fn random(&mut self) -> &mut Random;
}

/// `CExplosive::ExplosionEffect`: which part of the blast the object gets.
pub fn blast_effect(g: &mut impl World, b: &Blast) -> f32 {
    let to_object = b.place.invert();
    if b.bounds.contains(to_object.transform_tiny(b.center)) {
        return 1.0;
    }
    let (middle, half) = b.bounds.center_half_size();
    let mut volume = half.x * half.y * half.z;
    let largest_side = volume / min(min(half.x, half.y), half.z);
    if b.volume < volume {
        volume = b.volume;
    }
    let mut effect = 0.0;
    for _ in 0..RAYS {
        let random = g.random();
        let end = b.place.transform_tiny(Vec3::random_point_in_box(half, random).add(middle));
        let start = b.source.point(b.center, random);
        if b.bounds.contains(to_object.transform_tiny(start)) {
            effect += 1.0;
            continue;
        }
        let way = end.sub(start);
        let range = way.magnitude();
        if is_zero(range, EPS_S) {
            return 1.0;
        }
        let dir = way.mul(1.0 / range);
        let side = volume
            * (dir.dot(b.place.i).abs() / half.x + dir.dot(b.place.j).abs() / half.y + dir.dot(b.place.k).abs() / half.z);
        effect += (side / largest_side).sqrt() * passes(g, start, dir, range, b.radius);
    }
    effect / RAYS as f32
}

/// `CExplosive::TestPassEffect`: what is left of the blast after this way.
fn passes(g: &mut impl World, start: Vec3, dir: Vec3, range: f32, radius: f32) -> f32 {
    let radius2 = radius * radius;
    let by_distance = radius2 / (range * range * (EXTINCTION - 1.0) + radius2);
    // Not `<=`: NaN does without the ray, as in C++.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    if !(range > EPS_L) {
        return by_distance;
    }
    let mut left = 1.0;
    g.ray_query(&RayDefs { start, dir, range, flags: OPT_CULL, target: target::OBJECT | target::STATIC }, &mut |_, armor| {
        left *= 1.0 - armor;
        left > 0.01
    });
    left * by_distance
}

/// The numbers of a `CExplosive`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Charge {
    pub(crate) center: Vec3,
    pub(crate) power: f32,
    pub(crate) impulse: f32,
    /// `m_fUpThrowFactor`
    pub(crate) up: f32,
}

/// The hit a blast sends.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Push {
    pub(crate) dir: Vec3,
    pub(crate) power: f32,
    pub(crate) impulse: f32,
    /// 0 if it is too weak to be sent.
    pub(crate) sent: u32,
}

/// The numbers of `CExplosive::ExplodeWaveProcessObject`
pub fn push(c: &Charge, object: Vec3, effect: f32) -> Push {
    let (impulse, power) = (c.impulse * effect, c.power * effect);
    if !(impulse > 0.001 || f64::from(power) > 0.001) {
        return Push { dir: Vec3::ZERO, power, impulse, sent: 0 };
    }
    let mut dir = object.sub(c.center);
    // Meant to be the square of the new length, but the direction is not of length 1 before. So it
    // can be negative. The length is not sent, so then the real one does as well.
    let meant = c.up * c.up + 1.0 + 2.0 * c.up * dir.y;
    dir.y += c.up;
    let length2 = dir.square_magnitude();
    let dir = if length2 == 0.0 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        dir.mul(1.0 / if meant > 0.0 { meant } else { length2 }.sqrt())
    };
    Push { dir, power, impulse, sent: 1 }
}

/// Where a fragment of an explosive flies.
pub fn fragment(r: &mut Random) -> Vec3 {
    Vec3::random_dir(r).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        assert_eq!((size_of::<Body>(), core::mem::offset_of!(Body, last_time)), (176, 160));
        assert_eq!((size_of::<Wound>(), core::mem::offset_of!(Wound, healed)), (60, 56));
        assert_eq!((size_of::<Blast>(), size_of::<Charge>(), size_of::<Push>()), (212, 24, 24));
    }

    #[test]
    fn small_wounds_heal() {
        let mut wounds = [Box::new(Wound::new(1)), Box::new(Wound::new(2))];
        wounds[0].add(0.25, kind::WOUND);
        wounds[1].add(1.0, kind::FIRE_WOUND);
        assert_eq!(bleeding(&wounds, 2.0), 2.5);
        heal(&mut wounds, 0.5, 1e-5);
        assert_eq!((wounds[0].healed, wounds[1].healed), (1, 0));
        assert_eq!(bleeding(&wounds, 2.0), 1.0);
    }

    #[test]
    fn a_wall_stops_a_blast() {
        struct Wall(f32, Random);
        impl World for Wall {
            fn ray_query(&mut self, ray: &RayDefs, meet: &mut dyn FnMut(&Found, f32) -> bool) {
                assert!(meet(&Found { object: core::ptr::null_mut(), range: ray.range / 2.0, element: 0 }, self.0) || self.0 == 1.0);
            }
            fn random(&mut self) -> &mut Random {
                &mut self.1
            }
        }
        let cube = Box3 { min: Vec3::new(-1.0, -1.0, -1.0), max: Vec3::new(1.0, 1.0, 1.0) };
        let source = Source { kind: 0, size: Vec3::ZERO, place: Matrix::IDENTITY, bounds: cube };
        let place = Matrix::translate(Vec3::new(5.0, 0.0, 0.0));
        let mut b = Blast { center: Vec3::ZERO, radius: 5.0, source, place, bounds: cube, volume: f32::INFINITY };
        assert_eq!(blast_effect(&mut Wall(1.0, Random::default()), &b), 0.0);
        let (open, thin) = (blast_effect(&mut Wall(0.0, Random::default()), &b), blast_effect(&mut Wall(0.5, Random::default()), &b));
        assert!(open > 0.2 && open < 1.0 && (thin - open / 2.0).abs() < 1e-6, "{open} {thin}");
        b.center.x = 4.5;
        assert_eq!(blast_effect(&mut Wall(1.0, Random::default()), &b), 1.0);
    }
}
