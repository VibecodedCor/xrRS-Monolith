//! Fewer and smaller textures when memory runs out, for graphics cards that share it with the game: only if it was started with
//! `-r4_texture_budget`. Port of `TextureBudget.cpp`.

use crate::core_math::start::is_given;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// `TextureBudget::Sample`: what there is, in bytes
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    used: u64,
    /// 0: not known
    budget: u64,
    free: u64,
    /// Memory of the computer that the card uses too, as Linux counts it
    is_shared: bool,
}
const MB: u64 = 1 << 20;
impl Sample {
    const UNKNOWN: Sample = Sample { used: 0, budget: 0, free: u64::MAX, is_shared: false };

    fn part(&self) -> f64 {
        if self.budget == 0 { 0.0 } else { self.used as f64 / self.budget as f64 }
    }
    /// `MaxEdge`: no texture of a thing may be larger. The two may be the same memory, so each is asked alone.
    fn largest(&self) -> Option<u32> {
        if self.part() >= 0.82 || self.free < 640 * MB {
            Some(512)
        } else if self.part() >= 0.72 || self.free < 1024 * MB {
            Some(1024)
        } else {
            None
        }
    }
}

pub(super) fn is_on() -> bool {
    is_given("r4_texture_budget")
}
/// Little is left right now.
pub(super) fn is_short() -> bool {
    read(true).largest().is_some()
}
/// `IsMaterial`: of people, weapons, things and small stuff, but nothing that somebody looks through or reads
pub(super) fn is_material(name: &[u8]) -> bool {
    const FOLDERS: [&[u8]; 6] = [b"act\\", b"wpn\\", b"item\\", b"items\\", b"usable_items\\", b"detail\\"];
    const SHARP: [&str; 19] = [
        "optic", "reticl", "scope", "crosshair", "sight", "lens", "collimat", "\\ui", "_ui", "red_dot", "hud", "marka", "grid", "pso1", "skeetir", "thermal",
        "mask", "visor", "#",
    ];
    let name: Vec<u8> = name.iter().map(|&c| if c == b'/' { b'\\' } else { c.to_ascii_lowercase() }).collect();
    let has = |part: &str| name.windows(part.len()).any(|w| w == part.as_bytes());
    FOLDERS.iter().any(|folder| name.starts_with(folder)) && !name.contains(&b'$') && !SHARP.iter().any(|part| has(part))
}

/// How many of the largest sizes are left out, `asked` at least. Only whole blocks of four pixels stay.
pub(super) fn skipped(name: &[u8], [width, height]: [u32; 2], levels: u32, asked: u32) -> u32 {
    if !is_on() || !is_material(name) {
        return asked;
    }
    read(false).largest().map_or(asked, |largest| smaller([width, height], levels, largest).max(asked))
}
fn smaller([mut width, mut height]: [u32; 2], levels: u32, largest: u32) -> u32 {
    let mut skipped = 0;
    while skipped + 1 < levels && width.max(height) > largest && (width | height) % 8 == 0 {
        (width, height) = (width / 2, height / 2);
        skipped += 1;
    }
    skipped
}
static REDUCED: AtomicU32 = AtomicU32::new(0);
pub(super) fn count_reduced() {
    REDUCED.fetch_add(1, Relaxed);
}

/// `FastScan`: textures that nobody uses are looked for more often, until there is enough again.
pub(super) fn is_in_a_hurry() -> bool {
    static HURRY: AtomicBool = AtomicBool::new(false);
    let now = read(false);
    if now.largest().is_some() {
        HURRY.store(true, Relaxed);
    } else if now.part() < 0.62 && now.free >= 1280 * MB {
        HURRY.store(false, Relaxed);
    }
    HURRY.load(Relaxed)
}
/// `LogStats`. `waiting`: so many textures are loaded only when somebody sees them.
pub(super) fn report(waiting: u32) -> String {
    let now = read(true);
    let kind = if now.is_shared { "GTT" } else if now.budget != 0 { "DXGI" } else { "unavailable" };
    let free = if now.free == u64::MAX { -1 } else { (now.free / MB) as i64 };
    format!(
        "* [TextureBudget] {kind}={}/{} MiB available RAM={free} MiB deferred={waiting} reduced={}",
        now.used / MB,
        now.budget / MB,
        REDUCED.swap(0, Relaxed)
    )
}

