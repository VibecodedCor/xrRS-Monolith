//! The clock of the offline world, and what of the world goes into a saved game: from
//! `alife_time_manager`, `alife_storage_manager`, `alife_simulator_header`, `alife_spawn_registry` and
//! `alife_object_registry`.

use super::host::{Host, Need, Result, Thrown};
use super::life::{Face, Life};
use crate::core_code::stream::{self, Writer};
use crate::save_game::{self as sg, GameTime, SpawnInfo, OBJECT_CHUNK_DATA};

/// `XrRsLifeClock`: the game's time runs `factor` times as fast as the real one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// When a new game begins.
    pub start: u64,
    /// The game's time at `since`, in real milliseconds.
    pub time: u64,
    pub since: u32,
    pub factor: f32,
    pub normal_factor: f32,
}

impl Clock {
    /// The start of a new game.
    pub fn new(start: u64, factor: f32, normal_factor: f32, now: u32) -> Clock {
        Clock { start, time: start, since: now, factor, normal_factor }
    }

    pub fn time(&self, now: u32) -> u64 {
        let passed = self.factor * now.wrapping_sub(self.since) as f32;
        // a factor below zero takes time off, as the C++ does it on x64
        let passed = if passed < 0.0 { passed as i64 as u64 } else { passed as u64 };
        self.time.wrapping_add(passed)
    }

    /// Nothing that has passed is counted by another factor later.
    pub fn stop_by(&mut self, now: u32) {
        self.time = self.time(now);
        self.since = now;
    }
}

/// Why nothing is written: something was thrown, or it does not fit into the file.
pub struct Failed(pub Option<Thrown>);

impl From<Thrown> for Failed {
    fn from(thrown: Thrown) -> Failed {
        Failed(Some(thrown))
    }
}

macro_rules! failed_after {
    ($($error:ty),*) => {$(
        impl From<$error> for Failed {
            fn from(_: $error) -> Failed {
                Failed(None)
            }
        }
    )*};
}
failed_after!(sg::SaveError, stream::Error);

/// Everything in front of the registries, which C++ writes behind it, and how many objects that are.
///
/// # Safety
/// `life` and the objects in it are valid, and C++ puts their packets where `packet` points to.
pub unsafe fn write(clock: Clock, spawns: &SpawnInfo, life: *mut Life, packet: *const u8, host: Host) -> core::result::Result<(Writer, u32), Failed> {
    let mut w = Writer::new();
    sg::write_header(&mut w)?;
    GameTime { game_time: clock.time, time_factor: clock.factor, normal_time_factor: clock.normal_factor }.save(&mut w, 0)?;
    spawns.save(&mut w, (*life).spawns.ids())?;

    w.open_chunk(OBJECT_CHUNK_DATA)?;
    let position = w.tell();
    w.w_u32(0)?;
    let mut saving = Saving { life, host, w, packet, count: 0 };
    let mut next = 0;
    while let Some((id, face)) = (*life).objects.from(next) {
        let is_saved = host.is(Need::CanSave, face)? && !host.is(Need::IsRedundant, face)? && !(*life).object(face).is_attached();
        if is_saved {
            saving.object(face)?;
        }
        next = id as u32 + 1;
    }
    let Saving { mut w, count, .. } = saving;
    let end = w.tell();
    w.seek(position);
    w.w_u32(count)?;
    w.seek(end);
    w.close_chunk()?;
    Ok((w, count))
}

struct Saving<'a> {
    life: *mut Life,
    host: Host<'a>,
    w: Writer,
    packet: *const u8,
    count: u32,
}

impl Saving<'_> {
    /// An object, and behind it what it carries.
    unsafe fn object(&mut self, face: Face) -> core::result::Result<(), Failed> {
        self.count += 1;
        for part in [Need::SpawnPacket, Need::UpdatePacket] {
            let size = self.host.number(part, face, 0)? as u16;
            self.w.w_u16(size)?;
            self.w.w(core::slice::from_raw_parts(self.packet, size as usize))?;
        }
        for i in 0..self.host.number(Need::ChildCount, face, 0)? {
            let child = (*self.life).objects.face(self.host.number(Need::Child, face, i)? as u16);
            if !child.is_null() && self.host.is(Need::CanSave, child)? {
                self.object(child)?;
            }
        }
        Ok(())
    }
}

/// The objects of a saved game, which are in the list already, become part of the world. Nobody is told
/// before everybody is there: he may ask for the others.
///
/// # Safety
/// `life` and the objects in it are valid.
pub unsafe fn register_loaded(life: *mut Life, host: Host) -> Result<()> {
    let mut next = 0;
    while let Some((id, face)) = (*life).objects.from(next) {
        host.act(Need::KeepNumber, face)?;
        super::coming::register(life, face, false, false, host)?;
        next = id as u32 + 1;
    }
    Ok(())
}

/// All objects get to know that everybody is there.
///
/// # Safety
/// `life` and the objects in it are valid.
pub unsafe fn tell_registered(life: *mut Life, host: Host) -> Result<()> {
    let mut next = 0;
    while let Some((id, face)) = (*life).objects.from(next) {
        host.act(Need::TellRegistered, face)?;
        next = id as u32 + 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_passes() {
        let mut clock = Clock::new(1 << 45, 10.0, 10.0, u32::MAX - 99);
        assert_eq!(clock.time(u32::MAX - 99), clock.start);
        assert_eq!(clock.time(100), clock.start + 2000);
        clock.stop_by(100);
        clock.factor = 0.5;
        assert_eq!(clock.time(103), clock.start + 2001);
        clock.factor = -2.0;
        assert_eq!(clock.time(103), clock.start + 1994);
    }
}
