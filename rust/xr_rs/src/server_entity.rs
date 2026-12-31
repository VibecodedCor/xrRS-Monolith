//! What spawn packets have in common, and what can be wrong with one. The objects themselves are in [`crate::entities`].
//!
//! Original code (c) GSC Game World, used under the terms in `License.txt` (keep the notice, no commercial use).

use crate::net_packet::PacketError;

/// `M_SPAWN` from `xrMessages.h`
pub const M_SPAWN: u16 = 1;
pub const M_SPAWN_OBJECT_LOCAL: u16 = 1 << 0;
pub const M_SPAWN_OBJECT_ASPLAYER: u16 = 1 << 3;
pub const M_SPAWN_OBJECT_PHANTOM: u16 = 1 << 4;
pub const M_SPAWN_VERSION: u16 = 1 << 5;
pub const M_SPAWN_UPDATE: u16 = 1 << 6;
/// `SPAWN_VERSION` from `xrServer_Objects.h`: the layout this code writes.
pub const SPAWN_VERSION: u16 = 128;
/// `CLSID_OBJECT_W_BINOCULAR`: binoculars, which had three more fields before version 37.
pub const CLSID_OBJECT_W_BINOCULAR: u64 = u64::from_be_bytes(*b"W_BINOC ");
/// `CLSID_SPECTATOR`: the one class allowed to have no state of its own.
pub const CLSID_SPECTATOR: u64 = u64::from_be_bytes(*b"SPECT   ");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnError {
    Packet(PacketError),
    /// The packet is not a spawn packet (`R_ASSERT(M_SPAWN==dummy16)`).
    NotSpawn,
    /// The replacement name does not fit the engine's 256-byte buffer.
    NameTooLong,
    /// The packet holds something the C++ stops the game for (`R_ASSERT`), or writes past
    /// the end of a fixed-size array for.
    BadData,
    /// The object has no state (`R_ASSERT3`: "object isn't successfully saved" when
    /// writing, "cannot read object, which is not successfully saved" when reading).
    NotSaved,
}

impl From<PacketError> for SpawnError {
    fn from(e: PacketError) -> Self {
        SpawnError::Packet(e)
    }
}

impl core::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SpawnError::Packet(e) => e.fmt(f),
            SpawnError::NotSpawn => f.write_str("not a spawn packet"),
            SpawnError::NameTooLong => f.write_str("object name does not fit 256 bytes"),
            SpawnError::BadData => f.write_str("object state does not make sense"),
            SpawnError::NotSaved => f.write_str("object is not successfully saved"),
        }
    }
}

impl std::error::Error for SpawnError {}

pub type Result<T> = core::result::Result<T, SpawnError>;

/// What the engine gets for an error: -1 = the write does not fit, -2 = the packet's buffer ends too early, -3 = not a spawn packet,
/// -4 = name of 256 bytes or more, -5 = object has no state ("not successfully saved"), -6 = the contents make no sense.
pub(crate) fn err_code(e: SpawnError) -> i32 {
    match e {
        SpawnError::Packet(PacketError::WriteOverflow) => -1,
        SpawnError::Packet(_) => -2,
        SpawnError::NotSpawn => -3,
        SpawnError::NameTooLong => -4,
        SpawnError::NotSaved => -5,
        SpawnError::BadData => -6,
    }
}

