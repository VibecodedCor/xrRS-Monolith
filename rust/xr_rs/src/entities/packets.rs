//! What spawn packets, saves and updates hold of an object, read and written where its fields are.
//!
//! A class reads its bases first and then its own part. `STATE_*` is for spawn packets and saves, `UPDATE_*` for what changes while
//! an object is in the world. A packet of an older layout leaves the fields alone that it does not know.
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use super::brain::Brain;
use super::fields::*;
use super::kinds::Kind;
use crate::configs::SharedStr;
use crate::core_code::stream::Reader;
use crate::math::Vec3;
use crate::net_packet::{unpack8, NetPacket, PacketError, EPS_S, NET_PACKET_SIZE_LIMIT};
use crate::server_entity::{
    err_code, Result, SpawnError, CLSID_OBJECT_W_BINOCULAR, CLSID_SPECTATOR, M_SPAWN, M_SPAWN_OBJECT_ASPLAYER, M_SPAWN_OBJECT_LOCAL, M_SPAWN_VERSION,
    SPAWN_VERSION,
};
use crate::solids::rules::bounds;
use core::ffi::c_char;
use core::ptr;

// Messages to an object: `GE_FREEZE_OBJECT`, `GE_WPN_STATE_CHANGE`
const FREEZE_OBJECT: u16 = 51;
const WEAPON_STATE_CHANGE: u16 = 19;

/// The text at the place where the packet is read, which goes on behind it. It ends with a zero.
fn next_text(p: &mut NetPacket) -> Result<*const c_char> {
    let at = p.r_pos as usize;
    p.skip_string_z()?;
    Ok(p.data[at..].as_ptr().cast())
}

fn read_text(p: &mut NetPacket, to: &mut SharedStr) -> Result<()> {
    set_text(to, next_text(p)?);
    Ok(())
}

/// What came of it, or the end of the game with the reason
pub(crate) fn done<T>(result: Result<T>, of: &[u8]) -> Option<T> {
    let why: &[u8] = match result {
        Ok(it) => return Some(it),
        Err(SpawnError::Packet(PacketError::WriteOverflow)) => b"NET_Packet overflow: an object exceeds the 16 KB of a packet",
        Err(SpawnError::Packet(_)) => b"The packet of an object ends too early",
        Err(SpawnError::NotSpawn) => b"The packet of an object is not a spawn packet (M_SPAWN)",
        Err(SpawnError::NameTooLong) => b"The packet of an object has a name that is too long",
        Err(SpawnError::NotSaved) => b"An object is not successfully saved, get your backup :(",
        Err(SpawnError::BadData) => b"The packet of an object makes no sense",
    };
    crate::configs::stop(&[why, b" ", of].concat());
    None
}

// ---- what all objects have ----

impl AbstractFields {
    /// The first part of `Spawn_Read`, up to the object's state. None for a packet of version 0, which ends there, else the size of the state.
    pub(super) fn spawn_read(&mut self, p: &mut NetPacket) -> Result<Option<u16>> {
        if p.r_begin().0 != M_SPAWN {
            return Err(SpawnError::NotSpawn);
        }
        read_text(p, &mut self.name)?;
        let at = (p.r_pos as usize).min(NET_PACKET_SIZE_LIMIT);
        let own_name = &p.data[at..(at + 256).min(NET_PACKET_SIZE_LIMIT)];
        if own_name.len() == 256 && !own_name.contains(&0) {
            return Err(SpawnError::NameTooLong);
        }
        set_own_text(&mut self.name_replace, next_text(p)?);
        p.r_u8()?; // the number of the game
        self.rp = p.r_u8()?;
        self.position = p.r_vec3()?.into();
        self.angle = p.r_vec3()?.into();
        for to in [&mut self.respawn_time, &mut self.id, &mut self.id_parent, &mut self.id_phantom, &mut self.flags] {
            *to = p.r_u16()?;
        }
        if self.flags & M_SPAWN_VERSION != 0 {
            self.version = p.r_u16()?;
        }
        self.game_type = if self.version > 120 { p.r_u16()? } else { 0xffff };
        if self.version == 0 {
            p.r_pos = p.r_pos.wrapping_sub(2);
            return Ok(None);
        }
        if self.version > 69 {
            self.script_version = p.r_u16()?;
        }
        if self.version > 70 {
            self.load(p)?;
        } else {
            self.client_data.resize(0);
        }
        if self.version > 79 {
            self.spawn_id = p.r_u16()?;
        }
        if self.version < 112 {
            if self.version > 82 {
                p.r_float()?; // how likely it is
            }
            if self.version > 83 {
                p.r_u32()?; // its flags
                p.skip_string_z()?; // what decides about it
                p.r_u32()?; // how many at most
                p.r_u32()?; // how many
                p.r_u64()?; // the last time
            }
            if self.version > 84 {
                p.r_u64()?; // the shortest time between two
                p.r_u64()?; // the longest
            }
        }
        let size = p.r_u16()?;
        self.is_saved(size)?;
        Ok(Some(size))
    }

    /// Only the class for watching may have no state.
    fn is_saved(&self, size: u16) -> Result<()> {
        if self.class_id == CLSID_SPECTATOR || size > 2 {
            Ok(())
        } else {
            Err(SpawnError::NotSaved)
        }
    }

    /// The first part of `Spawn_Write`. Returns where the size of the state goes.
    pub(super) fn spawn_write(&mut self, p: &mut NetPacket, is_local: bool, script_version: u16) -> Result<u32> {
        p.w_begin(M_SPAWN)?;
        p.w_string_z(self.name.text())?;
        // SAFETY: the object's own text, or null
        p.w_string_z(if self.name_replace.is_null() { b"" } else { unsafe { core::ffi::CStr::from_ptr(self.name_replace) }.to_bytes() })?;
        p.w_u8(0)?;
        p.w_u8(self.rp)?;
        p.w_vec3(self.position.into())?;
        p.w_vec3(self.angle.into())?;
        for from in [self.respawn_time, self.id, self.id_parent, self.id_phantom] {
            p.w_u16(from)?;
        }
        self.flags |= M_SPAWN_VERSION;
        p.w_u16(if is_local { self.flags | M_SPAWN_OBJECT_LOCAL } else { self.flags & !(M_SPAWN_OBJECT_LOCAL | M_SPAWN_OBJECT_ASPLAYER) })?;
        p.w_u16(SPAWN_VERSION)?;
        p.w_u16(self.game_type)?;
        p.w_u16(script_version)?;
        let data = self.client_data.all();
        let size = data.len() as u16; // what is longer is cut
        p.w_u16(size)?;
        p.w(&data[..size as usize])?;
        p.w_u16(self.spawn_id)?;
        let place = p.w_tell();
        p.w_u16(0)?;
        Ok(place)
    }

    pub(super) fn spawn_write_end(&self, p: &mut NetPacket, place: u32) -> Result<()> {
        let size = p.w_tell().wrapping_sub(place) as u16;
        self.is_saved(size)?;
        Ok(p.w_seek(place, &size.to_le_bytes())?)
    }

    fn load(&mut self, p: &mut NetPacket) -> Result<()> {
        let size = if self.version > 93 { p.r_u16()? } else { p.r_u8()?.into() };
        let at = p.r_pos as usize;
        let data = p.data.get(at..at + size as usize).ok_or(PacketError::OutOfBuffer)?;
        self.client_data.set(data);
        p.r_advance(size.into());
        Ok(())
    }
}

// ---- parts of a state ----

fn object_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    let (all, object) = (e.of::<AbstractFields>(), e.of::<ALifeObjectFields>());
    let v = all.version;
    if v >= 1 {
        if v <= 24 {
            p.r_u8()?;
        } else if v < 83 {
            p.r_float()?; // how likely it is
        }
        if v < 83 {
            p.r_u32()?;
        }
        if v < 4 {
            p.r_u16()?;
        }
        object.graph_id = p.r_u16()?;
        object.distance = p.r_float()?;
    }
    if v >= 4 {
        object.direct_control = p.r_u32()? != 0;
    }
    if v >= 8 {
        object.node_id = p.r_u32()?;
    }
    if v > 22 && v <= 79 {
        all.spawn_id = p.r_u16()?;
    }
    if v > 23 && v < 84 {
        p.skip_string_z()?; // what decides about it
    }
    if v > 49 {
        object.flags = p.r_u32()?;
    }
    if v > 57 {
        drop_ini(&mut all.ini_file);
        read_text(p, &mut all.ini_string)?;
    }
    if v > 61 {
        object.story_id = p.r_u32()?;
    }
    if v > 111 {
        object.spawn_story_id = p.r_u32()?;
    }
    Ok(())
}

fn object_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    let object = e.of::<ALifeObjectFields>();
    p.w_u16(object.graph_id)?;
    p.w_float(object.distance)?;
    p.w_u32(object.direct_control.into())?;
    p.w_u32(object.node_id)?;
    p.w_u32(object.flags)?;
    p.w_string_z(e.of::<AbstractFields>().ini_string.text())?;
    p.w_u32(object.story_id)?;
    p.w_u32(object.spawn_story_id)?;
    Ok(())
}

impl VisualFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        read_text(p, &mut self.visual_name)?;
        if version > 103 {
            self.flags = p.r_u8()?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_string_z(self.visual_name.text())?;
        Ok(p.w_u8(self.flags)?)
    }
}

// ---- volumes and zones ----

fn shape_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    let count = p.r_u8()?;
    for shape in e.of::<ShapeFields>().shapes.resize(count.into()) {
        shape.kind = p.r_u8()?;
        match shape.kind {
            0 => shape.data[0] = p.r_vec4()?,
            1 => shape.data = p.r_matrix()?,
            _ => {}
        }
    }
    Ok(())
}

