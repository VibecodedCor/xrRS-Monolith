//! Machine code of a shader, and which places it reads. Direct3D 12 has to be told before anything is drawn with it, so that is read
//! out of the code itself (the part `RDEF` of the container).

pub struct Code {
    pub bytes: Vec<u8>,
    pub needs: Needs,
}
/// So many places from the first on, up to the last one that is used
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Needs {
    /// Of each place the kind of picture, `D3D_SRV_DIMENSION`; 0 where the shader has none
    pub views: Vec<u8>,
    pub samplers: u32,
    pub numbers: u32,
    pub written: u32,
}

fn word(of: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(of.get(at..at + 4)?.try_into().unwrap()))
}
impl Needs {
    /// None if the code does not say
    pub fn read(code: &[u8]) -> Option<Self> {
        if !code.starts_with(b"DXBC") {
            return None;
        }
        let parts = word(code, 28)? as usize;
        let about = (0..parts).find_map(|i| {
            let at = word(code, 32 + i * 4)? as usize;
            (code.get(at..at + 4)? == b"RDEF").then(|| code.get(at + 8..))?
        })?;
        let (count, first) = (word(about, 8)? as usize, word(about, 12)? as usize);
        let mut to = Self::default();
        for i in 0..count {
            let at = |field: usize| word(about, first + i * 32 + field * 4);
            let (kind, dimension, place, many) = (at(1)?, at(3)?, at(5)?, at(6)?.max(1));
            let end = place + many;
            match kind {
                0 => to.numbers = to.numbers.max(end),
                3 => to.samplers = to.samplers.max(end),
                // tbuffer, texture, structured, bytes
                1 | 2 | 5 | 7 => {
                    let end = end.min(128) as usize;
                    if to.views.len() < end {
                        to.views.resize(end, 0);
                    }
                    to.views[(place as usize).min(end)..end].fill(if kind == 2 { dimension as u8 } else { 1 });
                }
                _ => to.written = to.written.max(end),
            }
        }
        Some(to)
    }
    /// All there are
    pub fn all() -> Self {
        Self { views: vec![4; 16], samplers: 16, numbers: 14, written: 8 }
    }
}
impl Code {
    pub fn new(bytes: &[u8]) -> Self {
        Self { bytes: bytes.to_vec(), needs: Needs::read(bytes).unwrap_or_else(Needs::all) }
    }
}
