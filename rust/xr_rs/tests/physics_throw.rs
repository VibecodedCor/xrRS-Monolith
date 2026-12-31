//! Checks the throw maths against results written by the engine's C++ code
//! (`oracle/physics/golden.txt`, see `oracle/physics/README.md`).
#![cfg(target_arch = "x86_64")]

use std::arch::asm;
use std::hint::black_box;
use xr_rs::physics::*;

const DEFAULT_MXCSR: u32 = 0x1f80;
/// Denormals flushed to zero, as on the engine's threads.
const ENGINE_MXCSR: u32 = 0x9fc0;

fn set_mxcsr(value: u32) {
    // SAFETY: only changes how this thread treats denormals; the callers put the default back.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &value, options(nostack, readonly)) };
}

fn same(a: u32, b: u32) -> bool {
    let nan = |x: u32| x & 0x7fff_ffff > 0x7f80_0000;
    a == b || (nan(a) && nan(b))
}

/// Same layout as the harness: velocity, time, tangents, distance, two directions.
#[inline(never)]
fn run(i: [f32; 5]) -> ([u8; 2], [f32; 13]) {
    let t = [i[0], i[1], i[2]];
    let mut out = [12345.0f32; 13];
    let mut v = t;
    transference_to_throw_vel(&mut v, i[3], i[4]);
    out[0..3].copy_from_slice(&v);
    out[3] = throw_min_vel_time(&t, i[4]);
    let mut n = [0u8; 2];
    if let Some(r) = transference_and_throw_vel_to_tg_a(&t, i[3], i[4]) {
        n[0] = r.count;
        out[4..6].copy_from_slice(&r.tg_a);
        out[6] = r.s;
    }
    let (c, d) = transference_and_throw_vel_to_throw_dir(&t, i[3], i[4]);
    n[1] = c;
    out[7..10].copy_from_slice(&d[0]);
    out[10..13].copy_from_slice(&d[1]);
    (n, out)
}

#[test]
fn matches_cpp_results() {
    let golden = include_str!("../oracle/physics/golden.txt");
    let mut cases = 0;
    let mut solutions = [0; 3];
    for line in golden.lines().filter(|l| !l.starts_with('#')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(w.len(), 21, "bad line: {line}");
        let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
        let input: [f32; 5] = std::array::from_fn(|k| f32::from_bits(hex(w[1 + k])));
        let want_n: [u8; 2] = std::array::from_fn(|k| w[6 + k].parse().unwrap());

        set_mxcsr(if w[0] == "1" { ENGINE_MXCSR } else { DEFAULT_MXCSR });
        let (n, out) = black_box(run(black_box(input)));
        set_mxcsr(DEFAULT_MXCSR);

        assert_eq!(n, want_n, "number of solutions: {line}");
        for k in 0..13 {
            let (got, want) = (out[k].to_bits(), hex(w[8 + k]));
            assert!(same(got, want), "output {k}: got {got:08x}, C++ {want:08x}: {line}");
        }
        solutions[n[0] as usize] += 1;
        cases += 1;
    }
    assert_eq!(cases, 800);
    assert!(solutions.iter().all(|&s| s > 0), "golden file misses a branch: {solutions:?}");
}

#[test]
fn unreachable_target_keeps_the_offset() {
    let far = [100.0, 0.0, 0.0];
    let (n, dir) = transference_and_throw_vel_to_throw_dir(&far, 1.0, 19.62);
    assert_eq!(n, 0);
    assert_eq!(dir, [far, far]);
}