#[cfg(not(windows))]
fn read(_: bool) -> Sample {
    Sample::UNKNOWN
}
#[cfg(windows)]
use real::read;
#[cfg(windows)]
mod real {
    use super::Sample;
    use crate::graphics::game::adapter;
    use crate::gpu::dx11::objects::{id, Adapter1, Adapter3, AdapterDesc, MemoryInfo};
    use core::ffi::c_void;
    use core::ptr::null_mut;
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    /// `MEMORYSTATUSEX`
    #[repr(C)]
    struct Memory {
        size: u32,
        load: u32,
        whole: u64,
        free: u64,
        others: [u64; 5],
    }
    extern "system" {
        fn GlobalMemoryStatusEx(to: *mut Memory) -> i32;
        fn GetModuleHandleA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    struct Known {
        sample: Sample,
        until: Option<Instant>,
        /// The card that Linux knows the graphics card as, and which card that was found for
        card: Option<([u32; 2], Option<u32>)>,
    }
    static KNOWN: Mutex<Known> = Mutex::new(Known { sample: Sample::UNKNOWN, until: None, card: None });

    /// `Read`: all threads that load textures share one answer for a while.
    pub(super) fn read(anew: bool) -> Sample {
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if anew || known.until.is_none_or(|until| now >= until) {
            // SAFETY: the graphics card stays as long as textures are loaded.
            known.sample = unsafe { ask(&mut known.card) };
            known.until = Some(now + Duration::from_millis(100));
        }
        known.sample
    }
    unsafe fn ask(card: &mut Option<([u32; 2], Option<u32>)>) -> Sample {
        let is_wine = !GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), c"wine_get_version".as_ptr().cast()).is_null();
        let mut now = Sample::UNKNOWN;
        if let Some(free) = is_wine.then(free_on_linux).flatten() {
            now.free = free;
        } else {
            let mut memory = Memory { size: size_of::<Memory>() as u32, load: 0, whole: 0, free: 0, others: [0; 5] };
            if GlobalMemoryStatusEx(&mut memory) != 0 {
                now.free = memory.free;
            }
        }
        let adapter = adapter();
        if adapter.is_none() {
            return now;
        }
        if is_wine {
            if let Some([used, whole]) = shared_on_linux(adapter, card) {
                return Sample { used, budget: whole, is_shared: true, ..now };
            }
        }
        let mut newer = null_mut();
        if adapter.QueryInterface(&id::ADAPTER3, &mut newer) >= 0 {
            let mut info: MemoryInfo = core::mem::zeroed();
            if Adapter3(newer).QueryVideoMemoryInfo(0, 0, &mut info) >= 0 {
                (now.used, now.budget) = (info.used, info.budget);
            }
            Adapter3(newer).Release();
        }
        now
    }

    // Wine shows the files of Linux as those of `Z:`.
    fn free_on_linux() -> Option<u64> {
        let text = std::fs::read_to_string("Z:/proc/meminfo").ok()?;
        let line = text.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
        line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?.checked_mul(1024)
    }
    fn number(card: u32, name: &str) -> Option<u64> {
        let text = std::fs::read_to_string(format!("Z:/sys/class/drm/card{card}/device/{name}")).ok()?;
        let text = text.trim();
        text.strip_prefix("0x").map_or_else(|| text.parse().ok(), |hex| u64::from_str_radix(hex, 16).ok())
    }
    /// Used and whole, of a card by AMD
    unsafe fn shared_on_linux(adapter: Adapter1, known: &mut Option<([u32; 2], Option<u32>)>) -> Option<[u64; 2]> {
        let mut about: AdapterDesc = core::mem::zeroed();
        if adapter.GetDesc(&mut about) < 0 {
            return None;
        }
        if known.is_none_or(|(of, _)| of != about.luid) {
            *known = Some((about.luid, find(about.vendor, about.device)));
        }
        let card = known.and_then(|(_, card)| card)?;
        let whole = number(card, "mem_info_gtt_total").filter(|&whole| whole != 0)?;
        Some([number(card, "mem_info_gtt_used")?, whole])
    }
    /// None too if there are two of the same kind
    fn find(vendor: u32, device: u32) -> Option<u32> {
        const AMD: u32 = 0x1002;
        let is_it = |&card: &u32| number(card, "vendor") == Some(vendor.into()) && number(card, "device") == Some(device.into());
        let mut all = (0..16).filter(is_it);
        let first = all.next().filter(|_| vendor == AMD)?;
        all.next().is_none().then_some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_large_when_there_is_little() {
        let of = |used, free| Sample { used, budget: 100, free: free * MB, is_shared: false }.largest();
        assert_eq!([of(50, 4000), of(72, 4000), of(82, 4000), of(0, 1000), of(0, 600)], [None, Some(1024), Some(512), Some(1024), Some(512)]);
        assert_eq!(Sample::UNKNOWN.largest(), None);
        assert_eq!([smaller([4096, 2048], 13, 1024), smaller([2048, 12], 12, 512), smaller([1024, 1024], 1, 512), smaller([512, 512], 10, 512)], [2, 0, 0, 0]);
    }
    #[test]
    fn what_is_seen_sharply_stays() {
        assert!(is_material(b"ACT/act_stalker_1") && is_material(b"wpn\\wpn_ak74"));
        for name in ["wpn\\wpn_scope_1", "ui\\pda", "act\\a$b", "act\\a#small", "wall\\brick", "wpn\\collimator"] {
            assert!(!is_material(name.as_bytes()), "{name}");
        }
    }
}
