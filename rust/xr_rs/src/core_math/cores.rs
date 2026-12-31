//! What Windows says about the cores of the processor, summed up, and the choice of the ones that are best for a game.
//! From `cpu_topology.h`.

/// `GROUP_AFFINITY` of a core or a cache: the logical processors that belong to it, one bit each.
#[derive(Clone, Copy, Debug)]
pub struct Processors {
    pub mask: u64,
    pub group: u32,
    /// Which core or cache
    pub owner: u32,
}

/// `HybridDetect::PROCESSOR_INFO`
#[derive(Clone, Copy, Debug)]
pub struct Info<'a> {
    /// `efficiencyClass` of each core: higher is faster
    pub classes: &'a [u8],
    pub cores: &'a [Processors],
    /// Size of each cache of the third level
    pub cache_sizes: &'a [u32],
    pub caches: &'a [Processors],
}

/// `_processor_topology_info`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub cores_available: u32,
    pub cpu_sets_available: u32,
    pub l3_available: u32,
    pub intel_hybrid: u32,
    pub intel_core_classes_available: u32,
    pub asymmetric_l3: u32,

    pub groups: u32,
    pub cores: u32,
    pub threads: u32,
    pub fast_cores: u32,
    pub fast_threads: u32,
    pub slow_cores: u32,
    pub slow_threads: u32,
    pub l3_caches: u32,
    pub min_l3_bytes: u32,
    pub max_l3_bytes: u32,
}

/// `SummarizeTopology`. A list that Windows did not give is empty.
pub fn summary(info: &Info, knows_cpu_sets: bool, is_intel_hybrid: bool) -> Summary {
    let mut to = Summary {
        cores_available: !info.classes.is_empty() as u32,
        cpu_sets_available: knows_cpu_sets as u32,
        l3_available: !info.cache_sizes.is_empty() as u32,
        intel_hybrid: is_intel_hybrid as u32,
        ..Default::default()
    };
    if to.cores_available != 0 {
        to.cores = info.classes.len() as u32;
        let mut groups: Vec<u32> = info.cores.iter().map(|p| p.group).collect();
        groups.sort_unstable();
        groups.dedup();
        to.groups = groups.len() as u32;
        to.threads = info.cores.iter().map(|p| p.mask.count_ones()).sum();
        let fastest = fastest(info);
        // All alike says nothing about which kind they are.
        if to.intel_hybrid != 0 && info.classes.iter().any(|&c| c != fastest) {
            to.intel_core_classes_available = 1;
            to.fast_cores = info.classes.iter().filter(|&&c| c == fastest).count() as u32;
            to.slow_cores = to.cores - to.fast_cores;
            to.fast_threads =
                info.cores.iter().filter(|p| info.classes[p.owner as usize] == fastest).map(|p| p.mask.count_ones()).sum();
            to.slow_threads = to.threads - to.fast_threads;
        }
    }
    if to.l3_available != 0 {
        to.l3_caches = info.cache_sizes.len() as u32;
        to.min_l3_bytes = info.cache_sizes.iter().copied().min().unwrap_or(0);
        to.max_l3_bytes = info.cache_sizes.iter().copied().max().unwrap_or(0);
        to.asymmetric_l3 = (to.min_l3_bytes != to.max_l3_bytes) as u32;
    }
    to
}

fn fastest(info: &Info) -> u8 {
    info.classes.iter().copied().max().unwrap_or(0)
}

/// `AffinitySelection`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    NoPreference,
    IntelPerformance,
    AmdLargeL3,
    TopologyUnavailable,
    MultipleGroups,
    IntelClassesUnknown,
    CacheTopologyIncomplete,
    NoAllowedPreferredProcessors,
}

/// `IsAmdX3d`: a cache of another size alone does not say that it is a stacked one, so the name has to as well.
pub fn is_x3d(vendor: &[u8], model: &[u8]) -> bool {
    vendor.starts_with(b"AuthenticAMD") && model.windows(3).any(|w| w.eq_ignore_ascii_case(b"x3d"))
}

