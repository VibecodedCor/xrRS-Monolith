//! What the processor can do, what it is made of, and which of its cores the game stays on. From `cpuid.cpp`,
//! `_initialize_cpu` and `cpu_topology.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::engine_core::say::say;
use super::cores::{self, Choice, Info, Processors, Summary};
use crate::windows_api as api;
use core::ffi::c_void;
use std::sync::{Mutex, PoisonError};

pub const MMX: u32 = 0x1;
pub const SSE: u32 = 0x2;
pub const SSE2: u32 = 0x4;
pub const AMD_3DNOW: u32 = 0x8;
pub const SSE3: u32 = 0x10;
pub const SSSE3: u32 = 0x20;
pub const SSE4_1: u32 = 0x40;
pub const SSE4_2: u32 = 0x80;
pub const HYPER_THREADING: u32 = 0x200;

/// In the order of the log
const NAMES: [(u32, &str); 9] = [
    (MMX, "MMX"),
    (AMD_3DNOW, "3DNow!"),
    (SSE, "SSE"),
    (SSE2, "SSE2"),
    (SSE3, "SSE3"),
    (SSSE3, "SSSE3"),
    (SSE4_1, "SSE4.1"),
    (SSE4_2, "SSE4.2"),
    (HYPER_THREADING, "HTT"),
];

/// What it says about itself
#[derive(Clone, Debug, Default, PartialEq)]
struct Named {
    vendor: Vec<u8>,
    model: Vec<u8>,
    family: u32,
    number: u32,
    stepping: u32,
    features: u32,
    /// Intel's, with fast and slow cores
    is_hybrid: bool,
}

impl Named {
    /// `ask`: eax, ebx, ecx and edx of a leaf
    fn read(ask: impl Fn(u32) -> [u32; 4]) -> Self {
        let text = |parts: &[u32]| -> Vec<u8> { parts.iter().flat_map(|p| p.to_le_bytes()).take_while(|&c| c != 0).collect() };
        let [last, b, c, d] = ask(0);
        let mut to = Named { vendor: text(&[b, d, c]), ..Default::default() };
        let mut has = |is: bool, what: u32| to.features |= if is { what } else { 0 };
        if last >= 1 {
            let [version, _, c, d] = ask(1);
            has(d >> 23 & 1 != 0, MMX);
            has(d >> 25 & 1 != 0, SSE);
            has(d >> 26 & 1 != 0, SSE2);
            has(c & 1 != 0, SSE3);
            has(c >> 9 & 1 != 0, SSSE3);
            has(c >> 19 & 1 != 0, SSE4_1);
            has(c >> 20 & 1 != 0, SSE4_2);
            [to.family, to.number, to.stepping] = [version >> 8 & 15, version >> 4 & 15, version & 15];
        }
        to.is_hybrid = to.is_intel() && last >= 7 && ask(7)[3] >> 15 & 1 != 0;
        let last = ask(0x8000_0000)[0];
        if last >= 0x8000_0001 && to.is_amd() && ask(0x8000_0001)[3] >> 31 != 0 {
            to.features |= AMD_3DNOW;
        }
        if last >= 0x8000_0004 {
            to.model = text(&[0x8000_0002, 0x8000_0003, 0x8000_0004].map(&ask).concat());
        }
        to
    }

    fn is_intel(&self) -> bool {
        self.vendor == b"GenuineIntel"
    }

    fn is_amd(&self) -> bool {
        self.vendor == b"AuthenticAMD"
    }
}

/// An error of Windows
type Failure = u32;
const INVALID_DATA: Failure = 13;
const GENERAL_FAILURE: Failure = 31;
const BUFFER_TOO_SMALL: Failure = 122;
const NOT_FOUND: Failure = 1168;

fn last_error() -> Failure {
    match unsafe { api::GetLastError() } {
        0 => GENERAL_FAILURE,
        error => error,
    }
}

