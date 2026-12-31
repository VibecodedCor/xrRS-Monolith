//! Which smart terrain an NPC or monster goes to, from `alife_monster_brain`.

use super::host::{Host, Need, Result};
use super::life::{Face, Life, List};

/// `XrRsLifeSearch`: what an NPC knows about his terrain. The first two are his own fields.
#[repr(C)]
pub struct Search {
    /// The number of his terrain.
    pub terrain: *mut u16,
    /// When he last looked for one. 0: he has found it.
    pub last: *mut u64,
    /// How often he may look.
    pub interval: u64,
    pub now: u64,
    pub can_choose: bool,
}

const NONE: u16 = u16::MAX;

/// `CALifeMonsterBrain::select_task`: takes the most suitable terrain, by the word of the scripts.
///
/// # Safety
/// The pointers are valid.
pub unsafe fn select_terrain(life: *mut Life, face: Face, search: &Search, host: Host) -> Result<()> {
    if search.terrain.read_unaligned() != NONE || !search.can_choose {
        return Ok(());
    }
    if search.last.read_unaligned().wrapping_add(search.interval) > search.now {
        return Ok(());
    }
    search.last.write_unaligned(search.now);
    let id = (*life).object(face).id() as u32;
    let mut best = f32::MIN; // the engine's `flt_min`: the most negative one
    let mut from = 0;
    while let Some((number, terrain)) = (*life).from(List::Terrains, 0, from) {
        if host.number(Need::IsEnabled, terrain, id)? != 0 {
            let value = f32::from_bits(host.number(Need::Suitability, terrain, id)?);
            if value > best {
                best = value;
                search.terrain.write_unaligned(number);
            }
        }
        from = number as u32 + 1;
    }
    if search.terrain.read_unaligned() != NONE {
        host.act(Need::JoinTerrain, face)?;
        search.last.write_unaligned(0);
    }
    Ok(())
}
