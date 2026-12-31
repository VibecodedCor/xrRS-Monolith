//! Pieces of the main engine (`src/xrEngine`): animation envelopes.
//!
//! An envelope is a curve through time made of keys. Camera and object motions (`.anm`,
//! `.anms`) and post-process effects (`.ppe`) are sets of envelopes, evaluated every frame.
//!
//! A port of `evalEnvelope` and its helpers in `xrEngine/interp.cpp` and of
//! `CEnvelope::Load_1` / `Load_2` in `xrEngine/Envelope.cpp` and `envelope.h`. The order of the
//! float operations is the C++ order and the odd behaviour is kept, for example
//! [`range`] wrapping wrongly when the first key is not at time 0. Where the C++ would read
//! past its keys or never return, [`evaluate`] gives a usable value and an [`Error`]. The engine
//! gets here through [`crate::motion`].

/// Curve shape of a key (`SHAPE_*`). A key's shape describes the span that ends at it.
pub const SHAPE_TCB: u8 = 0;
pub const SHAPE_HERM: u8 = 1;
pub const SHAPE_BEZI: u8 = 2;
pub const SHAPE_LINE: u8 = 3;
pub const SHAPE_STEP: u8 = 4;
pub const SHAPE_BEZ2: u8 = 5;

/// What an envelope does before its first and after its last key (`BEH_*`).
pub const BEH_RESET: i32 = 0;
pub const BEH_CONSTANT: i32 = 1;
pub const BEH_REPEAT: i32 = 2;
pub const BEH_OSCILLATE: i32 = 3;
pub const BEH_OFFSET: i32 = 4;
pub const BEH_LINEAR: i32 = 5;

/// Inputs this port hands back to the C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data ends inside the envelope.
    Truncated,
    /// The time lies past the last key after wrapping: the C++ reads past its key list.
    PastLastKey,
    /// The search for a Bezier parameter stops making progress: the C++ never returns.
    NoConvergence,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Truncated => "envelope data is cut short",
            Error::PastLastKey => "time is past the last key",
            Error::NoConvergence => "Bezier time search does not converge",
        })
    }
}

impl std::error::Error for Error {}

/// One key (`st_Key`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Key {
    pub value: f32,
    pub time: f32,
    pub shape: u8,
    pub tension: f32,
    pub continuity: f32,
    pub bias: f32,
    pub param: [f32; 4],
}

/// A curve (`CEnvelope`).
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub keys: Vec<Key>,
    /// Behaviour before the first key and after the last one.
    pub behavior: [i32; 2],
}

impl Default for Envelope {
    fn default() -> Self {
        Envelope { keys: Vec::new(), behavior: [BEH_CONSTANT; 2] }
    }
}

/// The keys of an envelope, wherever they are.
pub trait Keys {
    fn count(&self) -> usize;
    fn key(&self, i: usize) -> Key;
    fn time(&self, i: usize) -> f32 {
        self.key(i).time
    }
}

impl Keys for [Key] {
    fn count(&self) -> usize {
        self.len()
    }
    fn key(&self, i: usize) -> Key {
        self[i]
    }
    fn time(&self, i: usize) -> f32 {
        self[i].time
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, tail) = self.0.split_first_chunk::<N>().ok_or(Error::Truncated)?;
        self.0 = tail;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    fn f32(&mut self) -> Result<f32, Error> {
        Ok(f32::from_le_bytes(self.take()?))
    }

    /// `IReader::r_float_q16(-32.f, 32.f)`
    fn q16(&mut self) -> Result<f32, Error> {
        let (min, max) = (-32.0f32, 32.0f32);
        Ok((self.u16()? as f32 * (max - min)) / 65535.0 + min)
    }
}

impl Envelope {
    /// `CEnvelope::Load_1`, the old uncompressed format (motion version 3). Returns the
    /// envelope and the number of bytes read.
    pub fn load_1(data: &[u8]) -> Result<(Envelope, usize), Error> {
        const KEY_SIZE: usize = 40;
        let mut r = Reader(data);
        let behavior = [r.u32()? as i32, r.u32()? as i32];
        let count = r.u32()? as usize;
        // Checked before anything is allocated for the keys.
        if r.0.len() / KEY_SIZE < count {
            return Err(Error::Truncated);
        }
        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            keys.push(Key {
                value: r.f32()?,
                time: r.f32()?,
                shape: r.u32()? as u8,
                tension: r.f32()?,
                continuity: r.f32()?,
                bias: r.f32()?,
                param: [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
            });
        }
        Ok((Envelope { keys, behavior }, data.len() - r.0.len()))
    }