/// The records of one of the lists of Windows. `ask` gets room and its size in bytes, which it changes to what there is.
fn list(ask: impl Fn(*mut c_void, &mut u32) -> bool) -> Result<Vec<u8>, Failure> {
    let mut size = 0;
    let mut there = Vec::new();
    // Processors may come and go between two questions.
    for _ in 0..4 {
        let mut room = vec![0u64; (size as usize).div_ceil(8)];
        let mut given = size;
        if ask(if size == 0 { core::ptr::null_mut() } else { room.as_mut_ptr().cast() }, &mut given) {
            if given == 0 {
                return Err(NOT_FOUND);
            }
            if size != 0 {
                if given > size {
                    return Err(INVALID_DATA);
                }
                there.extend(room.iter().flat_map(|r| r.to_ne_bytes()).take(given as usize));
                return Ok(there);
            }
        } else {
            let error = last_error();
            if error != BUFFER_TOO_SMALL || (size != 0 && given <= size) {
                return Err(error);
            }
            if given == 0 {
                return Err(NOT_FOUND);
            }
        }
        size = given;
    }
    Err(BUFFER_TOO_SMALL)
}

/// One of them, with its eight bytes of size and kind
struct Record<'a>(&'a [u8]);

impl Record<'_> {
    fn number<const N: usize>(&self, at: usize) -> Option<u64> {
        let bytes = self.0.get(at..at + N)?;
        Some(bytes.iter().rev().fold(0, |n, &b| n << 8 | u64::from(b)))
    }
    fn byte(&self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }

    /// `GROUP_AFFINITY`, `count` times
    fn processors(&self, at: usize, count: u64, owner: usize) -> Option<Vec<Processors>> {
        (0..count as usize)
            .map(|i| {
                let at = at + i * 16;
                self.0.get(at..at + 16)?;
                let mask = self.number::<8>(at).filter(|&mask| mask != 0)?;
                Some(Processors { mask, group: self.number::<2>(at + 8)? as u32, owner: owner as u32 })
            })
            .collect()
    }
}

/// `size_at`: where a record has its size. None if one of them is wrong.
fn records(all: &[u8], size_at: usize) -> Option<Vec<Record<'_>>> {
    let mut to = Vec::new();
    let mut rest = all;
    while !rest.is_empty() {
        let size = Record(rest).number::<4>(size_at)? as usize;
        if size < 8 || size % 8 != 0 || size > rest.len() {
            return None;
        }
        let (record, after) = rest.split_at(size);
        to.push(Record(record));
        rest = after;
    }
    Some(to)
}

/// What Windows knows about the processor
#[derive(Debug)]
struct Parts {
    classes: Vec<u8>,
    cores: Vec<Processors>,
    cache_sizes: Vec<u32>,
    caches: Vec<Processors>,
    cpu_sets: u32,
    /// What went wrong with the cores, the caches and the sets
    failures: [Option<Failure>; 3],
}

impl Parts {
    /// `RelationProcessorCore`
    fn read_cores(all: &[u8]) -> Option<(Vec<u8>, Vec<Processors>)> {
        let (mut classes, mut cores) = (Vec::new(), Vec::new());
        for r in records(all, 4)?.iter().filter(|r| r.number::<4>(0) == Some(0)) {
            let count = r.number::<2>(30).filter(|&count| count != 0)?;
            cores.extend(r.processors(32, count, classes.len())?);
            classes.push(r.byte(9)?);
        }
        Some((classes, cores))
    }

    /// `RelationCache`: those of the third level
    fn read_caches(all: &[u8]) -> Option<(Vec<u32>, Vec<Processors>)> {
        let (mut sizes, mut caches) = (Vec::new(), Vec::new());
        for r in records(all, 4)?.iter().filter(|r| r.number::<4>(0) == Some(2)) {
            // Windows did not write the number of groups in the beginning: 0 is one.
            let count = r.number::<2>(38)?.max(1);
            r.0.get(40..40 + count as usize * 16)?;
            const UNIFIED: u64 = 0;
            if r.byte(8) != Some(3) || r.number::<4>(16) != Some(UNIFIED) {
                continue;
            }
            let size = r.number::<4>(12).filter(|&size| size != 0)?;
            caches.extend(r.processors(40, count, sizes.len())?);
            sizes.push(size as u32);
        }
        Some((sizes, caches))
    }

    fn count_sets(all: &[u8]) -> Option<u32> {
        let mut count = 0;
        for r in records(all, 0)?.iter().filter(|r| r.number::<4>(4) == Some(0)) {
            if r.byte(18).is_none() || r.byte(14)? >= 64 {
                return None;
            }
            count += 1;
        }
        Some(count)
    }