/// The count is one byte, so it is wrong if there are more than 255, but all are written.
fn shape_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    let shapes = e.of::<ShapeFields>().shapes.all();
    p.w_u8(shapes.len() as u8)?;
    for shape in shapes {
        p.w_u8(shape.kind)?;
        match shape.kind {
            0 => p.w_vec4(shape.data[0])?,
            1 => {
                for [x, y, z, _] in shape.data {
                    p.w_vec3([x, y, z])?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn restrictor_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    object_read(e, p)?;
    shape_read(e, p)?;
    if e.of::<AbstractFields>().version > 74 {
        e.of::<ALifeSpaceRestrictorFields>().restrictor_type = p.r_u8()?;
    }
    Ok(())
}

fn restrictor_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    object_write(e, p)?;
    shape_write(e, p)?;
    Ok(p.w_u8(e.of::<ALifeSpaceRestrictorFields>().restrictor_type)?)
}

impl ALifeLevelChangerFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        if version < 34 {
            p.r_u32()?;
            p.r_u32()?;
        } else {
            self.next_graph_id = p.r_u16()?;
            self.next_node_id = p.r_u32()?;
            self.next_position = p.r_vec3()?.into();
            self.angles = if version <= 53 { [0.0, p.r_float()?, 0.0] } else { p.r_vec3()? }.into();
        }
        read_text(p, &mut self.level_name)?;
        read_text(p, &mut self.point_name)?;
        if version > 116 {
            self.silent_mode = (p.r_u8()? != 0).into();
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_u16(self.next_graph_id)?;
        p.w_u32(self.next_node_id)?;
        p.w_vec3(self.next_position.into())?;
        p.w_vec3(self.angles.into())?;
        p.w_string_z(self.level_name.text())?;
        p.w_string_z(self.point_name.text())?;
        Ok(p.w_u8((self.silent_mode != 0).into())?)
    }
}

impl SmartCoverFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        read_text(p, &mut self.description)?;
        self.hold_position_time = p.r_float()?;
        if version >= 120 {
            self.enter_min_enemy_distance = p.r_float()?;
            self.exit_min_enemy_distance = p.r_float()?;
        }
        if version >= 122 {
            self.is_combat_cover = p.r_u8()?.into();
        }
        if version >= 128 {
            self.can_fire = p.r_u8()?.into();
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_string_z(self.description.text())?;
        p.w_float(self.hold_position_time)?;
        p.w_float(self.enter_min_enemy_distance)?;
        p.w_float(self.exit_min_enemy_distance)?;
        p.w_u8(self.is_combat_cover as u8)?;
        Ok(p.w_u8(self.can_fire as u8)?)
    }
}

impl ALifeCustomZoneFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        p.r_float()?; // was how strong it is at most
        if version < 113 {
            p.r_float()?;
            p.r_u32()?;
        }
        if version > 66 && version < 118 {
            p.r_u32()?;
        }
        if version > 102 {
            self.owner_id = p.r_u32()?;
        }
        if version > 105 {
            self.enabled_time = p.r_u32()?;
            self.disabled_time = p.r_u32()?;
        }
        if version > 106 {
            self.start_time_shift = p.r_u32()?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_float(0.0)?;
        p.w_u32(self.owner_id)?;
        p.w_u32(self.enabled_time)?;
        p.w_u32(self.disabled_time)?;
        Ok(p.w_u32(self.start_time_shift)?)
    }
}

impl ALifeAnomalousZoneFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        if version > 21 {
            self.offline_interactive_radius = p.r_float()?;
            if version < 113 {
                p.r_float()?;
                // the artefacts that it could give birth to
                for _ in 0..p.r_u16()? {
                    p.skip_string_z()?;
                    p.r_u32()?; // how likely
                }
            }
        }
        if version > 25 {
            self.artefact_spawn_count = p.r_u16()?;
            self.artefact_position_offset = p.r_u32()?;
        }
        if version > 27 && version < 67 {
            p.r_u32()?;
        }
        if version > 38 && version < 113 {
            p.r_float()?;
        }
        if version > 78 && version < 113 {
            p.r_vec3()?;
        }
        if version == 102 {
            p.r_u32()?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_float(self.offline_interactive_radius)?;
        p.w_u16(self.artefact_spawn_count)?;
        Ok(p.w_u32(self.artefact_position_offset)?)
    }
}

// ---- items ----

const BODY_ENABLED: u8 = 1 << 0;
const BODY_ANGULAR_NULL: u8 = 1 << 1;
const BODY_LINEAR_NULL: u8 = 1 << 2;

/// A body in an update: how many of it there are, how it lies and moves
struct Body<'a> {
    count: &'a mut u8,
    state: &'a mut NetState,
    prev_freezed: &'a mut bool,
    freezed: &'a mut bool,
    freeze_time: &'a mut u32,
}

impl Body<'_> {
    /// False: there is none.
    fn read(self, p: &mut NetPacket, now: u32) -> Result<bool> {
        *self.count = p.r_u8()?;
        if *self.count == 0 {
            return Ok(false);
        }
        let mask = *self.count >> 5;
        *self.count &= 0x1f;
        let state = self.state;
        state.force = p.r_vec3()?.into();
        state.torque = p.r_vec3()?.into();
        state.position = p.r_vec3()?.into();
        for to in &mut state.quaternion {
            *to = p.r_float()?;
        }
        state.enabled = (mask & BODY_ENABLED != 0).into();
        for (still, to) in [(BODY_ANGULAR_NULL, &mut state.angular_vel), (BODY_LINEAR_NULL, &mut state.linear_vel)] {
            *to = if mask & still == 0 { p.r_vec3()? } else { [0.0; 3] }.into();
        }
        *self.prev_freezed = *self.freezed;
        // Spawn and update in one packet end here.
        let freezed = !p.r_eof() && p.r_u8()? == 0;
        if freezed && !*self.freezed {
            *self.freeze_time = now;
        }
        *self.freezed = freezed;
        Ok(true)
    }

    fn write(self, p: &mut NetPacket) -> Result<()> {
        if *self.count == 0 {
            return Ok(p.w_u8(0)?);
        }
        let state = self.state;
        let is_null = |v: Vec3| v.dot(v).abs() < EPS_S;
        let (turns, moves) = (!is_null(state.angular_vel), !is_null(state.linear_vel));
        let mask =
            if state.enabled != 0 { BODY_ENABLED } else { 0 } | if turns { 0 } else { BODY_ANGULAR_NULL } | if moves { 0 } else { BODY_LINEAR_NULL };
        p.w_u8((*self.count & 0x1f) | mask << 5)?;
        p.w_vec3(state.force.into())?;
        p.w_vec3(state.torque.into())?;
        p.w_vec3(state.position.into())?;
        for from in state.quaternion {
            p.w_float(from)?;
        }
        if turns {
            p.w_vec3(state.angular_vel.into())?;
        }
        if moves {
            p.w_vec3(state.linear_vel.into())?;
        }
        Ok(p.w_u8(1)?) // not frozen
    }
}

impl ALifeInventoryItemFields {
    fn body(&mut self) -> Body<'_> {
        Body {
            count: &mut self.num_items,
            state: &mut self.state,
            prev_freezed: &mut self.prev_freezed,
            freezed: &mut self.freezed,
            freeze_time: &mut self.freeze_time,
        }
    }
}

fn inventory_item_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    let (all, item) = (e.of::<AbstractFields>(), e.of::<ALifeInventoryItemFields>());
    if all.version > 52 {
        item.condition = p.r_float()?;
    }
    if all.version > 123 {
        let count = p.r_u32()? as usize;
        if count > NET_PACKET_SIZE_LIMIT {
            return Err(PacketError::OutOfBuffer.into());
        }
        for upgrade in item.upgrades.resize(count) {
            read_text(p, upgrade)?;
        }
    }
    item.state.position = all.position;
    Ok(())
}

fn inventory_item_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    let item = e.of::<ALifeInventoryItemFields>();
    p.w_float(item.condition)?;
    p.w_u32(item.upgrades.all().len() as u32)?;
    for upgrade in item.upgrades.all() {
        p.w_string_z(upgrade.text())?;
    }
    item.state.position = e.of::<AbstractFields>().position;
    Ok(())
}

fn inventory_item_update_read(e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    let item = e.of::<ALifeInventoryItemFields>();
    if item.body().read(p, now)? {
        e.of::<AbstractFields>().position = item.state.position;
    }
    Ok(())
}

fn item_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    state_read(Kind::ALifeDynamicObjectVisual, e, p)?;
    let all = e.of::<AbstractFields>();
    if all.class_id == CLSID_OBJECT_W_BINOCULAR && all.version < 37 {
        p.r_u16()?;
        p.r_u16()?;
        p.r_u8()?;
    }
    inventory_item_read(e, p)
}

fn item_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    state_write(Kind::ALifeDynamicObjectVisual, e, p)?;
    inventory_item_write(e, p)
}

fn item_update_read(e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    inventory_item_update_read(e, p, now)?;
    e.of::<ALifeItemFields>().physics_disabled = false;
    Ok(())
}

fn item_update_write(e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    let item = e.of::<ALifeInventoryItemFields>();
    item.body().write(p)?;
    item.last_update_time = now;
    Ok(())
}

fn condition_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    Ok(e.of::<ALifeInventoryItemFields>().condition = p.r_float_q8(0.0, 1.0)?)
}

fn condition_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    Ok(p.w_float_q8(e.of::<ALifeInventoryItemFields>().condition, 0.0, 1.0)?)
}

