//! The player as an object of the game: what events do to it, what it sends and saves of itself, how it comes
//! into the world, and what the HUD manager draws and looks at. These were the rules of
//! `src/xrGame/Actor_Events.cpp`, `HUDManager.cpp` and the single-player part of `Actor_Network.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::actor_movement::Movement;
use crate::math::Vec3;
use crate::net_packet::{NetPacket, Result, angle_normalize};
use crate::player_input::action::{FIRE, ZOOM};
use crate::rules::{questions, Game};
#[cfg(test)]
use std::f32::consts::PI;

// ---- events ----

/// What an event does
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Nothing,
    Take,
    Reject,
    Key,
    Use,
    Slot,
    Sprint,
    HideWeapons,
    Move,
    MaxPower,
    MaxHealth,
    GetIn,
    GetOut,
}

/// `type`: `GE_` and `GEG_` in `xrMessages.h`
fn event(kind: u16) -> Event {
    match kind {
        1 | 17 => Event::Take,    // GE_OWNERSHIP_TAKE, GE_TRADE_BUY
        3 | 16 => Event::Reject,  // GE_OWNERSHIP_REJECT, GE_TRADE_SELL
        25 => Event::Key,         // GE_INV_ACTION
        29 => Event::Move,        // GE_MOVE_ACTOR
        31 => Event::MaxPower,    // GE_ACTOR_MAX_POWER
        32 => Event::MaxHealth,   // GE_ACTOR_MAX_HEALTH
        37 => Event::Slot,        // GEG_PLAYER_ACTIVATE_SLOT
        38..=41 | 43 => Event::Use, // GEG_PLAYER_ITEM2SLOT, 2BELT, 2RUCK, _EAT, ACTIVATEARTEFACT
        44 => Event::HideWeapons, // GEG_PLAYER_WEAPON_HIDE_STATE
        45 => Event::Sprint,      // GEG_PLAYER_DISABLE_SPRINT
        46 => Event::GetIn,       // GEG_PLAYER_ATTACH_HOLDER
        47 => Event::GetOut,      // GEG_PLAYER_DETACH_HOLDER
        _ => Event::Nothing,
    }
}

questions! {
    /// `XrRsPlayerDeed` in `src/xrGame/xr_rs_player_events.h`, which has them in the same order
    pub enum Ask {
        /// Whether there is an object with that number. The others are about it.
        Find,
        IsGoing,
        CanTake,
        Take,
        /// The server hears that they do not take it.
        Refuse,
        /// Whether it goes right after this
        SetGoes,
        /// Who has it: 0 nobody, 1 the player, 2 somebody else
        Owner,
        /// It leaves the bag, if there is nothing against it. The first: it is about to go. The second: it gets no body.
        Drop,
        /// To the place that the packet has next
        PutThere,
        PressKey,
        ReleaseKey,
        ZoomSeed,
        ShotSeed,
        /// Whether it is an artefact, which goes to work
        Activate,
        ToSlot,
        ToBelt,
        ToBag,
        Eat,
        TakeSlot,
        BlockSlots,
        /// The player goes to the place and the turn that the packet has next.
        Move,
        Rest,
        Heal,
        GetIn,
        GetOut,
        /// A line in the log: [`says`]
        Say,
    }
}

/// `XrRsPlayerSays`
pub(crate) mod says {
    pub const NO_SUCH_TO_TAKE: u32 = 0;
    pub const NO_SUCH_TO_DROP: u32 = 1;
    pub const HAS_NO_PARENT: u32 = 2;
    pub const IS_NOT_OWN: u32 = 3;
    pub const NO_ARTEFACT: u32 = 4;
    pub const NO_HOLDER: u32 = 5;
}

// What `GE_` and `GEG_` need to be told apart by here
const TRADE_SELL: u16 = 16;
const ITEM_TO_SLOT: u16 = 38;
const ITEM_TO_BELT: u16 = 39;
const ITEM_TO_BAG: u16 = 40;
const ACTIVATE_ARTEFACT: u16 = 43;
/// `CMD_START`
const PRESSED: u32 = 1;

/// The next number of the packet. Nobody has a reference to it afterwards.
macro_rules! next {
    ($p:expr, $read:ident) => {
        (*$p).$read().expect("an event does not end within its packet")
    };
}

