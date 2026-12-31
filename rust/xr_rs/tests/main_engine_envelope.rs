//! Compares the envelope port with results recorded from the engine's own C++
//! (`oracle/main_engine`). Set `XR_ENVELOPE_RESULTS` to a results file to compare more.

use xr_rs::main_engine::{Envelope, Error, Key};

struct Results<'a>(&'a [u8]);

impl<'a> Results<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        head
    }
    fn u8(&mut self) -> u8 {
        self.bytes(1)[0]
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
}

#[derive(Default, Debug)]
struct Tally {
    envelopes: u64,
    keys: u64,
    values: u64,
    declined: u64,
    nan_other_bits: u64,
    differ: u64,
}

fn key_bits(k: &Key) -> [u32; 10] {
    let [a, b, c, d] = k.param.map(f32::to_bits);
    [
        k.value.to_bits(),
        k.time.to_bits(),
        k.shape as u32,
        k.tension.to_bits(),
        k.continuity.to_bits(),
        k.bias.to_bits(),
        a,
        b,
        c,
        d,
    ]
}

fn compare(data: &[u8]) -> Tally {
    let mut r = Results(data);
    let mut n = Tally::default();
    while !r.0.is_empty() {
        let format = r.u8();
        let size = r.u32() as usize;
        let raw = r.bytes(size);
        let load = if format == 1 { Envelope::load_1 } else { Envelope::load_2 };
        let (env, used) = load(raw).unwrap();
        assert_eq!(used, size);
        // Every shorter input must be refused, without a panic.
        for cut in [0, size / 2, size - 1] {
            assert_eq!(load(&raw[..cut]), Err(Error::Truncated));
        }
        assert_eq!(env.behavior.map(|b| b as u32), [r.u32(), r.u32()]);
        let count = r.u32();
        assert_eq!(env.keys.len() as u32, count);
        n.envelopes += 1;
        for k in &env.keys {
            let mut want = [0u32; 10];
            for (i, w) in want.iter_mut().enumerate() {
                *w = if i == 2 { r.u8() as u32 } else { r.u32() };
            }
            assert_eq!(key_bits(k), want);
            n.keys += 1;
        }
        for _ in 0..r.u32() {
            let time = f32::from_bits(r.u32());
            let status = r.u8();
            let want = f32::from_bits(r.u32());
            let got = env.evaluate(time);
            let same = match (status, got) {
                (0, Ok(v)) => {
                    n.values += 1;
                    if v.is_nan() && want.is_nan() {
                        n.nan_other_bits += (v.to_bits() != want.to_bits()) as u64;
                        true
                    } else {
                        v.to_bits() == want.to_bits()
                    }
                }
                (1, Err(Error::PastLastKey)) | (2, Err(Error::NoConvergence)) => {
                    n.declined += 1;
                    true
                }
                _ => false,
            };
            if !same {
                n.differ += 1;
                if n.differ <= 5 {
                    eprintln!("t={time:?} C++ status {status} {want:?}, Rust {got:?}, {env:?}");
                }
            }
        }
    }
    n
}

#[test]
fn matches_recorded_cpp_results() {
    let n = compare(include_bytes!("../oracle/main_engine/golden.bin"));
    println!("{n:?}");
    assert_eq!((n.envelopes, n.values, n.declined, n.differ), (150, 2873, 127, 0));
}

#[test]
fn matches_extra_results_file() {
    let Some(path) = std::env::var_os("XR_ENVELOPE_RESULTS") else { return };
    let n = compare(&std::fs::read(path).unwrap());
    println!("{n:?}");
    assert_eq!(n.differ, 0);
}

#[test]
fn huge_key_count_is_refused() {
    let mut data = vec![0u8; 12];
    data[8..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(Envelope::load_1(&data), Err(Error::Truncated));
}