fn weapon_update_read(class: Kind, e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    if class == Kind::ALifeItemWeaponMagazinedWGL {
        e.of::<ALifeItemWeaponMagazinedWGLFields>().grenade_mode = p.r_u8()? != 0;
        // in front of all
    }
    item_update_read(e, p, now)?;
    condition_read(e, p)?;
    let weapon = e.of::<ALifeItemWeaponFields>();
    weapon.flags = p.r_u8()?;
    weapon.ammo_elapsed = p.r_u16()?;
    weapon.addon_flags = p.r_u8()?;
    weapon.ammo_type = p.r_u8()?;
    weapon.state = p.r_u8()?;
    weapon.zoom = p.r_u8()?;
    if class != Kind::ALifeItemWeapon {
        e.of::<ALifeItemWeaponMagazinedFields>().fire_mode = p.r_u8()?;
    }
    if class.is(Kind::ALifeItemWeaponShotGun) {
        let count = p.r_u8()?;
        p.r(e.of::<ALifeItemWeaponShotGunFields>().ammo_ids.resize(count.into()))?;
    }
    Ok(())
}

fn weapon_update_write(class: Kind, e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    if class == Kind::ALifeItemWeaponMagazinedWGL {
        p.w_u8(e.of::<ALifeItemWeaponMagazinedWGLFields>().grenade_mode.into())?;
    }
    item_update_write(e, p, now)?;
    condition_write(e, p)?;
    let weapon = e.of::<ALifeItemWeaponFields>();
    p.w_u8(weapon.flags)?;
    p.w_u16(weapon.ammo_elapsed)?;
    p.w_u8(weapon.addon_flags)?;
    p.w_u8(weapon.ammo_type)?;
    p.w_u8(weapon.state)?;
    p.w_u8(weapon.zoom)?;
    if class != Kind::ALifeItemWeapon {
        p.w_u8(e.of::<ALifeItemWeaponMagazinedFields>().fire_mode)?;
    }
    if class.is(Kind::ALifeItemWeaponShotGun) {
        let ids = e.of::<ALifeItemWeaponShotGunFields>().ammo_ids.all();
        p.w_u8(ids.len() as u8)?;
        p.w(ids)?;
    }
    Ok(())
}

// ---- bodies that physics moves ----

/// `flSavedData`: the state says how the bones lie
const SKELETON_SAVED: u8 = 1 << 2;

/// `clamp` of vector.h: what is no number passes.
fn clamp(v: f32, low: f32, high: f32) -> f32 {
    if v < low {
        low
    } else if v > high {
        high
    } else {
        v
    }
}

/// A place in a box and a turn, a byte for each number: what is saved of a bone
impl NetState {
    fn read_small([min, max]: [[f32; 3]; 2], mut byte: impl FnMut() -> Result<u8>) -> Result<Self> {
        let (mut position, mut turn) = ([0.0; 3], [0.0; 4]);
        for (to, (min, max)) in position.iter_mut().zip(min.into_iter().zip(max)) {
            *to = clamp(unpack8(byte()?, min, max), min, max);
        }
        for to in &mut turn {
            *to = clamp(unpack8(byte()?, -1.0, 1.0), -1.0, 1.0);
        }
        let still = Vec3::from([0.0; 3]);
        Ok(Self {
            linear_vel: still,
            angular_vel: still,
            force: still,
            torque: still,
            position: position.into(),
            previous_position: position.into(),
            quaternion: turn,
            previous_quaternion: turn,
            enabled: (byte()? != 0).into(),
        })
    }

    fn write_small(&self, [min, max]: [[f32; 3]; 2], p: &mut NetPacket) -> Result<()> {
        for (from, (min, max)) in <[f32; 3]>::from(self.position).into_iter().zip(min.into_iter().zip(max)) {
            p.w_float_q8(from, min, max)?;
        }
        for from in self.quaternion {
            p.w_float_q8(from, -1.0, 1.0)?;
        }
        Ok(p.w_u8(self.enabled)?)
    }
}

fn bones_write(mask: u64, root: u16, [min, max]: [[f32; 3]; 2], bones: &[NetState], p: &mut NetPacket) -> Result<()> {
    p.w_u64(mask)?;
    p.w_u16(root)?;
    p.w_vec3(min)?;
    p.w_vec3(max)?;
    p.w_u16(bones.len() as u16)?;
    bones.iter().try_for_each(|bone| bone.write_small([min, max], p))
}

/// What `bones_write` has written behind the root, into the first of `bones`. Tells how many there are. None: it ends too early, or a body
/// does not have so many parts.
fn bones_read(from: &mut Reader, most: usize) -> Option<Vec<NetState>> {
    let bounds = [from.r_floats().ok()?, from.r_floats().ok()?];
    let count = usize::from(from.r_u16().ok()?);
    if count > most {
        return None;
    }
    (0..count).map(|_| NetState::read_small(bounds, || from.r_u8().map_err(|_| SpawnError::BadData)).ok()).collect()
}

impl Bones {
    fn read(&mut self, p: &mut NetPacket) -> Result<()> {
        self.mask = p.r_u64()?;
        self.root = p.r_u16()?;
        let bounds = [p.r_vec3()?, p.r_vec3()?];
        [self.min, self.max] = bounds.map(Vec3::from);
        for bone in self.bones.resize(p.r_u16()?.into()) {
            *bone = NetState::read_small(bounds, || Ok(p.r_u8()?))?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        bones_write(self.mask, self.root, [self.min.into(), self.max.into()], self.bones.all(), p)
    }
}

/// These save with the bones where they are.
fn has_saved_place(e: Entity) -> bool {
    e.is(Kind::ALifeObjectProjector) || e.is(Kind::ALifeCar) || e.is(Kind::ALifeStationaryMgun)
}

/// `data_load`: what is saved of a body once it was in the level
fn saved_body_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    let skeleton = e.of::<PHSkeletonFields>();
    skeleton.bones.read(p)?;
    skeleton.flags |= SKELETON_SAVED;
    if has_saved_place(e) {
        let all = e.of::<AbstractFields>();
        all.position = p.r_vec3()?.into();
        all.angle = p.r_vec3()?.into();
    }
    if e.is(Kind::ALifeCar) {
        let car = e.of::<ALifeCarFields>();
        for door in car.doors.resize(p.r_u16()?.into()) {
            door.open_state = p.r_u8()?;
            door.health = p.r_float()?;
        }
        for wheel in car.wheels.resize(p.r_u16()?.into()) {
            wheel.health = p.r_float()?;
        }
        car.health = p.r_float()?;
    }
    Ok(())
}

/// `data_save`
fn saved_body_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    e.of::<PHSkeletonFields>().bones.write(p)?;
    if has_saved_place(e) {
        let all = e.of::<AbstractFields>();
        p.w_vec3(all.position.into())?;
        p.w_vec3(all.angle.into())?;
    }
    if e.is(Kind::ALifeCar) {
        let car = e.of::<ALifeCarFields>();
        p.w_u16(car.doors.all().len() as u16)?;
        for door in car.doors.all() {
            p.w_u8(door.open_state)?;
            p.w_float(door.health)?;
        }
        p.w_u16(car.wheels.all().len() as u16)?;
        for wheel in car.wheels.all() {
            p.w_float(wheel.health)?;
        }
        p.w_float(car.health)?;
    }
    Ok(())
}

fn skeleton_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    let skeleton = e.of::<PHSkeletonFields>();
    read_text(p, &mut e.of::<VisualFields>().startup_animation)?;
    skeleton.flags = p.r_u8()?;
    skeleton.source_id = p.r_u16()?;
    if skeleton.flags & SKELETON_SAVED != 0 {
        saved_body_read(e, p)?;
    }
    Ok(())
}

fn skeleton_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    let skeleton = e.of::<PHSkeletonFields>();
    p.w_string_z(e.of::<VisualFields>().startup_animation.text())?;
    p.w_u8(skeleton.flags)?;
    p.w_u16(skeleton.source_id)?;
    if skeleton.flags & SKELETON_SAVED != 0 {
        saved_body_write(e, p)?;
    }
    Ok(())
}

/// `load`: what the object in the level wanted to have saved
pub(crate) fn load(e: Entity, p: &mut NetPacket) -> Result<()> {
    e.of::<AbstractFields>().load(p)?;
    if e.is(Kind::PHSkeleton) {
        let skeleton = e.of::<PHSkeletonFields>();
        skeleton.flags = p.r_u8()?;
        saved_body_read(e, p)?;
        skeleton.source_id = 0xffff;
    }
    if e.is(Kind::ALifeCreatureActor) {
        e.of::<ALifeCreatureActorFields>().holder_id = p.r_u16()?;
    }
    Ok(())
}

// ---- objects of the level ----

impl ALifeObjectPhysicFields {
    fn body(&mut self) -> Body<'_> {
        Body {
            count: &mut self.num_items,
            state: &mut self.state,
            prev_freezed: &mut self.prev_freezed,
            freezed: &mut self.freezed,
            freeze_time: &mut self.freeze_time,
        }
    }
}

fn physic_read(e: Entity, p: &mut NetPacket, version: u16) -> Result<()> {
    let visual = e.of::<VisualFields>();
    if version >= 16 {
        state_read(Kind::ALifeDynamicObjectVisual, e, p)?;
    } else if version >= 14 {
        object_read(e, p)?;
    }
    if (14..32).contains(&version) {
        visual.read(p, version)?;
    }
    if version >= 64 {
        skeleton_read(e, p)?;
    }
    let physic = e.of::<ALifeObjectPhysicFields>();
    physic.joint_type = p.r_u32()?;
    physic.mass = p.r_float()?;
    if version > 9 {
        read_text(p, &mut physic.fixed_bones)?;
    }
    if version > 28 && version < 65 {
        read_text(p, &mut visual.startup_animation)?;
    }
    if version < 64 {
        let skeleton = e.of::<PHSkeletonFields>();
        if version > 39 {
            skeleton.flags = p.r_u8()?;
        }
        if version > 56 {
            skeleton.source_id = p.r_u16()?;
        }
        if version > 60 && skeleton.flags & SKELETON_SAVED != 0 {
            saved_body_read(e, p)?;
        }
    }
    Ok(())
}

