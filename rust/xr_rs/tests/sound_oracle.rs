//! Repeats in Rust what the engine's own C++ did on generated input and
//! compares every number bit for bit.
//!
//! `oracle/sound/sample.bin` is a small recording that is always checked. Set
//! `XR_SOUND_ORACLE` to another recording to check that one instead; see
//! `oracle/sound/README.md`.

use xr_rs::sound::{find, load_library, Params};

struct Rec<'a>(&'a [u8]);

impl<'a> Rec<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    fn blob(&mut self) -> &'a [u8] {
        let n = self.u32() as usize;
        self.bytes(n)
    }
    fn env(&mut self) -> [u32; 25] {
        std::array::from_fn(|_| self.u32())
    }
}

/// Same order as `fields` in `oracle/sound/main.cpp`.
fn bits(p: &Params) -> [u32; 25] {
    let f = f32::to_bits;
    [
        p.environment, f(p.room), f(p.room_hf), f(p.room_lf), f(p.room_rolloff_factor), f(p.decay_time),
        f(p.decay_hf_ratio), f(p.decay_lf_ratio), p.decay_hf_limit as u32, f(p.reflections), f(p.reflections_delay),
        f(p.reflections_pan), f(p.echo_time), f(p.echo_depth), f(p.reverb_pan), f(p.reverb), f(p.reverb_delay),
        f(p.environment_size), f(p.environment_diffusion), f(p.air_absorption_hf), f(p.modulation_time),
        f(p.modulation_depth), f(p.density), f(p.hf_reference), f(p.lf_reference),
    ]
}

fn params(b: [u32; 25]) -> Params {
    let f = |i: usize| f32::from_bits(b[i]);
    Params {
        environment: b[0], room: f(1), room_hf: f(2), room_lf: f(3), room_rolloff_factor: f(4), decay_time: f(5),
        decay_hf_ratio: f(6), decay_lf_ratio: f(7), decay_hf_limit: b[8] as i32, reflections: f(9),
        reflections_delay: f(10), reflections_pan: f(11), echo_time: f(12), echo_depth: f(13), reverb_pan: f(14),
        reverb: f(15), reverb_delay: f(16), environment_size: f(17), environment_diffusion: f(18),
        air_absorption_hf: f(19), modulation_time: f(20), modulation_depth: f(21), density: f(22),
        hf_reference: f(23), lf_reference: f(24),
    }
}

#[derive(Default, Debug)]
struct Tally {
    numbers: u64,
    differ: u64,
    /// Both sides are NaN, with different bits.
    nan_bits_differ: u64,
}

impl Tally {
    fn check(&mut self, what: &str, cpp: &[u32; 25], rust: &[u32; 25]) {
        for i in 0..25 {
            self.numbers += 1;
            if cpp[i] == rust[i] {
                continue;
            }
            let nan = |b: u32| i != 0 && i != 8 && f32::from_bits(b).is_nan();
            if nan(cpp[i]) && nan(rust[i]) {
                self.nan_bits_differ += 1;
            } else {
                self.differ += 1;
                if self.differ <= 10 {
                    println!("{what}, number {i}: C++ {:08x}, Rust {:08x}", cpp[i], rust[i]);
                }
            }
        }
    }
}

#[test]
fn same_as_the_engine() {
    let path = std::env::var("XR_SOUND_ORACLE")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/oracle/sound/sample.bin").into());
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut r = Rec(&data);

    let mut values = Tally::default();
    let mut blends = Tally::default();
    // Per kind of file: valid, damaged, real.
    let (mut files, mut declined) = ([0u32; 3], [0u32; 3]);
    let (mut crashed, mut bad, mut envs, mut lookups, mut blend_calls) = (0u32, 0u32, 0u32, 0u32, 0u32);
    loop {
        match r.bytes(1)[0] {
            b'D' => {
                let mut p = Params::default();
                values.check("default", &r.env(), &bits(&p));
                p.set_identity();
                values.check("identity", &r.env(), &bits(&p));
            }
            b'L' => {
                let kind = r.u32() as usize;
                let rust = load_library(r.blob());
                files[kind] += 1;
                declined[kind] += rust.is_err() as u32;
                if r.u32() == 0 {
                    // The C++ crashed on this file: Rust must not claim to have read it.
                    crashed += 1;
                    bad += rust.is_ok() as u32;
                    continue;
                }
                let count = r.u32() as usize;
                if let Ok(lib) = &rust {
                    if lib.len() != count {
                        println!("C++ read {count} environments, Rust {}", lib.len());
                        bad += 1;
                    }
                }
                for i in 0..count {
                    let (version, name, env) = (r.u32(), r.blob(), r.env());
                    if let Some(e) = rust.as_ref().ok().and_then(|l| l.get(i)) {
                        envs += 1;
                        bad += (e.version != version || e.name != name) as u32;
                        values.check("load", &env, &bits(&e.params));
                    }
                }
                for _ in 0..r.u32() {
                    let (name, id) = (r.blob(), r.u32() as i32);
                    if let Ok(lib) = &rust {
                        lookups += 1;
                        bad += (find(lib, name).map_or(-1, |i| i as i32) != id) as u32;
                    }
                }
            }
            b'B' => {
                let alias = r.u32() != 0;
                let f = f32::from_bits(r.u32());
                let (mut t, a, b) = (params(r.env()), params(r.env()), params(r.env()));
                let a = if alias { t } else { a };
                t.lerp(&a, &b, f);
                blends.check("lerp", &r.env(), &bits(&t));
                blend_calls += 1;
            }
            b'E' => break,
            other => panic!("damaged recording: record type {other}"),
        }
    }
    println!("files [valid, damaged, real]: {files:?}, declined by Rust: {declined:?}, C++ crashed: {crashed}");
    println!("environments compared: {envs}, name lookups: {lookups}, wrong: {bad}");
    println!("loaded values: {values:?}");
    println!("lerp calls: {blend_calls}, {blends:?}");
    assert!(r.0.is_empty());
    assert_eq!((bad, values.differ, blends.differ), (0, 0, 0));
    assert_eq!((declined[0], declined[2]), (0, 0), "Rust declined a valid file");
}

#[test]
fn damaged_files_never_panic() {
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 16) as u32
    };
    let mut read = 0;
    for _ in 0..100_000 {
        let mut file: Vec<u8> = Vec::new();
        for id in 0..1 + rnd() % 3 {
            let mark = if rnd() % 8 == 0 { 1 << 31 } else { 0 };
            let len = rnd() % 130;
            let size = if rnd() % 4 == 0 { rnd() } else { len };
            file.extend((id | mark).to_le_bytes());
            file.extend(size.to_le_bytes());
            // Version 5 first, then random bytes with plenty of zeros.
            file.extend((0..len).map(|i| if i < 4 { (i == 0) as u8 * 5 } else { (rnd() as u8) >> (rnd() % 8) }));
        }
        file.truncate(file.len() - rnd() as usize % 5);
        read += load_library(&file).is_ok() as u32;
    }
    assert!(read > 1000, "only {read} files got through; the test is not testing much");
}