    fn read() -> Self {
        fn about<T: Default>(list: Result<Vec<u8>, Failure>, read: impl Fn(&[u8]) -> Option<T>) -> (T, Option<Failure>) {
            match list.and_then(|all| read(&all).ok_or(INVALID_DATA)) {
                Ok(it) => (it, None),
                Err(failure) => (T::default(), Some(failure)),
            }
        }
        let related = |kind: u32| list(|to, size| unsafe { api::GetLogicalProcessorInformationEx(kind, to, size) != 0 });
        let sets = list(|to, size| unsafe { api::GetSystemCpuSetInformation(to, *size, size, api::GetCurrentProcess(), 0) != 0 });
        let ((classes, cores), no_cores) = about(related(0), Self::read_cores);
        let ((cache_sizes, caches), no_caches) = about(related(2), Self::read_caches);
        let (cpu_sets, no_sets) = about(sets, Self::count_sets);
        Parts { classes, cores, cache_sizes, caches, cpu_sets, failures: [no_cores, no_caches, no_sets] }
    }

    fn info(&self) -> Info<'_> {
        Info { classes: &self.classes, cores: &self.cores, cache_sizes: &self.cache_sizes, caches: &self.caches }
    }
}

struct Processor {
    named: Named,
    parts: Parts,
    about: Summary,
}

/// Tells the log
struct Log<'a>(&'a dyn Fn(&[u8]));

impl Log<'_> {
    fn say(&self, text: impl AsRef<[u8]>) {
        (self.0)(text.as_ref());
    }
}

impl Processor {
    fn read(ask: impl Fn(u32) -> [u32; 4]) -> Self {
        let mut named = Named::read(ask);
        let parts = Parts::read();
        let about = cores::summary(&parts.info(), parts.cpu_sets != 0, named.is_hybrid);
        if about.threads != about.cores {
            named.features |= HYPER_THREADING;
        }
        Processor { named, parts, about }
    }

    fn describe(&self, clocks_per_second: u64, clock_overhead: u32, log: &Log) {
        let n = &self.named;
        let mut line = b"* Detected CPU: ".to_vec();
        line.extend(&n.model);
        line.extend(b" [");
        line.extend(&n.vendor);
        line.extend(
            format!(
                "], F{}/M{}/S{}, {:.2} mhz, {clock_overhead}-clk 'rdtsc'",
                n.family,
                n.number,
                n.stepping,
                (clocks_per_second / 1_000_000) as f32
            )
            .into_bytes(),
        );
        log.say(line);
        let features = self.named.features;
        let names = NAMES.iter().filter(|(bit, _)| features & bit != 0).fold(String::from("RDTSC"), |all, (_, name)| all + ", " + name);
        log.say(format!("* CPU features: {names}"));
        log.say(format!("* CPU cores/threads: {}/{}\n", self.about.cores, self.about.threads));
        self.describe_parts(log);
    }