impl ALifeObjectHangingLampFields {
    fn read(&mut self, p: &mut NetPacket, version: u16, startup_animation: &mut SharedStr) -> Result<()> {
        self.color = p.r_u32()?;
        if version < 49 {
            read_text(p, &mut self.color_animator)?;
            p.skip_string_z()?;
            p.skip_string_z()?;
            self.range = p.r_float()?;
            p.r_angle8()?;
            if version > 10 {
                self.brightness = p.r_float()?;
            }
            if version > 11 {
                self.flags = p.r_u16()?;
            }
            if version > 12 {
                p.r_float()?;
            }
            if version > 17 {
                read_text(p, startup_animation)?;
            }
            if version > 42 {
                p.skip_string_z()?;
                p.r_float()?;
            }
            if version > 43 {
                read_text(p, &mut self.fixed_bones)?;
            }
            if version > 44 {
                self.health = p.r_float()?;
            }
        } else {
            self.brightness = p.r_float()?;
            read_text(p, &mut self.color_animator)?;
            self.range = p.r_float()?;
            self.flags = p.r_u16()?;
            read_text(p, startup_animation)?;
            read_text(p, &mut self.fixed_bones)?;
            self.health = p.r_float()?;
        }
        if version > 55 {
            self.virtual_size = p.r_float()?;
            self.ambient_radius = p.r_float()?;
            self.ambient_power = p.r_float()?;
            read_text(p, &mut self.ambient_texture)?;
            read_text(p, &mut self.light_texture)?;
            read_text(p, &mut self.light_main_bone)?;
            self.spot_cone_angle = p.r_float()?;
            read_text(p, &mut self.glow_texture)?;
            self.glow_radius = p.r_float()?;
        }
        if version > 96 {
            read_text(p, &mut self.light_ambient_bone)?;
        } else {
            set_text(&mut self.light_ambient_bone, self.light_main_bone.c_text());
        }
        if version > 118 {
            self.volumetric_quality = p.r_float()?;
            self.volumetric_intensity = p.r_float()?;
            self.volumetric_distance = p.r_float()?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket, startup_animation: &SharedStr) -> Result<()> {
        p.w_u32(self.color)?;
        p.w_float(self.brightness)?;
        p.w_string_z(self.color_animator.text())?;
        p.w_float(self.range)?;
        p.w_u16(self.flags)?;
        p.w_string_z(startup_animation.text())?;
        p.w_string_z(self.fixed_bones.text())?;
        p.w_float(self.health)?;
        p.w_float(self.virtual_size)?;
        p.w_float(self.ambient_radius)?;
        p.w_float(self.ambient_power)?;
        p.w_string_z(self.ambient_texture.text())?;
        p.w_string_z(self.light_texture.text())?;
        p.w_string_z(self.light_main_bone.text())?;
        p.w_float(self.spot_cone_angle)?;
        p.w_string_z(self.glow_texture.text())?;
        p.w_float(self.glow_radius)?;
        p.w_string_z(self.light_ambient_bone.text())?;
        p.w_float(self.volumetric_quality)?;
        p.w_float(self.volumetric_intensity)?;
        Ok(p.w_float(self.volumetric_distance)?)
    }
}

impl ALifeCarFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        if version > 52 && version < 55 {
            p.r_float()?;
        }
        if version > 92 {
            self.health = p.r_float()?;
        }
        if self.health > 1.0 {
            self.health /= 100.0;
        }
        Ok(())
    }
}

impl ALifeStationaryMgunFields {
    fn read(&mut self, p: &mut NetPacket) -> Result<()> {
        self.ammo_type = p.r_u8()?;
        self.ammo_elapsed = p.r_u16()?;
        for barrel in self.barrels.resize(p.r_u16()?.into()) {
            barrel.elapsed = p.r_u16()?;
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_u8(self.ammo_type)?;
        p.w_u16(self.ammo_elapsed)?;
        let count = self.barrels.all().len() as u16; // what is longer is cut
        p.w_u16(count)?;
        for barrel in &self.barrels.all()[..count.into()] {
            p.w_u16(barrel.elapsed)?;
        }
        Ok(())
    }
}

// ---- who is alive ----

/// A list of objects, by their number
fn ids_read(p: &mut NetPacket, ids: &mut List<u16>) -> Result<()> {
    let count = p.r_u32()? as usize;
    if count > NET_PACKET_SIZE_LIMIT / size_of::<u16>() {
        return Err(PacketError::OutOfBuffer.into());
    }
    for id in ids.resize(count) {
        *id = p.r_u16()?;
    }
    Ok(())
}

fn ids_skip(p: &mut NetPacket) -> Result<()> {
    for _ in 0..p.r_u32()? {
        p.r_u16()?;
    }
    Ok(())
}

fn ids_write(p: &mut NetPacket, ids: &List<u16>) -> Result<()> {
    p.w_u32(ids.all().len() as u32)?;
    for &id in ids.all() {
        p.w_u16(id)?;
    }
    Ok(())
}

fn floats_read<const N: usize>(p: &mut NetPacket, to: [&mut f32; N]) -> Result<()> {
    for to in to {
        *to = p.r_float()?;
    }
    Ok(())
}

fn floats_write<const N: usize>(p: &mut NetPacket, from: [f32; N]) -> Result<()> {
    for from in from {
        p.w_float(from)?;
    }
    Ok(())
}

impl ALifeTraderAbstractFields {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        if version > 19 {
            if version < 108 && p.r_u32()? != 0 {
                return Err(SpawnError::BadData); // was the number of events
            }
            if version < 36 {
                ids_skip(p)?;
            }
            if version > 62 {
                self.money = p.r_u32()?;
            }
            if version > 75 && version < 98 {
                match p.r_s32()? {
                    -1 => set_text(&mut self.specific_character, ptr::null()),
                    number => self.set_old_character(number),
                }
            } else if version >= 98 {
                read_text(p, &mut self.specific_character)?;
            }
            if version > 77 {
                self.flags = p.r_u32()?;
            }
            if version > 81 && version < 96 {
                self.set_old_profile(p.r_s32()?);
            } else if version > 95 {
                read_text(p, &mut self.character_profile)?;
            }
            if version > 85 {
                self.community_index = p.r_s32()?;
            }
            if version > 86 {
                self.rank = p.r_s32()?;
                self.reputation = p.r_s32()?;
            }
            if version > 104 {
                self.set_name(next_text(p)?);
            }
        }
        if version > 124 {
            self.deadbody_can_take = p.r_u8()? == 1;
            self.deadbody_closed = p.r_u8()? == 1;
        }
        if version > 104 {
            self.translate_name();
        }
        Ok(())
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_u32(self.money)?;
        p.w_string_z(self.specific_character.text())?;
        p.w_u32(self.flags)?;
        p.w_string_z(self.character_profile.text())?;
        p.w_s32(self.community_index)?;
        p.w_s32(self.rank)?;
        p.w_s32(self.reputation)?;
        p.w_string_z(self.own_name.text())?;
        p.w_u8(self.deadbody_can_take.into())?;
        Ok(p.w_u8(self.deadbody_closed.into())?)
    }
}

/// What old versions had of a trader's orders and stock
fn old_orders_skip(p: &mut NetPacket, version: u16) -> Result<()> {
    if version > 35 && version < 118 {
        p.r_u32()?;
    }
    if version > 29 && version < 118 {
        // A number below 0 is an empty list.
        for _ in 0..p.r_s32()? {
            p.skip_string_z()?;
            p.r_u32()?;
            for _ in 0..p.r_s32()? {
                p.skip_string_z()?;
                p.r_u32()?;
                p.r_u32()?;
            }
        }
    }
    if version > 30 && version < 118 {
        for _ in 0..p.r_u32()? {
            p.skip_string_z()?;
            p.r_u32()?;
            p.r_float()?;
            p.r_float()?;
        }
    }
    Ok(())
}

fn creature_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    state_read(Kind::ALifeDynamicObjectVisual, e, p)?;
    let (all, creature) = (e.of::<AbstractFields>(), e.of::<ALifeCreatureAbstractFields>());
    let version = all.version;
    creature.read_start(p, version)?;
    if version < 115 {
        creature.health /= 100.0; // even if the packet has none
    }
    if version < 32 {
        e.of::<VisualFields>().read(p, version)?;
    }
    creature.model_yaw = creature.torso[0];
    if version > 87 {
        ids_read(p, &mut creature.out_restrictions)?;
        ids_read(p, &mut creature.in_restrictions)?;
    }
    if version > 94 {
        creature.killer_id = p.r_u16()?;
    }
    let [pitch, yaw, _]: [f32; 3] = all.angle.into();
    creature.torso[0] = yaw;
    creature.torso[1] = pitch;
    if version > 115 {
        creature.game_death_time = p.r_u64()?;
    }
    Ok(())
}

fn creature_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    state_write(Kind::ALifeDynamicObjectVisual, e, p)?;
    let creature = e.of::<ALifeCreatureAbstractFields>();
    p.w_u8(creature.team)?;
    p.w_u8(creature.squad)?;
    p.w_u8(creature.group)?;
    p.w_float(creature.health)?;
    ids_write(p, &creature.out_restrictions)?;
    ids_write(p, &creature.in_restrictions)?;
    p.w_u16(creature.killer_id)?;
    Ok(p.w_u64(creature.game_death_time)?)
}