/// `SelectAffinity`: the processors to use, out of the ones that are `allowed`. All of them if nothing is better.
pub fn choose(info: &Info, about: &Summary, is_x3d: bool, group: u32, allowed: u64) -> (Choice, u64) {
    let of_group = |list: &[Processors], wanted: &dyn Fn(&Processors) -> bool| {
        list.iter().filter(|p| p.group == group && wanted(p)).fold(0, |mask, p| mask | p.mask)
    };
    if about.cores_available == 0 {
        return (Choice::TopologyUnavailable, allowed);
    }
    if about.groups != 1 {
        return (Choice::MultipleGroups, allowed);
    }
    let known = of_group(info.cores, &|_| true);
    if allowed == 0 || allowed & !known != 0 {
        return (Choice::TopologyUnavailable, allowed);
    }

    let (choice, best) = if about.intel_hybrid != 0 {
        if about.intel_core_classes_available == 0 {
            return (Choice::IntelClassesUnknown, allowed);
        }
        let fastest = fastest(info);
        (Choice::IntelPerformance, of_group(info.cores, &|p| info.classes[p.owner as usize] == fastest))
    } else if is_x3d {
        if about.l3_available == 0 {
            return (Choice::CacheTopologyIncomplete, allowed);
        }
        if about.asymmetric_l3 == 0 {
            return (Choice::NoPreference, allowed);
        }
        // Each processor must have exactly one cache, or the sizes say nothing.
        let mut cached = 0;
        for p in info.caches.iter().filter(|p| p.group == group) {
            if cached & p.mask != 0 {
                return (Choice::CacheTopologyIncomplete, allowed);
            }
            cached |= p.mask;
        }
        if cached != known {
            return (Choice::CacheTopologyIncomplete, allowed);
        }
        let largest = about.max_l3_bytes;
        (Choice::AmdLargeL3, of_group(info.caches, &|p| info.cache_sizes[p.owner as usize] == largest))
    } else {
        return (Choice::NoPreference, allowed);
    };
    match best & allowed {
        0 => (Choice::NoAllowedPreferredProcessors, allowed),
        mask => (choice, mask),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn each(masks: &[u64]) -> Vec<Processors> {
        masks.iter().enumerate().map(|(i, &mask)| Processors { mask, group: 0, owner: i as u32 }).collect()
    }

    #[test]
    fn fast_cores_of_a_hybrid() {
        let cores = each(&[0b11, 0b1100, 0b1_0000, 0b10_0000]);
        let info = Info { classes: &[1, 1, 0, 0], cores: &cores, cache_sizes: &[], caches: &[] };
        let about = summary(&info, true, true);
        assert_eq!((about.fast_cores, about.fast_threads, about.slow_threads), (2, 4, 2));
        assert_eq!(choose(&info, &about, false, 0, 0b11_1111), (Choice::IntelPerformance, 0b1111));
        assert_eq!(choose(&info, &about, false, 0, 0b11_0000), (Choice::NoAllowedPreferredProcessors, 0b11_0000));
    }

    #[test]
    fn large_cache_of_an_x3d() {
        let (cores, caches) = (each(&[0b11, 0b1100]), each(&[0b11, 0b1100]));
        let info = Info { classes: &[0, 0], cores: &cores, cache_sizes: &[96 << 20, 32 << 20], caches: &caches };
        let about = summary(&info, true, false);
        let x3d = is_x3d(b"AuthenticAMD", b"AMD Ryzen 9 7950X3D 16-Core");
        assert_eq!(choose(&info, &about, x3d, 0, 0b1111), (Choice::AmdLargeL3, 0b11));
        assert_eq!(choose(&info, &about, false, 0, 0b1111), (Choice::NoPreference, 0b1111));
        assert!(!is_x3d(b"AuthenticAMD", b"AMD Ryzen 9 7950X"));
    }
}