/// `CActor::OnEvent`
///
/// # Safety
/// Nobody has a reference to the packet or to what the player has of moving.
pub(crate) unsafe fn happen(game: Game<Ask>, p: *mut NetPacket, kind: u16, moving: *mut Movement) {
    let what = event(kind);
    match what {
        Event::Nothing => {}
        Event::Take => {
            let id = next!(p, r_u16).into();
            if !game.of(Ask::Find, id) {
                game.act_on(Ask::Say, says::NO_SUCH_TO_TAKE, id);
            } else if game.is(Ask::CanTake) {
                game.act(Ask::Take, 0);
            } else {
                game.act(Ask::Refuse, 0);
            }
        }
        Event::Reject => {
            let id = next!(p, r_u16).into();
            if !game.of(Ask::Find, id) {
                return game.act_on(Ask::Say, says::NO_SUCH_TO_DROP, id);
            }
            let goes = !(*p).r_eof() && next!(p, r_u8) != 0;
            game.act(Ask::SetGoes, goes.into());
            match game.number(Ask::Owner) {
                0 => return game.act(Ask::Say, says::HAS_NO_PARENT),
                1 => {}
                _ => return game.act(Ask::Say, says::IS_NOT_OWN),
            }
            let bodiless = kind == TRADE_SELL || goes;
            if !game.is(Ask::IsGoing) && game.about(Ask::Drop, goes.into(), bodiless.into()) && !(*p).r_eof() {
                game.act(Ask::PutThere, 0);
            }
        }
        Event::Key => {
            let (key, flags) = (next!(p, r_u16).into(), next!(p, r_u32));
            let (zoom, shot) = (next!(p, r_s32), next!(p, r_s32));
            if flags & PRESSED == 0 {
                return game.act(Ask::ReleaseKey, key);
            }
            if key == ZOOM {
                game.act(Ask::ZoomSeed, zoom as u32);
            }
            if key == FIRE {
                game.act(Ask::ShotSeed, shot as u32);
            }
            game.act(Ask::PressKey, key);
        }
        Event::Use => {
            let id = next!(p, r_u16).into();
            if !game.of(Ask::Find, id) || game.is(Ask::IsGoing) {
                return;
            }
            match kind {
                ACTIVATE_ARTEFACT => {
                    if !game.is(Ask::Activate) {
                        game.act_on(Ask::Say, says::NO_ARTEFACT, id);
                    }
                }
                ITEM_TO_SLOT => {
                    let slot = next!(p, r_u16);
                    let stays_there = next!(p, r_u8) == 1; // not taken into the hands
                    game.act_on(Ask::ToSlot, slot.into(), stays_there.into());
                }
                ITEM_TO_BELT => game.act(Ask::ToBelt, 0),
                ITEM_TO_BAG => game.act(Ask::ToBag, 0),
                _ => game.act(Ask::Eat, 0),
            }
        }
        Event::Slot => game.act(Ask::TakeSlot, next!(p, r_u16).into()),
        Event::Sprint => {
            let change = next!(p, r_s8);
            (*moving).forbid_sprint(change);
        }
        Event::HideWeapons => {
            let why = next!(p, r_u16);
            game.act_on(Ask::BlockSlots, why.into(), (next!(p, r_u8) != 0).into());
        }
        Event::Move => game.act(Ask::Move, 0),
        Event::MaxPower => game.act(Ask::Rest, 0),
        Event::MaxHealth => game.act(Ask::Heal, 0),
        Event::GetIn => {
            let id = next!(p, r_u16).into();
            if game.of(Ask::Find, id) {
                game.act(Ask::GetIn, 0);
            } else {
                game.act_on(Ask::Say, says::NO_HOLDER, id);
            }
        }
        Event::GetOut => game.act(Ask::GetOut, 0),
    }
}

// ---- what is sent and saved ----

/// `XrRsPlayerSent`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sent {
    pub(crate) health: f32,
    pub(crate) time: u32,
    pub(crate) at: Vec3,
    /// Of the model, then yaw, pitch and roll of the body
    pub(crate) angles: [f32; 4],
    pub(crate) acceleration: Vec3,
    pub(crate) velocity: Vec3,
    pub(crate) radiation: f32,
    pub(crate) state: u32,
    pub(crate) team: u8,
    pub(crate) squad: u8,
    pub(crate) group: u8,
    pub(crate) slot: u8,
}