impl ALifeCreatureAbstractFields {
    fn read_start(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        self.team = p.r_u8()?;
        self.squad = p.r_u8()?;
        self.group = p.r_u8()?;
        if version > 18 {
            self.health = p.r_float()?;
        }
        Ok(())
    }

    fn update_read(&mut self, p: &mut NetPacket, position: &mut Vec3) -> Result<()> {
        self.health = p.r_float()?;
        self.timestamp = p.r_u32()?;
        self.flags = p.r_u8()?;
        *position = p.r_vec3()?.into();
        self.model_yaw = p.r_float()?;
        self.torso = p.r_vec3()?;
        self.team = p.r_u8()?;
        self.squad = p.r_u8()?;
        self.group = p.r_u8()?;
        Ok(())
    }

    fn update_write(&self, p: &mut NetPacket, position: Vec3) -> Result<()> {
        p.w_float(self.health)?;
        p.w_u32(self.timestamp)?;
        p.w_u8(self.flags)?;
        p.w_vec3(position.into())?;
        p.w_float(self.model_yaw)?;
        p.w_vec3(self.torso)?;
        p.w_u8(self.team)?;
        p.w_u8(self.squad)?;
        Ok(p.w_u8(self.group)?)
    }
}

fn monster_read(e: Entity, p: &mut NetPacket) -> Result<()> {
    creature_read(e, p)?;
    let (version, monster) = (e.of::<AbstractFields>().version, e.of::<ALifeMonsterAbstractFields>());
    if version > 72 {
        read_text(p, &mut monster.out_space_restrictors)?;
    }
    if version > 73 {
        read_text(p, &mut monster.in_space_restrictors)?;
    }
    if version > 111 {
        monster.smart_terrain_id = p.r_u16()?;
    }
    if version > 113 {
        monster.task_reached = p.r_u8()?;
    }
    Ok(())
}

fn monster_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    creature_write(e, p)?;
    let monster = e.of::<ALifeMonsterAbstractFields>();
    p.w_string_z(monster.out_space_restrictors.text())?;
    p.w_string_z(monster.in_space_restrictors.text())?;
    p.w_u16(monster.smart_terrain_id)?;
    Ok(p.w_u8(monster.task_reached)?)
}

impl MovementFields {
    fn update_read(&mut self, p: &mut NetPacket) -> Result<()> {
        self.next_graph_id = p.r_u16()?;
        self.prev_graph_id = p.r_u16()?;
        self.distance_from_point = p.r_float()?;
        self.distance_to_point = p.r_float()?;
        Ok(())
    }

    fn update_write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_u16(self.next_graph_id)?;
        p.w_u16(self.prev_graph_id)?;
        p.w_float(self.distance_from_point)?;
        Ok(p.w_float(self.distance_to_point)?)
    }
}

impl HumanPreferences {
    fn read(&mut self, p: &mut NetPacket, version: u16) -> Result<()> {
        if version > 19 && version < 110 {
            for _ in 0..p.r_u32()? {
                p.r_u32()?;
            }
            // yes or no, 32 to a number
            for _ in 0..p.r_u32()?.div_ceil(32) {
                p.r_u32()?;
            }
        }
        if version <= 35 {
            return Ok(());
        }
        if version < 110 {
            p.skip_string_z()?;
        }
        if version < 118 {
            ids_skip(p)?;
        }
        fn list<const MAX: usize>(p: &mut NetPacket, to: &mut ShortList<u8, MAX>) -> Result<()> {
            to.clear();
            for _ in 0..p.r_u32()? {
                if !to.push(p.r_u8()?) {
                    return Err(SpawnError::BadData);
                }
            }
            Ok(())
        }
        list(p, &mut self.equipment)?;
        list(p, &mut self.main_weapon)
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        for list in [self.equipment.all(), self.main_weapon.all()] {
            p.w_u32(list.len() as u32)?;
            p.w(list)?;
        }
        Ok(())
    }
}

/// And he becomes somebody if he is nobody yet.
fn trader_read(e: Entity, p: &mut NetPacket, version: u16) -> Result<()> {
    e.of::<ALifeTraderAbstractFields>().read(p, version)?;
    // SAFETY: a trader, a human or the player
    unsafe { super::cast::xr_rs_cast_choose(e.address()) };
    Ok(())
}

fn human_read(e: Entity, p: &mut NetPacket, version: u16) -> Result<()> {
    trader_read(e, p, version)?; // in front of all
    monster_read(e, p)?;
    e.preferences().read(p, version)?;
    if (110..112).contains(&version) {
        e.of::<ALifeMonsterAbstractFields>().smart_terrain_id = p.r_u16()?;
    }
    Ok(())
}

fn human_write(e: Entity, p: &mut NetPacket) -> Result<()> {
    e.of::<ALifeTraderAbstractFields>().write(p)?;
    monster_write(e, p)?;
    e.preferences().write(p)
}

fn actor_read(e: Entity, p: &mut NetPacket, version: u16) -> Result<()> {
    let visual = e.of::<VisualFields>();
    if version < 21 {
        object_read(e, p)?;
        e.of::<ALifeCreatureAbstractFields>().read_start(p, version)?;
        if version >= 3 {
            visual.read(p, version)?;
        }
    } else {
        creature_read(e, p)?;
        trader_read(e, p, version)?;
        if version < 32 {
            visual.read(p, version)?; // once more
        }
    }
    if version > 91 {
        skeleton_read(e, p)?;
    }
    if version > 88 {
        e.of::<ALifeCreatureActorFields>().holder_id = p.r_u16()?;
    }
    Ok(())
}

impl ALifeCreatureActorFields {
    fn dead_body_size(&self) -> Result<usize> {
        let size = 24 + usize::from(self.bone_data_size) * usize::from(self.num_items);
        if size > self.dead_body.len() {
            return Err(SpawnError::BadData);
        }
        Ok(size)
    }

    fn update_read(&mut self, p: &mut NetPacket) -> Result<()> {
        self.mstate = p.r_u16()?;
        self.accel = p.r_sdir()?.into();
        self.velocity = p.r_sdir()?.into();
        self.radiation = p.r_float()?;
        self.weapon = p.r_u8()?;
        self.num_items = p.r_u16()?;
        match self.num_items {
            0 => {}
            1 => {
                let state = &mut self.alive_state;
                state.enabled = p.r_u8()?;
                for to in [&mut state.angular_vel, &mut state.linear_vel, &mut state.force, &mut state.torque, &mut state.position] {
                    *to = p.r_vec3()?.into();
                }
                state.quaternion = p.r_vec4()?;
            }
            _ => {
                self.bone_data_size = p.r_u8()?;
                let size = self.dead_body_size()?;
                p.r(&mut self.dead_body[..size])?;
            }
        }
        Ok(())
    }

    fn update_write(&self, p: &mut NetPacket) -> Result<()> {
        p.w_u16(self.mstate)?;
        p.w_sdir(self.accel.into())?;
        p.w_sdir(self.velocity.into())?;
        p.w_float(self.radiation)?;
        p.w_u8(self.weapon)?;
        p.w_u16(self.num_items)?;
        match self.num_items {
            0 => {}
            1 => {
                let state = &self.alive_state;
                p.w_u8(state.enabled)?;
                for from in [state.angular_vel, state.linear_vel, state.force, state.torque, state.position] {
                    p.w_vec3(from.into())?;
                }
                p.w_vec4(state.quaternion)?;
            }
            _ => {
                p.w_u8(self.bone_data_size)?;
                p.w(&self.dead_body[..self.dead_body_size()?])?;
            }
        }
        Ok(())
    }
}

impl ALifeMonsterRatFields {
    fn read(&mut self, p: &mut NetPacket, version: u16, health: &mut f32) -> Result<()> {
        floats_read(p, [&mut self.eye_fov, &mut self.eye_range])?;
        if version <= 5 {
            *health = p.r_float()?;
        }
        floats_read(p, [&mut self.min_speed, &mut self.max_speed, &mut self.attack_speed, &mut self.max_pursuit_radius, &mut self.max_home_radius])?;
        floats_read(p, [&mut self.morale_success_attack_quant, &mut self.morale_death_quant])?;
        floats_read(p, [&mut self.morale_fear_quant, &mut self.morale_restore_quant])?;
        self.morale_restore_time_interval = p.r_u16()?;
        floats_read(p, [&mut self.morale_min_value, &mut self.morale_max_value, &mut self.morale_normal_value])?;
        self.hit_power = p.r_float()?;
        self.hit_interval = p.r_u16()?;
        floats_read(p, [&mut self.attack_distance, &mut self.attack_angle, &mut self.attack_success_probability])
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        floats_write(p, [self.eye_fov, self.eye_range, self.min_speed, self.max_speed, self.attack_speed])?;
        floats_write(p, [self.max_pursuit_radius, self.max_home_radius, self.morale_success_attack_quant, self.morale_death_quant])?;
        floats_write(p, [self.morale_fear_quant, self.morale_restore_quant])?;
        p.w_u16(self.morale_restore_time_interval)?;
        floats_write(p, [self.morale_min_value, self.morale_max_value, self.morale_normal_value, self.hit_power])?;
        p.w_u16(self.hit_interval)?;
        floats_write(p, [self.attack_distance, self.attack_angle, self.attack_success_probability])
    }
}

impl ALifeMonsterZombieFields {
    fn read(&mut self, p: &mut NetPacket, version: u16, health: &mut f32) -> Result<()> {
        floats_read(p, [&mut self.eye_fov, &mut self.eye_range])?;
        if version <= 5 {
            *health = p.r_float()?;
        }
        floats_read(p, [&mut self.min_speed, &mut self.max_speed, &mut self.attack_speed, &mut self.max_pursuit_radius, &mut self.max_home_radius])?;
        self.hit_power = p.r_float()?;
        self.hit_interval = p.r_u16()?;
        floats_read(p, [&mut self.attack_distance, &mut self.attack_angle])
    }