    /// `CEnvelope::Load_2`, the current format. Returns the envelope and the number of bytes
    /// read.
    pub fn load_2(data: &[u8]) -> Result<(Envelope, usize), Error> {
        let mut r = Reader(data);
        let behavior = [r.u8()? as i32, r.u8()? as i32];
        let count = r.u16()?;
        let mut keys = Vec::new();
        for _ in 0..count {
            let mut k = Key { value: r.f32()?, time: r.f32()?, shape: r.u8()?, ..Key::default() };
            if k.shape != SHAPE_STEP {
                k.tension = r.q16()?;
                k.continuity = r.q16()?;
                k.bias = r.q16()?;
                for p in &mut k.param {
                    *p = r.q16()?;
                }
            }
            keys.push(k);
        }
        Ok((Envelope { keys, behavior }, data.len() - r.0.len()))
    }

    /// `CEnvelope::Evaluate`: the value of the curve at `time`.
    pub fn evaluate(&self, time: f32) -> Result<f32, Error> {
        match evaluate(&self.keys[..], self.behavior, time) {
            (_, Some(e)) => Err(e),
            (value, None) => Ok(value),
        }
    }
}

/// `evalEnvelope`: the value of the curve through `keys` at `time`. With an [`Error`] C++ has no
/// value; the one here is that of the last key, or of the nearest point the search came to.
pub fn evaluate(
    keys: &(impl Keys + ?Sized),
    behavior: [i32; 2],
    mut time: f32,
) -> (f32, Option<Error>) {
    let n = keys.count();
    match n {
        0 => return (0.0, None),
        1 => return (keys.key(0).value, None),
        _ => {}
    }
    let (start, end) = (keys.time(0), keys.time(n - 1));
    let mut offset = 0.0f32;

    let before = time < start;
    if before || time > end {
        let rise = || keys.key(n - 1).value - keys.key(0).value;
        match behavior[if before { 0 } else { 1 }] {
            BEH_RESET => return (0.0, None),
            BEH_CONSTANT => return (keys.key(if before { 0 } else { n - 1 }).value, None),
            BEH_REPEAT => time = range(time, start, end).0,
            BEH_OSCILLATE => {
                let (t, noff) = range(time, start, end);
                time = t;
                if noff % 2 != 0 {
                    time = end - start - time;
                }
            }
            BEH_OFFSET => {
                let (t, noff) = range(time, start, end);
                time = t;
                offset = noff as f32 * rise();
            }
            BEH_LINEAR if before => {
                let (first, second) = (keys.key(0), keys.key(1));
                let out = outgoing(None, &first, &second) / (second.time - start);
                return (out * (time - start) + first.value, None);
            }
            BEH_LINEAR => {
                let (last_but_one, last) = (keys.key(n - 2), keys.key(n - 1));
                let inc = incoming(&last_but_one, &last, None) / (end - last_but_one.time);
                return (inc * (time - end) + last.value, None);
            }
            _ => {}
        }
    }

    // The span being evaluated: the first key that is not before `time` ends it.
    let mut k = 0;
    while time > keys.time(k + 1) {
        k += 1;
        if k + 1 == n {
            return (keys.key(k).value + offset, Some(Error::PastLastKey));
        }
    }
    let (key0, key1) = (&keys.key(k), &keys.key(k + 1));
    if time == key0.time {
        return (key0.value + offset, None);
    } else if time == key1.time {
        return (key1.value + offset, None);
    }

    let t = (time - key0.time) / (key1.time - key0.time);
    let value = match key1.shape {
        SHAPE_TCB | SHAPE_BEZI | SHAPE_HERM => {
            let key0_p = k.checked_sub(1).map(|i| keys.key(i));
            let key1_n = (k + 2 < n).then(|| keys.key(k + 2));
            let out = outgoing(key0_p.as_ref(), key0, key1);
            let inc = incoming(key0, key1, key1_n.as_ref());
            let (h1, h2, h3, h4) = hermite(t);
            h1 * key0.value + h2 * key1.value + h3 * out + h4 * inc + offset
        }
        SHAPE_BEZ2 => {
            let (value, error) = bez2(key0, key1, time);
            return (value + offset, error);
        }
        SHAPE_LINE => key0.value + t * (key1.value - key0.value) + offset,
        SHAPE_STEP => key0.value + offset,
        _ => offset,
    };
    (value, None)
}

/// C++ `(int)` of a double: the "indefinite" value `i32::MIN` when it does not fit.
fn to_int(v: f64) -> i32 {
    if v > -2147483649.0 && v < 2147483648.0 {
        v as i32
    } else {
        i32::MIN
    }
}

/// Wraps `v` into `[lo, hi]` and counts the wavelengths between. As in the C++, the result is
/// only inside the interval when `lo` is a multiple of its length.
fn range(v: f32, lo: f32, hi: f32) -> (f32, i32) {
    let r = hi - lo;
    if r == 0.0 {
        return (lo, 0);
    }
    let v2 = lo + v - r * (v / r).floor();
    let n = to_int(((v2 - v) / r) as f64 + if v2 > v { 0.5 } else { -0.5 });
    (v2, n.wrapping_neg())
}