const fn floats(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}
#[cfg(test)]
const fn vector([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, z)
}

pub(crate) fn send(p: &mut NetPacket, s: &Sent) -> Result<()> {
    p.w_float(s.health)?;
    p.w_u32(s.time)?;
    p.w_u8(0)?; // flags
    p.w_vec3(floats(s.at))?;
    for a in s.angles {
        p.w_float(angle_normalize(a))?;
    }
    for v in [s.team, s.squad, s.group] {
        p.w_u8(v)?;
    }
    p.w_u16(s.state as u16)?;
    p.w_sdir(floats(s.acceleration))?;
    p.w_sdir(floats(s.velocity))?;
    p.w_float(s.radiation)?;
    p.w_u8(s.slot)
}

/// Reads what [`send`] wrote.
#[cfg(test)]
fn receive(p: &mut NetPacket) -> Result<Sent> {
    let (health, time) = (p.r_float()?, p.r_u32()?);
    p.r_u8()?; // flags
    let at = vector(p.r_vec3()?);
    let mut angles = [p.r_float()?, p.r_float()?, p.r_float()?, p.r_float()?];
    if angles[3] > PI {
        angles[3] -= 2.0 * PI;
    }
    let [team, squad, group] = [p.r_u8()?, p.r_u8()?, p.r_u8()?];
    let state = p.r_u16()? as u32;
    let (acceleration, velocity) = (vector(p.r_sdir()?), vector(p.r_sdir()?));
    let (radiation, slot) = (p.r_float()?, p.r_u8()?);
    Ok(Sent { health, time, at, angles, acceleration, velocity, radiation, state, team, squad, group, slot })
}

/// The player's own part of a saved game, after that of all creatures: whether it is outside the border, what the
/// map shows, and the four items for quick use
pub(crate) fn save(p: &mut NetPacket, flags: &[u8; 5], quick: &[[u8; 32]; 4]) -> Result<()> {
    p.w(flags)?;
    quick.iter().try_for_each(|name| p.w_string_z(name))
}

/// `MoveActor`: yaw, pitch, and the yaw of the camera, which has it the other way round
pub(crate) fn turned(pitch: f32, yaw: f32) -> (f32, f32, f32) {
    (yaw, -pitch, -yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sent_comes_back() {
        let mut p = NetPacket::new();
        let v = |x| Vec3::new(x, 0.0, 0.0);
        let s = Sent {
            health: 0.5,
            time: 9,
            at: v(3.0),
            angles: [1.0, 2.0, 3.0, 0.5],
            acceleration: v(0.0),
            velocity: v(0.0),
            radiation: 0.25,
            state: 0x1_0010,
            team: 1,
            squad: 2,
            group: 3,
            slot: 255,
        };
        send(&mut p, &s).unwrap();
        assert_eq!(p.bytes().len(), 59);
        assert_eq!(receive(&mut p).unwrap(), Sent { state: 0x10, ..s });
    }

    #[test]
    fn a_rolled_player() {
        let mut p = NetPacket::new();
        let zero = Vec3::new(0.0, 0.0, 0.0);
        let mut s = Sent { health: 0.0, time: 0, at: zero, angles: [0.0; 4], acceleration: zero, velocity: zero, radiation: 0.0, state: 0, team: 0, squad: 0, group: 0, slot: 0 };
        s.angles[3] = -0.5;
        send(&mut p, &s).unwrap();
        assert!((receive(&mut p).unwrap().angles[3] + 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_part_of_a_saved_game() {
        let mut p = NetPacket::new();
        let mut quick = [[0; 32]; 4];
        quick[1][..3].copy_from_slice(b"bun");
        save(&mut p, &[1, 0, 1, 0, 1], &quick).unwrap();
        assert_eq!(p.bytes(), b"\x01\0\x01\0\x01\0bun\0\0\0");
    }

    #[test]
    fn kinds() {
        assert_eq!([event(1), event(42), event(43), event(30)], [Event::Take, Event::Nothing, Event::Use, Event::Nothing]);
    }
}