    fn write(&self, p: &mut NetPacket) -> Result<()> {
        floats_write(p, [self.eye_fov, self.eye_range, self.min_speed, self.max_speed, self.attack_speed])?;
        floats_write(p, [self.max_pursuit_radius, self.max_home_radius, self.hit_power])?;
        p.w_u16(self.hit_interval)?;
        floats_write(p, [self.attack_distance, self.attack_angle])
    }
}

// ---- the classes ----

pub(super) fn state_read(class: Kind, e: Entity, p: &mut NetPacket) -> Result<()> {
    use Kind::*;
    let version = e.of::<AbstractFields>().version;
    match class {
        ALifeObject | ALifeDynamicObject => object_read(e, p),
        ALifeDynamicObjectVisual => {
            object_read(e, p)?;
            if version > 31 {
                e.of::<VisualFields>().read(p, version)
            } else {
                Ok(())
            }
        }
        Visual => e.of::<VisualFields>().read(p, version),
        AbstractVisual => {
            let visual = e.of::<VisualFields>();
            visual.read(p, version)?;
            read_text(p, &mut visual.startup_animation)
        }
        Spectator => Ok(()),
        Temporary => Ok(e.of::<TemporaryFields>().node_id = p.r_u32()?),
        ALifeGraphPoint => {
            let point = e.of::<ALifeGraphPointFields>();
            read_text(p, &mut point.point_name)?;
            if version < 33 {
                p.r_u32()?;
            } else {
                read_text(p, &mut point.level_name)?;
            }
            Ok(p.r(&mut point.locations)?)
        }
        Motion => read_text(p, &mut e.of::<MotionFields>().motion_name),
        ALifeSpaceRestrictor | ALifeSmartZone => restrictor_read(e, p),
        ALifeLevelChanger => {
            restrictor_read(e, p)?;
            e.of::<ALifeLevelChangerFields>().read(p, version)
        }
        ALifeTeamBaseZone => {
            restrictor_read(e, p)?;
            Ok(e.of::<ALifeTeamBaseZoneFields>().team = p.r_u8()?)
        }
        ALifeObjectClimable => {
            if version >= 99 {
                object_read(e, p)?;
            }
            shape_read(e, p)?;
            if version > 126 {
                read_text(p, &mut e.of::<ALifeObjectClimableFields>().material)
            } else {
                Ok(())
            }
        }
        SmartCover => {
            object_read(e, p)?;
            shape_read(e, p)?;
            e.of::<SmartCoverFields>().read(p, version)
        }
        ALifeCustomZone => {
            restrictor_read(e, p)?;
            e.of::<ALifeCustomZoneFields>().read(p, version)
        }
        ALifeAnomalousZone => {
            state_read(ALifeCustomZone, e, p)?;
            e.of::<ALifeAnomalousZoneFields>().read(p, version)
        }
        ALifeTorridZone => {
            state_read(ALifeCustomZone, e, p)?;
            state_read(Motion, e, p)
        }
        ALifeZoneVisual => {
            state_read(ALifeAnomalousZone, e, p)?;
            state_read(AbstractVisual, e, p)?;
            read_text(p, &mut e.of::<ALifeZoneVisualFields>().attack_animation)
        }
        ALifeInventoryItem => inventory_item_read(e, p),
        ALifeItem | ALifeItemArtefact | ALifeItemGrenade | ALifeItemExplosive | ALifeItemBolt | ALifeItemCustomOutfit | ALifeItemHelmet => {
            item_read(e, p)
        }
        ALifeItemTorch | ALifeItemDetector if version > 20 => item_read(e, p),
        ALifeItemTorch | ALifeItemDetector => Ok(()),
        ALifeItemAmmo => {
            item_read(e, p)?;
            Ok(e.of::<ALifeItemAmmoFields>().elapsed = p.r_u16()?)
        }
        ALifeItemPDA => {
            item_read(e, p)?;
            let pda = e.of::<ALifeItemPDAFields>();
            if version > 58 {
                pda.original_owner = p.r_u16()?;
            }
            match version {
                0..=89 => Ok(()),
                90..=97 => {
                    p.r_u32()?;
                    p.r_u32()?;
                    set_text(&mut pda.info_portion, ptr::null());
                    set_text(&mut pda.specific_character, ptr::null());
                    Ok(())
                }
                _ => {
                    read_text(p, &mut pda.specific_character)?;
                    read_text(p, &mut pda.info_portion)
                }
            }
        }
        ALifeItemDocument => {
            item_read(e, p)?;
            let document = e.of::<ALifeItemDocumentFields>();
            if version < 98 {
                p.r_u16()?;
                set_text(&mut document.doc, ptr::null());
                return Ok(());
            }
            read_text(p, &mut document.doc)
        }
        ALifeItemWeapon | ALifeItemWeaponMagazined | ALifeItemWeaponMagazinedWGL | ALifeItemWeaponShotGun | ALifeItemWeaponAutoShotGun => {
            item_read(e, p)?;
            let weapon = e.of::<ALifeItemWeaponFields>();
            weapon.ammo_current = p.r_u16()?;
            weapon.ammo_elapsed = p.r_u16()?;
            weapon.state = p.r_u8()?;
            if version > 40 {
                weapon.addon_flags = p.r_u8()?;
            }
            if version > 46 {
                weapon.ammo_type = p.r_u8()?;
            }
            if version > 122 {
                weapon.elapsed_grenades = p.r_u8()?;
            }
            if class.is(ALifeItemWeaponShotGun) {
                e.of::<ALifeItemWeaponShotGunFields>().ammo_ids.resize(0);
            }
            Ok(())
        }
        PHSkeleton => skeleton_read(e, p),
        ALifePHSkeletonObject => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            if version >= 64 {
                skeleton_read(e, p)?;
            }
            Ok(())
        }
        ALifeObjectPhysic => physic_read(e, p, version),
        ALifeObjectHangingLamp => {
            let visual = e.of::<VisualFields>();
            if version > 20 {
                state_read(ALifeDynamicObjectVisual, e, p)?;
            }
            if version >= 69 {
                skeleton_read(e, p)?;
            }
            if version < 32 {
                visual.read(p, version)?;
            }
            e.of::<ALifeObjectHangingLampFields>().read(p, version, &mut visual.startup_animation)
        }
        // Twice, and the bones not at all: that is how it has always been saved.
        ALifeObjectProjector => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            state_read(ALifeDynamicObjectVisual, e, p)
        }
        ALifeHelicopter => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            state_read(Motion, e, p)?;
            if version >= 69 {
                skeleton_read(e, p)?;
            }
            read_text(p, &mut e.of::<VisualFields>().startup_animation)?;
            read_text(p, &mut e.of::<ALifeHelicopterFields>().engine_sound)
        }
        ALifeCar => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            if version > 65 {
                skeleton_read(e, p)?;
            }
            e.of::<ALifeCarFields>().read(p, version)
        }
        ALifeObjectBreakable => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            Ok(e.of::<ALifeObjectBreakableFields>().health = p.r_float()?)
        }
        ALifeMountedWeapon => state_read(ALifeDynamicObjectVisual, e, p),
        ALifeStationaryMgun => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            skeleton_read(e, p)?;
            e.of::<ALifeStationaryMgunFields>().read(p)
        }
        ALifeInventoryBox => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            let inventory_box = e.of::<ALifeInventoryBoxFields>();
            if version > 124 {
                inventory_box.can_take = p.r_u8()? == 1;
                inventory_box.closed = p.r_u8()? == 1;
                read_text(p, &mut inventory_box.tip_text)?;
            }
            Ok(())
        }
        ALifeGroupAbstract => {
            let pack = e.of::<ALifeGroupAbstractFields>();
            pack.create_spawn_positions = p.r_u32()? != 0;
            pack.count = p.r_u16()?;
            if version > 19 {
                ids_read(p, &mut pack.members)?;
            }
            Ok(())
        }
        ALifeTraderAbstract => trader_read(e, p, version),
        ALifeTrader => {
            state_read(ALifeDynamicObjectVisual, e, p)?;
            trader_read(e, p, version)?;
            old_orders_skip(p, version)
        }
        ALifeCreatureAbstract | ALifeCreaturePhantom => creature_read(e, p),
        ALifeCreatureCrow => {
            if version > 20 {
                creature_read(e, p)?;
                if version < 32 {
                    e.of::<VisualFields>().read(p, version)?; // once more
                }
            }
            Ok(())
        }
        ALifeCreatureActor => actor_read(e, p, version),
        ALifeMonsterAbstract => monster_read(e, p),
        ALifeMonsterRat => {
            monster_read(e, p)?;
            e.of::<ALifeMonsterRatFields>().read(p, version, &mut e.of::<ALifeCreatureAbstractFields>().health)?;
            inventory_item_read(e, p)
        }
        ALifeMonsterZombie => {
            monster_read(e, p)?;
            e.of::<ALifeMonsterZombieFields>().read(p, version, &mut e.of::<ALifeCreatureAbstractFields>().health)
        }
        ALifeMonsterBase | ALifePsyDogPhantom => {
            monster_read(e, p)?;
            if version >= 68 {
                skeleton_read(e, p)?;
            }
            if version >= 109 {
                e.of::<ALifeMonsterBaseFields>().spec_object_id = p.r_u16()?;
            }
            Ok(())
        }
        ALifeGroupTemplate => {
            state_read(ALifeMonsterBase, e, p)?;
            state_read(ALifeGroupAbstract, e, p)
        }
        ALifeHumanAbstract => human_read(e, p, version),
        ALifeHumanStalker => {
            human_read(e, p, version)?;
            if version > 67 {
                skeleton_read(e, p)?;
            }
            if version > 90 && version < 111 {
                p.r_u8()?;
            }
            Ok(())
        }
        ALifeOnlineOfflineGroup => {
            object_read(e, p)?;
            // They come to the ones that it has already.
            for _ in 0..p.r_u32()? {
                let id = p.r_u16()?;
                // SAFETY: a squad, and nobody else works on it
                unsafe { Brain::of(e) }.members.entry(id).or_insert(core::ptr::null_mut());
            }
            Ok(())
        }
        Abstract | Shape | ALifeSchedulable => unreachable!("{class:?} has no state of its own"),
    }
}