    fn describe_parts(&self, log: &Log) {
        let (parts, about) = (&self.parts, &self.about);
        let [no_cores, no_caches, no_sets] = parts.failures;
        // Why there is nothing to tell
        let nothing = |what: &str, none: &str, failure: Option<Failure>| match failure {
            None => log.say(format!("* CPU {what}: {none} reported by Windows")),
            Some(error) => log.say(format!("* CPU {what}: unavailable (Windows error {error})")),
        };
        if about.cores_available != 0 {
            log.say(format!(
                "* CPU topology (Windows-visible): {} cores / {} logical processors, {} processor groups",
                about.cores, about.threads, about.groups
            ));
            let mut classes = parts.classes.clone();
            classes.sort_unstable();
            classes.dedup();
            for class in classes {
                let cores = parts.classes.iter().filter(|&&c| c == class).count();
                let threads: u32 =
                    parts.cores.iter().filter(|p| parts.classes[p.owner as usize] == class).map(|p| p.mask.count_ones()).sum();
                log.say(format!("* CPU efficiency class {class}: {cores} cores / {threads} logical processors"));
            }
        } else {
            nothing("topology", "no physical cores", no_cores);
        }
        if self.named.is_intel() {
            log.say(format!("* CPU Intel hybrid capability: {}", if about.intel_hybrid != 0 { "yes" } else { "no" }));
            log.say(if about.intel_core_classes_available != 0 {
                format!(
                    "* CPU Intel P/E estimate (Windows efficiency classes): P {} cores / {} threads, E {} cores / {} threads",
                    about.fast_cores, about.fast_threads, about.slow_cores, about.slow_threads
                )
            } else {
                "* CPU Intel P/E classification: unknown (distinct hybrid core classes unavailable)".into()
            });
        }
        if about.cpu_sets_available != 0 {
            log.say(format!("* CPU sets (Windows-visible): {}", parts.cpu_sets));
        } else {
            nothing("sets", "none", no_sets);
        }
        if about.l3_available == 0 {
            nothing("L3 topology", "no shared L3 caches", no_caches);
            return;
        }
        let asymmetric = about.asymmetric_l3 != 0;
        log.say(format!(
            "* CPU L3 topology: {} shared caches, {} sizes ({}..{} KiB)",
            about.l3_caches,
            if asymmetric { "asymmetric" } else { "uniform" },
            about.min_l3_bytes / 1024,
            about.max_l3_bytes / 1024
        ));
        for p in &parts.caches {
            let size = parts.cache_sizes[p.owner as usize];
            log.say(format!(
                "* CPU L3[{}]: {} KiB shared, group {} mask 0x{:016X} ({} logical processors){}",
                p.owner,
                size / 1024,
                p.group,
                p.mask,
                p.mask.count_ones(),
                if asymmetric && size == about.max_l3_bytes { " [larger-cache group]" } else { "" }
            ));
        }
        if self.named.is_amd() && asymmetric {
            log.say("* CPU AMD asymmetric L3 detected; cache sizes alone do not confirm 3D V-Cache");
        }
    }

    /// Keeps the whole game on the cores that are best for it, out of those it may use. Windows' "sets" are only a wish, so this is
    /// the mask of the process, which also holds for the threads that there already are.
    fn choose_cores(&self, log: &Log) {
        let unchanged = |why: String| log.say(format!("* CPU affinity: unchanged ({why})"));
        // One mask cannot name processors of several groups.
        let groups = unsafe { api::GetActiveProcessorGroupCount() };
        if groups != 1 {
            return unchanged(format!("automatic hard affinity requires one processor group; Windows reports {groups}"));
        }
        let (mut process, mut system) = (0, 0);
        if unsafe { api::GetProcessAffinityMask(api::GetCurrentProcess(), &mut process, &mut system) } == 0 {
            return unchanged(format!("cannot query process mask, Windows error {}", unsafe { api::GetLastError() }));
        }
        let allowed = (process & system) as u64;
        if allowed == 0 {
            return unchanged("no usable process mask reported by Windows".into());
        }
        let is_x3d = cores::is_x3d(&self.named.vendor, &self.named.model);
        let (choice, mask) = cores::choose(&self.parts.info(), &self.about, is_x3d, 0, allowed);
        let policy = match choice {
            Choice::IntelPerformance => "Intel P-cores (Windows efficiency classes)",
            Choice::AmdLargeL3 => "AMD X3D larger-L3 cores",
            _ => {
                let why = match choice {
                    Choice::TopologyUnavailable => "processor topology unavailable or does not cover the allowed mask",
                    Choice::MultipleGroups => "multiple processor groups are not supported for automatic hard affinity",
                    Choice::IntelClassesUnknown => "Intel P/E classes unknown",
                    Choice::CacheTopologyIncomplete => "X3D cache topology unavailable or incomplete",
                    Choice::NoAllowedPreferredProcessors => "existing process restrictions permit no preferred cores",
                    _ => "no core exclusions needed",
                };
                return log.say(format!(
                    "* CPU affinity: unchanged ({why}), mask 0x{allowed:016X} ({} logical processors)",
                    allowed.count_ones()
                ));
            }
        };
        if mask != allowed && unsafe { api::SetProcessAffinityMask(api::GetCurrentProcess(), mask as usize) } == 0 {
            return unchanged(format!("cannot apply {policy}, Windows error {}", last_error()));
        }
        log.say(format!(
            "* CPU affinity: {policy}{}, mask 0x{allowed:016X} -> 0x{mask:016X} ({} of {} logical processors)",
            if mask == allowed { " already selected" } else { " selected" },
            mask.count_ones(),
            allowed.count_ones()
        ));
    }
}

