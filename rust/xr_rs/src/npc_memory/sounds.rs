//! What an NPC hears and remembers, from `sound_memory_manager.cpp`.

use super::{save_memory, Bytes, Fields, Memory, Saved, SAVED_MEMORY};
use crate::math::scalar::max;

// ESoundTypes
const WEAPON: u32 = 0x8000_0000;
const ITEM: u32 = 0x4000_0000;
const MONSTER: u32 = 0x2000_0000;
const ANOMALY: u32 = 0x1000_0000;
const WORLD: u32 = 0x0800_0000;
const WEAPON_SHOOTING: u32 = WEAPON | 0x0020_0000;
const WEAPON_EMPTY_CLICKING: u32 = WEAPON | 0x0010_0000;
const WEAPON_BULLET_HIT: u32 = WEAPON | 0x0008_0000;
const STEP: u32 = 0x0000_8000;

/// In the order of [`Hearing::factors`].
const KINDS: [u32; 5] = [WEAPON, ITEM, MONSTER, ANOMALY, WORLD];

/// Is the sound of this kind?
fn is(sound_type: u32, kind: u32) -> bool {
    sound_type & kind == kind
}

/// How well an NPC hears: part of `CSoundMemoryManager`, field for field.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hearing {
    pub last_sound_time: u32,
    pub decrease_quant: u32,
    pub decrease_factor: f32,
    pub min_threshold: f32,
    /// Quieter sounds are not heard. A loud sound raises it, and it goes down again with time.
    pub threshold: f32,
    pub self_factor: f32,
    /// For the sounds of weapons, items, creatures, anomalies and the world.
    pub factors: [f32; 5],
}

/// What to do about a sound; [`Hearing::perceive`].
pub const HEARD: u32 = 1;
pub const SHOT: u32 = 2;

impl Hearing {
    /// `update_sound_threshold`.
    pub fn decay(&mut self, now: u32) {
        let periods = now.wrapping_sub(self.last_sound_time) as f32 / self.decrease_quant as f32;
        self.threshold = max(
            self.self_factor * self.threshold * (periods * self.decrease_factor.ln()).exp(),
            self.min_threshold,
        );
    }

    /// How loud the sound is to this NPC, with [`HEARD`] and [`SHOT`].
    pub fn perceive(&self, sound_type: u32, mut power: f32) -> (f32, u32) {
        for (kind, factor) in KINDS.into_iter().zip(self.factors) {
            if is(sound_type, kind) {
                power *= factor;
            }
        }
        let mut what = 0;
        if power >= self.threshold {
            what = HEARD;
            if is(sound_type, WEAPON_SHOOTING) {
                what |= SHOT;
            }
        }
        (power, what)
    }

    /// After a sound, heard or not.
    pub fn adapt(&mut self, now: u32, power: f32) {
        self.last_sound_time = now;
        self.threshold = max(self.threshold, power);
    }

    pub fn set_factor(&mut self, sound_type: u32, factor: f32) {
        for (kind, own) in KINDS.into_iter().zip(&mut self.factors) {
            if is(sound_type, kind) {
                *own = factor;
            }
        }
    }
}

/// `CSoundObject`: a remembered sound. Without an object it is one of the world.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub memory: Memory,
    pub sound_type: u32,
    pub power: f32,
}

/// Would a stalker who does not see whom it comes from be alarmed by it?
pub fn is_alarming(sound_type: u32, power: f32) -> bool {
    let kinds = [WEAPON_SHOOTING, WEAPON_BULLET_HIT, WEAPON_EMPTY_CLICKING, STEP];
    kinds.into_iter().any(|kind| is(sound_type, kind)) && power >= 4.0
}

impl Saved for Heard {
    const SIZE: usize = SAVED_MEMORY + 8;

    fn save(&self, out: &mut Vec<u8>, now: u32, fields: &Fields) {
        save_memory(out, &self.memory, now, fields);
        out.extend(self.sound_type.to_le_bytes());
        out.extend(self.power.to_le_bytes());
    }
    fn load(data: &mut Bytes, now: u32) -> (u16, Self) {
        let (id, memory) = data.memory(now);
        (id, Heard { memory, sound_type: data.word(), power: data.float() })
    }
}
