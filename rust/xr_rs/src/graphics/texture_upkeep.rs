//! Which textures go from the graphics card, which stay for the next level, and what they take. Ported from
//! `EvictStalledTextures`, `UnloadAllTexturesOnLevelUnload`, `StoreNecessaryTextures`, `_GetMemoryUsage` and
//! `_DumpMemoryUsage` of `ResourceManager*.cpp`.

use super::resources::Entry;
use super::shared::Held;
use super::texture_budget as budget;
use super::textures::{with_all, Texture};

/// What the choice depends on, of a texture that another thread may be loading
struct State<'a> {
    name: &'a [u8],
    loaded: bool,
    of_someone: bool,
    /// Its owner wants it to stay
    kept: bool,
    references: u32,
    last_used: u32,
}
impl State<'_> {
    /// Pictures of the interface: the PDA, the inventory
    fn is_of_interface(&self) -> bool {
        self.name.starts_with(b"ui\\") || self.name.starts_with(b"ui/")
    }
    /// Loaded, but nobody has it and nothing was drawn with it for a while
    fn is_stalled(&self, frame: u32, age: u32) -> bool {
        self.loaded
            && !self.of_someone
            && !self.kept
            && self.references <= 1
            && frame.wrapping_sub(self.last_used) >= age
            && !self.is_of_interface()
            && !has(self.name, b"$user$")
            && !has(self.name, b"$null")
    }
    /// Those with a `$` are targets of the renderer and other things that live longer than a level.
    fn is_of_level(&self) -> bool {
        !self.of_someone && !self.name.contains(&b'$') && !self.is_of_interface()
    }
}
/// `strstr`
fn has(name: &[u8], part: &[u8]) -> bool {
    name.windows(part.len()).any(|w| w == part)
}
/// What the next level needs too: all in a folder, but not in those of levels
fn is_necessary(name: &[u8]) -> bool {
    name.contains(&b'\\') && !has(name, b"\\levels\\")
}

/// `lmap` in the name tells the light maps of a level from the rest.
#[repr(C)]
#[derive(Default, Debug, PartialEq)]
pub struct Memory {
    pub base: u64,
    pub(super) base_count: u32,
    pub maps: u64,
    pub(super) maps_count: u32,
}
impl Memory {
    pub fn all(&self) -> u64 {
        self.base + self.maps
    }
    fn add(&mut self, name: &[u8], memory: u32) {
        let (sum, count) = if has(name, b"lmap") { (&mut self.maps, &mut self.maps_count) } else { (&mut self.base, &mut self.base_count) };
        *sum += u64::from(memory);
        *count += 1;
    }
}

fn state(texture: &Texture) -> State<'_> {
    State {
        name: texture.text(),
        loaded: texture.is_loaded(),
        of_someone: texture.is_of_someone(),
        kept: texture.is_kept(),
        references: texture.holders(),
        last_used: texture.last_used(),
    }
}
/// # Safety
/// It is in the table of textures, and nobody else can change that now.
unsafe fn texture(entry: &Entry) -> *mut Texture {
    entry.thing() as *mut Texture
}

// ---- C interface, only for rigs: xr_rs_textures.h of oracle/common/last_layers.sh ----

/// Looks at the next `batch` textures of the table, from where it stopped, and unloads what is stalled.
/// # Safety
/// Nobody draws meanwhile.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_stalled(frame: u32, age: u32, batch: u32) {
    with_all(|all| {
        all.next_batch(batch as usize, |entry| {
            let texture = texture(entry);
            if state(&*texture).is_stalled(frame, age) {
                (*texture).unload();
            }
        });
    });
}
/// Unloads what a level leaves behind.
/// # Safety
/// As above
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_textures_of_level() {
    with_all(|all| {
        for entry in all.all() {
            let texture = texture(entry);
            if state(&*texture).is_of_level() {
                (*texture).unload();
                let used = (*texture).last_used();
                let was = (*texture).used_before.replace(used);
                (*texture).cold.set(budget::is_on() && was == used && (*texture).can_wait() && budget::is_material(entry.name()));
            }
        }
    });
}
/// Those of things, which every level needs
pub(super) fn necessary() -> Vec<Held<Texture>> {
    // SAFETY: what is in the table is alive.
    with_all(|all| all.all().filter(|e| is_necessary(e.name())).map(|e| unsafe { Held::of(texture(e)) }).collect())
}
#[no_mangle]
pub extern "C" fn xr_rs_textures_memory() -> Memory {
    let mut sum = Memory::default();
    with_all(|all| {
        for entry in all.all() {
            // SAFETY: it is in the table.
            sum.add(entry.name(), unsafe { (*texture(entry)).memory() });
        }
    });
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(name: &[u8], change: impl Fn(&mut State), ask: impl Fn(&State) -> bool) -> bool {
        let mut t = State { name, loaded: true, of_someone: false, kept: false, references: 1, last_used: 10 };
        change(&mut t);
        ask(&t)
    }

    #[test]
    fn what_nobody_uses_goes() {
        fn stalled(t: &State) -> bool {
            t.is_stalled(100, 90)
        }
        assert!(fake(b"wall\\brick", |_| {}, stalled));
        assert!(!fake(b"wall\\brick", |t| t.last_used = 11, stalled));
        assert!(!fake(b"wall\\brick", |t| t.references = 2, stalled));
        assert!(!fake(b"wall\\brick", |t| t.kept = true, stalled));
        assert!(!fake(b"wall\\brick", |t| t.loaded = false, stalled));
        assert!(!fake(b"wall\\brick", |t| t.of_someone = true, stalled));
        for name in [&b"ui\\pda"[..], b"ui/pda", b"$user$sun", b"a$null"] {
            assert!(!fake(name, |_| {}, stalled));
        }
    }
    #[test]
    fn what_the_level_leaves_behind() {
        assert!(fake(b"wall\\brick", |t| t.references = 9, |t| t.is_of_level()));
        assert!(!fake(b"$alpha", |_| {}, |t| t.is_of_level()));
        assert!(!fake(b"ui\\pda", |_| {}, |t| t.is_of_level()));
        assert!(is_necessary(b"wall\\brick"));
        assert!(!is_necessary(b"brick"));
        assert!(!is_necessary(b"d\\levels\\lmap#1"));
    }
    #[test]
    fn light_maps_count_apart() {
        let mut m = Memory::default();
        m.add(b"level_lmap#1_1", 5);
        m.add(b"wall", 7);
        m.add(b"door", 1);
        assert_eq!(m, Memory { base: 8, base_count: 2, maps: 5, maps_count: 1 });
    }
}