/// Eax, ebx, ecx and edx of a leaf
#[cfg(windows)]
fn ask(leaf: u32) -> [u32; 4] {
    let r = core::arch::x86_64::__cpuid_count(leaf, 0);
    [r.eax, r.ebx, r.ecx, r.edx]
}
#[cfg(not(windows))]
fn ask(leaf: u32) -> [u32; 4] {
    let mut to = [0; 4];
    let of_rig: unsafe extern "C" fn(u32, *mut [u32; 4]) = unsafe { core::mem::transmute(api::stand_in("rig_cpuid\0")) };
    unsafe { of_rig(leaf, &mut to) };
    to
}

static OURS: Mutex<Option<Processor>> = Mutex::new(None);

/// Reads it if nobody has yet.
fn ours<T>(work: impl FnOnce(&Processor) -> T) -> T {
    work(OURS.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| Processor::read(ask)))
}

/// Reads it. How many threads run at once
pub fn threads() -> u32 {
    *OURS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    ours(|it| it.about.threads)
}

/// Tells the log about it.
pub fn describe(clocks_per_second: u64, clock_overhead: u32) {
    ours(|it| it.describe(clocks_per_second, clock_overhead, &Log(&|text| say(text))));
}

/// Has the game stay on the cores that suit it best.
pub fn choose_cores() {
    ours(|it| it.choose_cores(&Log(&|text| say(text))));
}

/// For the rig `rules`
#[cfg(any(not(windows), feature = "rigs"))]
mod rig {
    use super::*;
    type Say = unsafe extern "C" fn(*const core::ffi::c_char);

    fn told<T>(say: Say, work: impl FnOnce(&Log) -> T) -> T {
        work(&Log(&|text| unsafe { say([text, b"\0"].concat().as_ptr().cast()) }))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says_about_itself() {
        let word = |t: &[u8; 4]| u32::from_le_bytes(*t);
        let amd = |leaf| match leaf {
            0 => [7, word(b"Auth"), word(b"cAMD"), word(b"enti")],
            1 => [0x0a6_0f12, 0, 1 << 20 | 1, 1 << 25],
            7 => [0, 0, 0, 1 << 15],
            0x8000_0000 => [0x8000_0004, 0, 0, 0],
            0x8000_0002 => [word(b"AMD "), word(b"Ryze"), word(b"n\0\0\0"), 0],
            0x8000_0001 => [0, 0, 0, 1 << 31],
            _ => [0; 4],
        };
        let n = Named::read(amd);
        assert_eq!((&n.vendor[..], &n.model[..]), (&b"AuthenticAMD"[..], &b"AMD Ryzen"[..]));
        assert_eq!((n.family, n.number, n.stepping, n.is_hybrid), (15, 1, 2, false));
        assert_eq!(n.features, SSE | SSE3 | SSE4_2 | AMD_3DNOW);
    }

    #[test]
    fn records_of_windows() {
        let mut core = vec![0u8; 48];
        (core[4], core[9], core[30], core[32], core[40]) = (48, 1, 1, 0b11, 2);
        assert_eq!(Parts::read_cores(&core).unwrap().0, [1]);
        let of = |all: &[u8]| Parts::read_cores(all).map(|(_, p)| p.iter().map(|p| (p.mask, p.group)).collect::<Vec<_>>());
        assert_eq!(of(&core), Some(vec![(3, 2)]));
        assert_eq!(of(&core[..40]), None, "cut short");
        core[30] = 2;
        assert_eq!(of(&core), None, "more groups than there is room for");
        let mut cache = vec![0u8; 56];
        (cache[0], cache[4], cache[8], cache[14], cache[40]) = (2, 56, 3, 32, 0xff);
        assert_eq!(Parts::read_caches(&cache).unwrap().0, [32 << 16]);
        cache[8] = 2;
        assert!(Parts::read_caches(&cache).unwrap().0.is_empty(), "the second level");
    }
}