pub(super) fn state_write(class: Kind, e: Entity, p: &mut NetPacket) -> Result<()> {
    use Kind::*;
    match class {
        ALifeObject | ALifeDynamicObject => object_write(e, p),
        ALifeDynamicObjectVisual => {
            object_write(e, p)?;
            e.of::<VisualFields>().write(p)
        }
        Visual => e.of::<VisualFields>().write(p),
        AbstractVisual => {
            let visual = e.of::<VisualFields>();
            visual.write(p)?;
            Ok(p.w_string_z(visual.startup_animation.text())?)
        }
        Spectator => Ok(()),
        Temporary => Ok(p.w_u32(e.of::<TemporaryFields>().node_id)?),
        ALifeGraphPoint => {
            let point = e.of::<ALifeGraphPointFields>();
            p.w_string_z(point.point_name.text())?;
            p.w_string_z(point.level_name.text())?;
            Ok(p.w(&point.locations)?)
        }
        Motion => Ok(p.w_string_z(e.of::<MotionFields>().motion_name.text())?),
        ALifeSpaceRestrictor | ALifeSmartZone => restrictor_write(e, p),
        ALifeLevelChanger => {
            restrictor_write(e, p)?;
            e.of::<ALifeLevelChangerFields>().write(p)
        }
        ALifeTeamBaseZone => {
            restrictor_write(e, p)?;
            Ok(p.w_u8(e.of::<ALifeTeamBaseZoneFields>().team)?)
        }
        ALifeObjectClimable => {
            object_write(e, p)?;
            shape_write(e, p)?;
            Ok(p.w_string_z(e.of::<ALifeObjectClimableFields>().material.text())?)
        }
        SmartCover => {
            object_write(e, p)?;
            shape_write(e, p)?;
            e.of::<SmartCoverFields>().write(p)
        }
        ALifeCustomZone => {
            restrictor_write(e, p)?;
            e.of::<ALifeCustomZoneFields>().write(p)
        }
        ALifeAnomalousZone => {
            state_write(ALifeCustomZone, e, p)?;
            e.of::<ALifeAnomalousZoneFields>().write(p)
        }
        ALifeTorridZone => {
            state_write(ALifeCustomZone, e, p)?;
            state_write(Motion, e, p)
        }
        ALifeZoneVisual => {
            state_write(ALifeAnomalousZone, e, p)?;
            state_write(AbstractVisual, e, p)?;
            Ok(p.w_string_z(e.of::<ALifeZoneVisualFields>().attack_animation.text())?)
        }
        ALifeInventoryItem => inventory_item_write(e, p),
        ALifeItem
        | ALifeItemArtefact
        | ALifeItemGrenade
        | ALifeItemExplosive
        | ALifeItemBolt
        | ALifeItemCustomOutfit
        | ALifeItemHelmet
        | ALifeItemTorch
        | ALifeItemDetector => item_write(e, p),
        ALifeItemAmmo => {
            item_write(e, p)?;
            Ok(p.w_u16(e.of::<ALifeItemAmmoFields>().elapsed)?)
        }
        ALifeItemPDA => {
            item_write(e, p)?;
            let pda = e.of::<ALifeItemPDAFields>();
            p.w_u16(pda.original_owner)?;
            p.w_string_z(pda.specific_character.text())?;
            Ok(p.w_string_z(pda.info_portion.text())?)
        }
        ALifeItemDocument => {
            item_write(e, p)?;
            Ok(p.w_string_z(e.of::<ALifeItemDocumentFields>().doc.text())?)
        }
        ALifeItemWeapon | ALifeItemWeaponMagazined | ALifeItemWeaponMagazinedWGL | ALifeItemWeaponShotGun | ALifeItemWeaponAutoShotGun => {
            item_write(e, p)?;
            let weapon = e.of::<ALifeItemWeaponFields>();
            p.w_u16(weapon.ammo_current)?;
            p.w_u16(weapon.ammo_elapsed)?;
            p.w_u8(weapon.state)?;
            p.w_u8(weapon.addon_flags)?;
            p.w_u8(weapon.ammo_type)?;
            Ok(p.w_u8(weapon.elapsed_grenades)?)
        }
        PHSkeleton => skeleton_write(e, p),
        ALifePHSkeletonObject => {
            state_write(ALifeDynamicObjectVisual, e, p)?;
            skeleton_write(e, p)
        }
        ALifeObjectPhysic => {
            state_write(ALifePHSkeletonObject, e, p)?;
            let physic = e.of::<ALifeObjectPhysicFields>();
            p.w_u32(physic.joint_type)?;
            p.w_float(physic.mass)?;
            Ok(p.w_string_z(physic.fixed_bones.text())?)
        }
        ALifeObjectHangingLamp => {
            state_write(ALifePHSkeletonObject, e, p)?;
            e.of::<ALifeObjectHangingLampFields>().write(p, &e.of::<VisualFields>().startup_animation)
        }
        ALifeObjectProjector => {
            state_write(ALifeDynamicObjectVisual, e, p)?; // twice, see above
            state_write(ALifeDynamicObjectVisual, e, p)
        }
        ALifeHelicopter => {
            state_write(ALifeDynamicObjectVisual, e, p)?;
            state_write(Motion, e, p)?;
            skeleton_write(e, p)?;
            p.w_string_z(e.of::<VisualFields>().startup_animation.text())?;
            Ok(p.w_string_z(e.of::<ALifeHelicopterFields>().engine_sound.text())?)
        }
        ALifeCar => {
            state_write(ALifePHSkeletonObject, e, p)?;
            Ok(p.w_float(e.of::<ALifeCarFields>().health)?)
        }
        ALifeObjectBreakable => {
            state_write(ALifeDynamicObjectVisual, e, p)?;
            Ok(p.w_float(e.of::<ALifeObjectBreakableFields>().health)?)
        }
        ALifeMountedWeapon => state_write(ALifeDynamicObjectVisual, e, p),
        ALifeStationaryMgun => {
            state_write(ALifePHSkeletonObject, e, p)?;
            e.of::<ALifeStationaryMgunFields>().write(p)
        }
        ALifeInventoryBox => {
            state_write(ALifeDynamicObjectVisual, e, p)?;
            let inventory_box = e.of::<ALifeInventoryBoxFields>();
            p.w_u8(inventory_box.can_take.into())?;
            p.w_u8(inventory_box.closed.into())?;
            Ok(p.w_string_z(inventory_box.tip_text.text())?)
        }
        ALifeGroupAbstract => {
            let pack = e.of::<ALifeGroupAbstractFields>();
            p.w_u32(pack.create_spawn_positions.into())?;
            p.w_u16(pack.count)?;
            ids_write(p, &pack.members)
        }
        ALifeTraderAbstract => e.of::<ALifeTraderAbstractFields>().write(p),
        ALifeTrader => {
            state_write(ALifeDynamicObjectVisual, e, p)?;
            e.of::<ALifeTraderAbstractFields>().write(p)
        }
        ALifeCreatureAbstract | ALifeCreaturePhantom | ALifeCreatureCrow => creature_write(e, p),
        ALifeCreatureActor => {
            creature_write(e, p)?;
            e.of::<ALifeTraderAbstractFields>().write(p)?;
            skeleton_write(e, p)?;
            Ok(p.w_u16(e.of::<ALifeCreatureActorFields>().holder_id)?)
        }
        ALifeMonsterAbstract => monster_write(e, p),
        ALifeMonsterRat => {
            monster_write(e, p)?;
            e.of::<ALifeMonsterRatFields>().write(p)?;
            inventory_item_write(e, p)
        }
        ALifeMonsterZombie => {
            monster_write(e, p)?;
            e.of::<ALifeMonsterZombieFields>().write(p)
        }
        ALifeMonsterBase | ALifePsyDogPhantom => {
            monster_write(e, p)?;
            skeleton_write(e, p)?;
            Ok(p.w_u16(e.of::<ALifeMonsterBaseFields>().spec_object_id)?)
        }
        ALifeGroupTemplate => {
            state_write(ALifeMonsterBase, e, p)?;
            state_write(ALifeGroupAbstract, e, p)
        }
        ALifeHumanAbstract => human_write(e, p),
        ALifeHumanStalker => {
            human_write(e, p)?;
            skeleton_write(e, p)
        }
        ALifeOnlineOfflineGroup => {
            object_write(e, p)?;
            p.w_u32(e.member_count())?;
            // SAFETY: as above
            for &id in unsafe { Brain::of(e) }.members.keys() {
                p.w_u16(id)?;
            }
            Ok(())
        }
        Abstract | Shape | ALifeSchedulable => unreachable!("{class:?} has no state of its own"),
    }
}