fn hermite(t: f32) -> (f32, f32, f32, f32) {
    let t2 = t * t;
    let t3 = t * t2;
    let h2 = 3.0 * t2 - t3 - t3;
    let h1 = 1.0 - h2;
    let h4 = t3 - t2;
    let h3 = h4 - t2 + t;
    (h1, h2, h3, h4)
}

fn bezier(x0: f32, x1: f32, x2: f32, x3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let c = 3.0 * (x1 - x0);
    let b = 3.0 * (x2 - x1) - c;
    let a = x3 - x0 - c - b;
    a * t3 + b * t2 + c * t + x0
}

/// Finds the `t` at which the Bezier curve through the time coordinates reaches `time`.
fn bez2_time(x0: f32, x1: f32, x2: f32, x3: f32, time: f32) -> (f32, Option<Error>) {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    loop {
        let t = t0 + (t1 - t0) * 0.5;
        let v = bezier(x0, x1, x2, x3, t);
        // Not `<=`: a NaN ends the search here, as in the C++.
        if !((time - v).abs() > 0.0001) {
            return (t, None);
        }
        let end = if v > time { &mut t1 } else { &mut t0 };
        if *end == t {
            // The interval cannot shrink any more, so every further step is the same.
            return (t, Some(Error::NoConvergence));
        }
        *end = t;
    }
}

fn bez2(key0: &Key, key1: &Key, time: f32) -> (f32, Option<Error>) {
    let x = if key0.shape == SHAPE_BEZ2 {
        key0.time + key0.param[2]
    } else {
        key0.time + (key1.time - key0.time) / 3.0
    };
    let (t, error) = bez2_time(key0.time, x, key1.time + key1.param[0], key1.time, time);
    let y = if key0.shape == SHAPE_BEZ2 {
        key0.value + key0.param[3]
    } else {
        key0.value + key0.param[1] / 3.0
    };
    (bezier(key0.value, y, key1.param[1] + key1.value, key1.value, t), error)
}

/// The tangent of the curve leaving `key0`.
fn outgoing(key0p: Option<&Key>, key0: &Key, key1: &Key) -> f32 {
    match key0.shape {
        SHAPE_TCB => {
            let a = (1.0 - key0.tension) * (1.0 + key0.continuity) * (1.0 + key0.bias);
            let b = (1.0 - key0.tension) * (1.0 - key0.continuity) * (1.0 - key0.bias);
            let d = key1.value - key0.value;
            match key0p {
                Some(p) => {
                    let t = (key1.time - key0.time) / (key1.time - p.time);
                    t * (a * (key0.value - p.value) + b * d)
                }
                None => b * d,
            }
        }
        SHAPE_LINE => {
            let d = key1.value - key0.value;
            match key0p {
                Some(p) => {
                    let t = (key1.time - key0.time) / (key1.time - p.time);
                    t * (key0.value - p.value + d)
                }
                None => d,
            }
        }
        SHAPE_BEZI | SHAPE_HERM => match key0p {
            Some(p) => key0.param[1] * ((key1.time - key0.time) / (key1.time - p.time)),
            None => key0.param[1],
        },
        SHAPE_BEZ2 => {
            let out = key0.param[3] * (key1.time - key0.time);
            if key0.param[2].abs() > 1e-5 {
                out / key0.param[2]
            } else {
                out * 1e5
            }
        }
        _ => 0.0,
    }
}

/// The tangent of the curve arriving at `key1`.
fn incoming(key0: &Key, key1: &Key, key1n: Option<&Key>) -> f32 {
    match key1.shape {
        SHAPE_LINE => {
            let d = key1.value - key0.value;
            match key1n {
                Some(n) => {
                    let t = (key1.time - key0.time) / (n.time - key0.time);
                    t * (n.value - key1.value + d)
                }
                None => d,
            }
        }
        SHAPE_TCB => {
            let a = (1.0 - key1.tension) * (1.0 - key1.continuity) * (1.0 + key1.bias);
            let b = (1.0 - key1.tension) * (1.0 + key1.continuity) * (1.0 - key1.bias);
            let d = key1.value - key0.value;
            match key1n {
                Some(n) => {
                    let t = (key1.time - key0.time) / (n.time - key0.time);
                    t * (b * (n.value - key1.value) + a * d)
                }
                None => a * d,
            }
        }
        SHAPE_BEZI | SHAPE_HERM => match key1n {
            Some(n) => key1.param[0] * ((key1.time - key0.time) / (n.time - key0.time)),
            None => key1.param[0],
        },
        SHAPE_BEZ2 => {
            let inc = key1.param[1] * (key1.time - key0.time);
            if key1.param[0].abs() > 1e-5 {
                inc / key1.param[0]
            } else {
                inc * 1e5
            }
        }
        _ => 0.0,
    }
}