/// `now` is the clock of the game in milliseconds.
pub(crate) fn update_read(class: Kind, e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    use Kind::*;
    match class {
        Spectator | Temporary | AbstractVisual | ALifeGraphPoint | ALifeObject | ALifeDynamicObject | ALifeDynamicObjectVisual => Ok(()),
        ALifeSpaceRestrictor | ALifeLevelChanger | ALifeSmartZone | ALifeTeamBaseZone | ALifeObjectClimable | SmartCover | ALifeCustomZone
        | ALifeAnomalousZone | ALifeTorridZone | ALifeZoneVisual => Ok(()),
        PHSkeleton
        | ALifePHSkeletonObject
        | ALifeObjectHangingLamp
        | ALifeObjectProjector
        | ALifeHelicopter
        | ALifeCar
        | ALifeObjectBreakable
        | ALifeMountedWeapon
        | ALifeInventoryBox
        | ALifeTraderAbstract
        | ALifeTrader
        | ALifeOnlineOfflineGroup => Ok(()),
        ALifeInventoryItem => inventory_item_update_read(e, p, now),
        ALifeItem | ALifeItemDetector | ALifeItemArtefact | ALifeItemPDA | ALifeItemDocument | ALifeItemGrenade | ALifeItemExplosive
        | ALifeItemBolt => item_update_read(e, p, now),
        ALifeItemTorch => {
            item_update_read(e, p, now)?;
            let (torch, flags) = (e.of::<ALifeItemTorchFields>(), p.r_u8()?);
            torch.active = flags & 1 != 0;
            torch.nightvision_active = flags & 2 != 0;
            torch.attached = flags & 4 != 0;
            Ok(())
        }
        ALifeItemAmmo => {
            item_update_read(e, p, now)?;
            Ok(e.of::<ALifeItemAmmoFields>().elapsed = p.r_u16()?)
        }
        ALifeItemCustomOutfit | ALifeItemHelmet => {
            item_update_read(e, p, now)?;
            condition_read(e, p)
        }
        ALifeItemWeapon | ALifeItemWeaponMagazined | ALifeItemWeaponMagazinedWGL | ALifeItemWeaponShotGun | ALifeItemWeaponAutoShotGun => {
            weapon_update_read(class, e, p, now)
        }
        ALifeObjectPhysic if p.r_eof() => Ok(()), // old saves have no update of these
        ALifeObjectPhysic => e.of::<ALifeObjectPhysicFields>().body().read(p, now).map(|_| ()),
        ALifeStationaryMgun => {
            let gun = e.of::<ALifeStationaryMgunFields>();
            gun.working = p.r_u8()? != 0;
            gun.enemy_dir = p.r_vec3()?.into();
            gun.read(p)
        }
        ALifeGroupAbstract => Ok(e.of::<ALifeGroupAbstractFields>().create_spawn_positions = p.r_u32()? != 0),
        ALifeCreatureAbstract | ALifeCreaturePhantom | ALifeCreatureCrow => {
            e.of::<ALifeCreatureAbstractFields>().update_read(p, &mut e.of::<AbstractFields>().position)
        }
        ALifeCreatureActor => {
            update_read(ALifeCreatureAbstract, e, p, now)?;
            e.of::<ALifeCreatureActorFields>().update_read(p)
        }
        ALifeMonsterAbstract | ALifeMonsterZombie | ALifeMonsterBase | ALifePsyDogPhantom => {
            update_read(ALifeCreatureAbstract, e, p, now)?;
            e.of::<MovementFields>().update_read(p)
        }
        ALifeMonsterRat => {
            update_read(ALifeMonsterAbstract, e, p, now)?;
            inventory_item_update_read(e, p, now)
        }
        ALifeGroupTemplate => {
            update_read(ALifeMonsterAbstract, e, p, now)?;
            update_read(ALifeGroupAbstract, e, p, now)
        }
        ALifeHumanAbstract => {
            update_read(ALifeMonsterAbstract, e, p, now)?;
            if e.of::<AbstractFields>().version < 110 {
                p.r_vec3()?;
            }
            Ok(())
        }
        ALifeHumanStalker => {
            update_read(ALifeHumanAbstract, e, p, now)?;
            read_text(p, &mut e.of::<ALifeHumanStalkerFields>().start_dialog)
        }
        Abstract | Visual | Motion | Shape | ALifeSchedulable => unreachable!("{class:?} has no updates of its own"),
    }
}

pub(crate) fn update_write(class: Kind, e: Entity, p: &mut NetPacket, now: u32) -> Result<()> {
    use Kind::*;
    match class {
        Spectator | Temporary | AbstractVisual | ALifeGraphPoint | ALifeObject | ALifeDynamicObject | ALifeDynamicObjectVisual => Ok(()),
        ALifeSpaceRestrictor | ALifeLevelChanger | ALifeSmartZone | ALifeTeamBaseZone | ALifeObjectClimable | SmartCover | ALifeCustomZone
        | ALifeAnomalousZone | ALifeTorridZone | ALifeZoneVisual => Ok(()),
        PHSkeleton
        | ALifePHSkeletonObject
        | ALifeObjectHangingLamp
        | ALifeObjectProjector
        | ALifeHelicopter
        | ALifeCar
        | ALifeObjectBreakable
        | ALifeMountedWeapon
        | ALifeInventoryBox
        | ALifeTraderAbstract
        | ALifeTrader
        | ALifeOnlineOfflineGroup => Ok(()),
        ALifeInventoryItem => e.of::<ALifeInventoryItemFields>().body().write(p),
        ALifeItem | ALifeItemDetector | ALifeItemArtefact | ALifeItemPDA | ALifeItemDocument | ALifeItemGrenade | ALifeItemExplosive
        | ALifeItemBolt => item_update_write(e, p, now),
        ALifeItemTorch => {
            item_update_write(e, p, now)?;
            let torch = e.of::<ALifeItemTorchFields>();
            Ok(p.w_u8(u8::from(torch.active) | u8::from(torch.nightvision_active) << 1 | u8::from(torch.attached) << 2)?)
        }
        ALifeItemAmmo => {
            item_update_write(e, p, now)?;
            Ok(p.w_u16(e.of::<ALifeItemAmmoFields>().elapsed)?)
        }
        ALifeItemCustomOutfit | ALifeItemHelmet => {
            item_update_write(e, p, now)?;
            condition_write(e, p)
        }
        ALifeItemWeapon | ALifeItemWeaponMagazined | ALifeItemWeaponMagazinedWGL | ALifeItemWeaponShotGun | ALifeItemWeaponAutoShotGun => {
            weapon_update_write(class, e, p, now)
        }
        ALifeObjectPhysic => e.of::<ALifeObjectPhysicFields>().body().write(p),
        ALifeStationaryMgun => {
            let gun = e.of::<ALifeStationaryMgunFields>();
            p.w_u8(gun.working.into())?;
            p.w_vec3(gun.enemy_dir.into())?;
            gun.write(p)
        }
        ALifeGroupAbstract => Ok(p.w_u32(e.of::<ALifeGroupAbstractFields>().create_spawn_positions.into())?),
        ALifeCreatureAbstract | ALifeCreaturePhantom | ALifeCreatureCrow => {
            e.of::<ALifeCreatureAbstractFields>().update_write(p, e.of::<AbstractFields>().position)
        }
        ALifeCreatureActor => {
            update_write(ALifeCreatureAbstract, e, p, now)?;
            e.of::<ALifeCreatureActorFields>().update_write(p)
        }
        ALifeMonsterAbstract | ALifeMonsterZombie | ALifeMonsterBase | ALifePsyDogPhantom | ALifeHumanAbstract => {
            update_write(ALifeCreatureAbstract, e, p, now)?;
            e.of::<MovementFields>().update_write(p)
        }
        ALifeMonsterRat => {
            update_write(ALifeMonsterAbstract, e, p, now)?;
            e.of::<ALifeInventoryItemFields>().body().write(p)
        }
        ALifeGroupTemplate => {
            update_write(ALifeMonsterAbstract, e, p, now)?;
            update_write(ALifeGroupAbstract, e, p, now)
        }
        ALifeHumanStalker => {
            update_write(ALifeMonsterAbstract, e, p, now)?;
            Ok(p.w_string_z(e.of::<ALifeHumanStalkerFields>().start_dialog.text())?)
        }
        Abstract | Visual | Motion | Shape | ALifeSchedulable => unreachable!("{class:?} has no updates of its own"),
    }
}

/// `CSE_Abstract::OnEvent`: what somebody told the object
pub(crate) fn event(e: Entity, p: &mut NetPacket, message: u16) -> Result<()> {
    if message == FREEZE_OBJECT && e.is(Kind::ALifeItem) {
        e.of::<ALifeItemFields>().physics_disabled = true;
    } else if message == WEAPON_STATE_CHANGE && e.is(Kind::ALifeItemWeapon) {
        e.of::<ALifeItemWeaponFields>().state = p.r_u8()?;
        // another state, the kind of ammo and how much is left
        for _ in 0..3 {
            p.r_u8()?;
        }
    }
    Ok(())
}

// ---- for C++ ----
//
// 1: done, a negative number: why not, see `refusal` in xr_rs_entity_packets.cpp

fn code(result: Result<()>) -> i32 {
    result.map_or_else(err_code, |()| 1)
}

/// `CPhysicsShellHolder::PHSaveState`: how the parts of a body lie, for a saved game, in the way of [`Bones`]
pub(crate) fn body_write(p: &mut NetPacket, mask: u64, root: u16, bones: &[NetState]) -> Result<()> {
    let places: Vec<Vec3> = bones.iter().map(|bone| bone.position).collect();
    let (min, max) = bounds(&places);
    bones_write(mask, root, [min.into(), max.into()], bones, p)
}

/// `CPhysicsShellHolder::PHLoadState`, behind the root: the parts that were saved, and how many bytes they are. None if the data end too
/// early or have more parts than the body, which has `most`.
pub(crate) fn body_read(data: &[u8], most: usize) -> Option<(Vec<NetState>, i32)> {
    let mut from = Reader::new(data).ok()?;
    let bones = bones_read(&mut from, most)?;
    Some((bones, from.tell()))
}
