//! Particle effect and group definitions: what an effect or group file holds.
//!
//! Ports the reading and writing parts of `src/Layers/xrRender/ParticleEffectDef.cpp`,
//! `ParticleEffectActions.cpp`, `ParticleGroup.cpp` and `PSLibrary.cpp`:
//!
//! * [`EffectDef`] (`CPEDef`), from a loose `.pe` file or a chunk of `particles.xr`,
//! * [`GroupDef`] (`CPGDef`), from a loose `.pg` file or a chunk of `particles.xr`,
//! * [`EditAction`] (`EParticleAction`), an action the way an author edits it, and its translation
//!   to what the simulation runs ([`EditAction::compile`]),
//! * [`Library`] (`CPSLibrary`), all of them together.
//!
//! Loose files are config files; the caller loads them (with [`crate::ltx`] or the engine's
//! `CInifile`) and hands them over as a [`Config`]. Creating shaders stays with the renderer.
//!
//! Where the C++ stops the game or reads past the end of damaged data, this code returns a
//! [`DefError`].

use super::{action_flags as fl, action_type as at, Action, ActionList, Domain, Kind, Placed, Pull, Source, Vec3, Writer, P_MAXFLOAT};
use crate::{ltx, lzhuf, num};
use std::ffi::CString;

/// A `shared_str`: the C++ tells no string apart from an empty one.
pub type Name = Option<CString>;

fn name_from(bytes: &[u8]) -> Name {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).ok()
}

pub(super) fn name_bytes(n: &Name) -> &[u8] {
    n.as_ref().map_or(b"", |s| s.as_bytes())
}

/// Why a definition could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefError {
    /// The data ends inside a definition. The C++ reads on, past the end.
    Truncated,
    /// A chunk that must be there is not. The C++ stops the game.
    MissingChunk(u32),
    /// The flags chunk is larger than the flags. The C++ overwrites what follows them.
    /// No such action type. Undefined behaviour in C++.
    UnknownAction(u32),
    /// A compressed chunk that does not unpack.
    BadCompression,
    /// A config key that must be there is not, or has no value. The C++ stops the game.
    MissingKey { section: String, key: String },
    /// A loose file that is neither `.pe` nor `.pg`. The C++ stops the game.
    UnknownFile(Vec<u8>),
    /// Only found when the effect is to run: the compiled actions are cut short, or one is of no known type.
    BadActions,
}

impl DefError {
    /// Small stable number for the C interface.
    pub fn code(&self) -> i32 {
        match self {
            DefError::Truncated => 1,
            DefError::MissingChunk(_) => 2,
            DefError::UnknownAction(_) => 4,
            DefError::BadCompression => 5,
            DefError::MissingKey { .. } => 6,
            DefError::UnknownFile(_) => 7,
            DefError::BadActions => 8,
        }
    }

    /// Whether the C++ went on with whatever was in memory, instead of stopping the game. There is no
    /// right result then, so [`Library::read_file`] and [`Library::read_archive`] leave the definition out.
    pub fn undefined_in_cpp(&self) -> bool {
        use DefError::*;
        matches!(self, Truncated | UnknownAction(_) | BadCompression | BadActions)
    }
}

impl std::fmt::Display for DefError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            DefError::Truncated => write!(f, "the data is cut short"),
            DefError::MissingChunk(id) => write!(f, "part {id:#x} is missing"),
            DefError::UnknownAction(kind) => write!(f, "there is no action of type {kind}"),
            DefError::BadCompression => write!(f, "the packed data is damaged"),
            DefError::MissingKey { section, key } => write!(f, "[{section}] has no value for {key}"),
            DefError::UnknownFile(_) => write!(f, "it is neither .pe nor .pg"),
            DefError::BadActions => write!(f, "its actions are damaged"),
        }
    }
}

type Result<T> = std::result::Result<T, DefError>;

// ---------------------------------------------------------------------------------------------
// Chunked binary data

/// `IReader` on a file made of chunks: type, size, data.
struct Chunks<'a> {
    /// With what follows in the file. Like in C++, the size of a chunk ends the search for others in it, but not the
    /// reading: some tools for mods change a name and leave the size as it was.
    data: &'a [u8],
    size: usize,
    pos: usize,
    /// Where the chunk after the last one found starts, 0 for none. Searches look there first,
    /// which decides between two chunks of the same type.
    next: usize,
}

/// Marks a compressed chunk in its type.
const COMPRESSED: u32 = 1 << 31;
/// Most bytes a compressed chunk may say it unpacks to.
const MAX_UNPACKED: usize = 1 << 30;

impl<'a> Chunks<'a> {
    fn new(data: &'a [u8]) -> Chunks<'a> {
        Chunks { data, size: data.len(), pos: 0, next: 0 }
    }

    /// The first `size` bytes of `data`
    fn within(data: &'a [u8], size: usize) -> Chunks<'a> {
        Chunks { size: size.min(data.len()), ..Chunks::new(data) }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let rest = self.data.get(self.pos..).unwrap_or(&[]);
        let got = rest.get(..n).ok_or(DefError::Truncated)?;
        self.pos += n;
        Ok(got)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.bytes(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        self.array::<1>().map(|b| b[0])
    }

    fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Result<i32> {
        self.array().map(i32::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32> {
        self.array().map(f32::from_le_bytes)
    }

    fn vec3(&mut self) -> Result<Vec3> {
        Ok(Vec3 { x: self.f32()?, y: self.f32()?, z: self.f32()? })
    }

    /// `r_stringZ`
    fn name(&mut self) -> Result<Name> {
        let rest = self.data.get(self.pos..).unwrap_or(&[]);
        let len = rest.iter().position(|&b| b == 0).ok_or(DefError::Truncated)?;
        self.pos += len + 1;
        Ok(name_from(&rest[..len]))
    }

    /// Type and size of the chunk here. If the data ends inside them, what is missing counts as zeros:
    /// the C++ reads on past the end, and hardly ever finds the type it looks for there.
    fn header(&mut self) -> (u32, u32) {
        let rest = self.data.get(self.pos..).unwrap_or(&[]);
        let mut both = [0; 8];
        let n = rest.len().min(8);
        both[..n].copy_from_slice(&rest[..n]);
        self.pos += 8;
        let both = u64::from_le_bytes(both);
        (both as u32, (both >> 32) as u32)
    }

    /// `find_chunk`: moves to the data of a chunk and returns its size and whether it is
    /// compressed. Like in C++, a chunk without data counts as not found.
    fn find(&mut self, id: u32) -> Result<Option<(usize, bool)>> {
        let mut found = None;
        if self.next != 0 {
            self.pos = self.next;
            let (kind, size) = self.header();
            if kind & !COMPRESSED == id {
                found = Some((size as usize, kind & COMPRESSED != 0));
            }
        }
        if found.is_none() {
            self.pos = 0;
            while self.pos < self.size {
                let (kind, size) = self.header();
                if kind & !COMPRESSED == id {
                    found = Some((size as usize, kind & COMPRESSED != 0));
                    break;
                }
                self.pos += size as usize;
                if self.pos > i32::MAX as usize {
                    return Err(DefError::Truncated); // the C++ goes on in front of the data
                }
            }
        }
        let Some((size, _)) = found else {
            self.next = 0;
            return Ok(None);
        };
        let end = self.pos + size;
        self.next = if end < self.size { end } else { 0 };
        Ok(found.filter(|_| size != 0))
    }

    fn need(&mut self, id: u32) -> Result<usize> {
        self.find(id)?.map(|(size, _)| size).ok_or(DefError::MissingChunk(id))
    }

    /// `r_chunk` into flags that are zero so far.
    fn flags(&mut self, id: u32) -> Result<u32> {
        let mut out = [0; 4];
        if let Some((size, _)) = self.find(id)? {
            // The C++ writes what is too much over what it reads next.
            let size = size.min(4);
            out[..size].copy_from_slice(self.bytes(size)?);
        }
        Ok(u32::from_le_bytes(out))
    }

    /// `open_chunk`: the unpacked data of a chunk, `None` when it is missing or empty. If the file ends inside it, it has
    /// what is there.
    fn open(&mut self, id: u32) -> Result<Option<Opened<'a>>> {
        let Some((size, compressed)) = self.find(id)? else { return Ok(None) };
        let data = self.data.get(self.pos..).unwrap_or(&[]);
        let size = size.min(data.len());
        self.pos += size;
        Ok(Some(if compressed {
            let data = lzhuf::decompress(&data[..size], MAX_UNPACKED).map_err(|_| DefError::BadCompression)?;
            Opened { size: data.len(), data: data.into() }
        } else {
            Opened { data: data.into(), size }
        }))
    }
}

struct Opened<'a> {
    /// With what follows in the file
    data: std::borrow::Cow<'a, [u8]>,
    size: usize,
}

impl Opened<'_> {
    fn chunks(&self) -> Chunks<'_> {
        Chunks::within(&self.data, self.size)
    }
}

/// `CMemoryWriter`
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }

    fn f32s(&mut self, v: &[f32]) {
        v.iter().for_each(|f| self.u32(f.to_bits()));
    }

    fn vec3(&mut self, v: Vec3) {
        self.f32s(&[v.x, v.y, v.z]);
    }

    /// `w_stringZ`
    fn name(&mut self, n: &Name) {
        self.0.extend_from_slice(name_bytes(n));
        self.0.push(0);
    }

    fn chunk(&mut self, id: u32, fill: impl FnOnce(&mut Out)) {
        self.u32(id);
        let at = self.0.len();
        self.u32(0);
        fill(self);
        let size = (self.0.len() - at - 4) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_le_bytes());
    }
}

// ---------------------------------------------------------------------------------------------
// Config files

/// A loaded config file.
pub trait Config {
    /// The value of a key: `None` when the key does not exist, `Some(None)` when it has no value.
    fn value(&self, section: &[u8], key: &[u8]) -> Option<Option<&[u8]>>;
}

impl Config for ltx::Ltx {
    fn value(&self, section: &[u8], key: &[u8]) -> Option<Option<&[u8]>> {
        self.item(section, key).map(|i| self.str(i.second))
    }
}

/// Where [`EffectDef::save_config`] and [`GroupDef::save_config`] write: one call for each
/// `CInifile::w_string` of the C++, in the same order.
pub trait ConfigSink {
    fn write(&mut self, section: &str, key: &str, value: Option<&[u8]>);
}

/// `sscanf(s, "%f,%f,...")` into zeros.
fn floats<const N: usize>(s: &[u8]) -> [f32; N] {
    let mut out = [0.0; N];
    num::scan_floats(s, &mut out);
    out
}

/// One section of a config, with the `r_...` functions of `CInifile`.
struct Values<'a, C: Config + ?Sized> {
    config: &'a C,
    section: &'a str,
}

impl<'a, C: Config + ?Sized> Values<'a, C> {
    fn new(config: &'a C, section: &'a str) -> Values<'a, C> {
        Values { config, section }
    }

    fn missing(&self, key: &str) -> DefError {
        DefError::MissingKey { section: self.section.into(), key: key.into() }
    }

    fn has(&self, key: &str) -> bool {
        self.config.value(self.section.as_bytes(), key.as_bytes()).is_some()
    }

    fn name(&self, key: &str) -> Result<Name> {
        let v = self.config.value(self.section.as_bytes(), key.as_bytes()).ok_or_else(|| self.missing(key))?;
        Ok(v.and_then(name_from))
    }

    fn text(&self, key: &str) -> Result<&'a [u8]> {
        self.config.value(self.section.as_bytes(), key.as_bytes()).flatten().ok_or_else(|| self.missing(key))
    }

    fn i32(&self, key: &str) -> Result<i32> {
        self.text(key).map(num::atoi)
    }

    fn u32(&self, key: &str) -> Result<u32> {
        self.i32(key).map(|v| v as u32)
    }

    fn f32(&self, key: &str) -> Result<f32> {
        // rounds twice, as in C++
        self.text(key).map(|v| num::atof(v) as f32)
    }

    fn vec2(&self, key: &str) -> Result<[f32; 2]> {
        self.text(key).map(floats)
    }

    fn vec3(&self, key: &str) -> Result<Vec3> {
        let [x, y, z] = self.text(key).map(floats)?;
        Ok(Vec3 { x, y, z })
    }

    /// `r_bool`: only the first seven characters count.
    fn bool(&self, key: &str) -> Result<i32> {
        let v = self.text(key)?;
        let v = v[..v.len().min(7)].to_ascii_lowercase();
        Ok(matches!(&v[..], b"on" | b"yes" | b"true" | b"1") as i32)
    }
}

/// `%f`, with what Microsoft's C runtime writes for the special values.
fn fixed(v: f32) -> String {
    if v.is_nan() {
        // the NaN that x64 arithmetic makes has its own name
        return if v.to_bits() == 0xffc0_0000 { "-nan(ind)" } else if v.is_sign_negative() { "-nan" } else { "nan" }.into();
    }
    format!("{:.6}", v as f64)
}

/// One section being written, with the `w_...` functions of `CInifile`.
struct Section<'a> {
    sink: &'a mut dyn ConfigSink,
    section: &'a str,
}

impl Section<'_> {
    fn text(&mut self, key: &str, value: &str) {
        self.sink.write(self.section, key, Some(value.as_bytes()));
    }

    fn name(&mut self, key: &str, value: &Name) {
        self.sink.write(self.section, key, value.as_ref().map(|s| s.as_bytes()));
    }

    /// `w_u32`, which writes large numbers as negative ones.
    fn int(&mut self, key: &str, value: i32) {
        self.text(key, &value.to_string());
    }

    fn floats(&mut self, key: &str, values: &[f32]) {
        self.text(key, &values.iter().map(|&v| fixed(v)).collect::<Vec<_>>().join(","));
    }

    fn vec3(&mut self, key: &str, v: Vec3) {
        self.floats(key, &[v.x, v.y, v.z]);
    }
}

// ---------------------------------------------------------------------------------------------
// Actions as an author edits them

/// What an action type has to set. The C++ keeps the settings in maps by name, so files hold
/// them in the byte order of their names, and so do these lists.
struct Layout {
    kind: u32,
    /// With the value a config of version 0 may leave out.
    floats: &'static [(&'static str, f32)],
    vectors: &'static [&'static str],
    domains: &'static [&'static str],
    bools: &'static [&'static str],
    ints: &'static [&'static str],
}

const EPS_L: f32 = 0.001;
const NOTHING: Layout = Layout { kind: 0, floats: &[], vectors: &[], domains: &[], bools: &[], ints: &[] };
const ROTATE: &str = "Allow Rotate";

/// The floats of an action that pulls, with their defaults.
macro_rules! pull {
    ($magnitude:expr, $epsilon:expr, $radius:expr) => {
        &[("Epsilon", $epsilon), ("Magnitude", $magnitude), ("Max Radius", $radius)]
    };
}

static LAYOUTS: &[Layout] = &[
    Layout {
        kind: at::AVOID,
        floats: &[("Epsilon", 0.0), ("Look Ahead", 0.0), ("Magnitude", 0.0)],
        domains: &["Position"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout {
        kind: at::BOUNCE,
        floats: &[("Cutoff", 1.0), ("Friction", 0.5), ("Resilience", 0.1)],
        domains: &["Position"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout { kind: at::COPY_VERTEX_B, bools: &["Copy Position"], ..NOTHING },
    Layout { kind: at::DAMPING, floats: &[("V High", P_MAXFLOAT), ("V Low", 0.0)], vectors: &["Damping"], ..NOTHING },
    Layout {
        kind: at::EXPLOSION,
        floats: &[("Age", 0.0), ("Epsilon", EPS_L), ("Magnitude", 2.0), ("Standart Dev", 3.0), ("Velocity", 1.0)],
        vectors: &["Center"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout { kind: at::FOLLOW, floats: pull!(0.0, EPS_L, P_MAXFLOAT), ..NOTHING },
    Layout { kind: at::GRAVITATE, floats: pull!(1.0, 0.001, 10.0), ..NOTHING },
    Layout { kind: at::GRAVITY, vectors: &["Direction"], bools: &[ROTATE], ..NOTHING },
    Layout {
        kind: at::JET,
        floats: pull!(0.0, EPS_L, P_MAXFLOAT),
        vectors: &["Center"],
        domains: &["Accelerate"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout { kind: at::KILL_OLD, floats: &[("Age Limit", 5.0)], bools: &["Kill Less Than"], ..NOTHING },
    Layout { kind: at::MATCH_VELOCITY, floats: pull!(0.0, EPS_L, P_MAXFLOAT), ..NOTHING },
    Layout { kind: at::MOVE, ..NOTHING },
    Layout {
        kind: at::ORBIT_LINE,
        floats: pull!(1.0, EPS_L, P_MAXFLOAT),
        vectors: &["Axis", "Position"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout {
        kind: at::ORBIT_POINT,
        floats: pull!(400.0, 0.1, 100.0),
        vectors: &["Center"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout { kind: at::RANDOM_ACCEL, domains: &["Accelerate"], bools: &[ROTATE], ..NOTHING },
    Layout { kind: at::RANDOM_DISPLACE, domains: &["Displace"], bools: &[ROTATE], ..NOTHING },
    Layout { kind: at::RANDOM_VELOCITY, domains: &["Velocity"], bools: &[ROTATE], ..NOTHING },
    Layout { kind: at::RESTORE, floats: &[("Time", 0.0)], ..NOTHING },
    Layout {
        kind: at::SCATTER,
        floats: pull!(0.0, EPS_L, P_MAXFLOAT),
        vectors: &["Center"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout { kind: at::SINK, domains: &["Domain"], bools: &[ROTATE, "Kill Inside"], ..NOTHING },
    Layout { kind: at::SINK_VELOCITY, domains: &["Domain"], bools: &[ROTATE, "Kill Inside"], ..NOTHING },
    Layout {
        kind: at::SOURCE,
        floats: &[("Age Sigma", 0.0), ("Color\\Alpha", 0.0), ("Parent Motion", 0.0), ("Rate", 100.0), ("Starting Age", 0.0)],
        domains: &["Color", "Domain", "Rotation", "Size", "Velocity"],
        bools: &[ROTATE, "Single Size"],
        ..NOTHING
    },
    Layout { kind: at::SPEED_LIMIT, floats: &[("Max Speed", 15.0), ("Min Speed", -1.0)], ..NOTHING },
    Layout {
        kind: at::TARGET_COLOR,
        floats: &[("Alpha", 1.0), ("Scale", 1.0), ("TimeFrom", 0.0), ("TimeTo", 1.0)],
        vectors: &["Color"],
        ..NOTHING
    },
    Layout { kind: at::TARGET_SIZE, vectors: &["Scale", "Size"], ..NOTHING },
    Layout { kind: at::TARGET_ROTATE, floats: &[("Scale", 1.0)], vectors: &["Rotation"], ..NOTHING },
    Layout {
        kind: at::TARGET_VELOCITY,
        floats: &[("Scale", 1.0)],
        vectors: &["Velocity"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout {
        kind: at::VORTEX,
        floats: pull!(1.0, EPS_L, 1.0),
        vectors: &["Axis", "Center"],
        bools: &[ROTATE],
        ..NOTHING
    },
    Layout {
        kind: at::TURBULENCE,
        floats: &[("Delta", 0.01), ("Frequency", 2.0), ("Magnitude", 10.0)],
        vectors: &["Movement"],
        ints: &["Octaves"],
        ..NOTHING
    },
];

impl Layout {
    fn of(type_id: u32) -> Result<&'static Layout> {
        let kind = match type_id {
            at::TARGET_ROTATE_D => at::TARGET_ROTATE,
            at::TARGET_VELOCITY_D => at::TARGET_VELOCITY,
            t => t,
        };
        LAYOUTS.iter().find(|l| l.kind == kind).ok_or(DefError::UnknownAction(type_id))
    }
}

/// `PDomain`: a domain as the nine numbers an author enters, see [`Domain::new`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditDomain {
    pub kind: u32,
    pub v: [Vec3; 3],
}

impl EditDomain {
    fn build(&self) -> Domain {
        let [a, b, c] = self.v;
        Domain::new(self.kind, [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z])
    }
}

/// `EParticleAction`. The lists hold the settings in the byte order of their names.
#[derive(Clone, Debug, PartialEq)]
pub struct EditAction {
    /// One of [`action_type`](super::action_type).
    pub type_id: u32,
    pub name: Name,
    /// See [`EditAction::ENABLED`].
    pub flags: u32,
    pub floats: Vec<f32>,
    pub vectors: Vec<Vec3>,
    pub domains: Vec<EditDomain>,
    pub bools: Vec<i32>,
    pub ints: Vec<i32>,
}

impl EditAction {
    /// The simulation leaves out actions without this flag.
    pub const ENABLED: u32 = 1 << 0;
    /// `PARTICLE_ACTION_VERSION`
    const VERSION: u32 = 1;

    /// `Load`. `None` for another version, which leaves the reader right after it.
    fn load(type_id: u32, r: &mut Chunks) -> Result<Option<EditAction>> {
        let layout = Layout::of(type_id)?;
        if r.u32()? != Self::VERSION {
            return Ok(None);
        }
        // fields are evaluated in the order written, which is the order in the file
        Ok(Some(EditAction {
            type_id,
            name: r.name()?,
            flags: r.u32()?,
            floats: layout.floats.iter().map(|_| r.f32()).collect::<Result<_>>()?,
            vectors: layout.vectors.iter().map(|_| r.vec3()).collect::<Result<_>>()?,
            domains: layout
                .domains
                .iter()
                .map(|_| Ok(EditDomain { kind: r.u32()?, v: [r.vec3()?, r.vec3()?, r.vec3()?] }))
                .collect::<Result<_>>()?,
            bools: layout.bools.iter().map(|_| r.u8().map(i32::from)).collect::<Result<_>>()?,
            ints: layout.ints.iter().map(|_| r.i32()).collect::<Result<_>>()?,
        }))
    }

    /// `Load2`
    fn load_config<C: Config + ?Sized>(type_id: u32, config: &C, section: &str) -> Result<EditAction> {
        let layout = Layout::of(type_id)?;
        let r = Values::new(config, section);
        let optional = r.u32("version")? == 0;
        let float = |(i, &(_, default)): (usize, &(&str, f32))| {
            let key = format!("flt_{i:04}");
            if optional && !r.has(&key) { Ok(default) } else { r.f32(&key) }
        };
        let domain = |i: usize| {
            let section = format!("domain_{section}_{i:04}");
            let r = Values::new(config, &section);
            Ok(EditDomain { kind: r.u32("type")?, v: [r.vec3("v0")?, r.vec3("v1")?, r.vec3("v2")?] })
        };
        Ok(EditAction {
            type_id,
            name: r.name("action_name")?,
            flags: r.u32("flags")?,
            floats: layout.floats.iter().enumerate().map(float).collect::<Result<_>>()?,
            vectors: (0..layout.vectors.len()).map(|i| r.vec3(&format!("vec_{i:04}"))).collect::<Result<_>>()?,
            domains: (0..layout.domains.len()).map(domain).collect::<Result<_>>()?,
            bools: (0..layout.bools.len()).map(|i| r.bool(&format!("bool_{i:04}"))).collect::<Result<_>>()?,
            ints: (0..layout.ints.len()).map(|i| r.i32(&format!("int_{i:04}"))).collect::<Result<_>>()?,
        })
    }

    /// `Save`
    fn save(&self, w: &mut Out) {
        w.u32(Self::VERSION);
        w.name(&self.name);
        w.u32(self.flags);
        w.f32s(&self.floats);
        self.vectors.iter().for_each(|&v| w.vec3(v));
        for d in &self.domains {
            w.u32(d.kind);
            d.v.iter().for_each(|&v| w.vec3(v));
        }
        w.0.extend(self.bools.iter().map(|&b| b as u8));
        self.ints.iter().for_each(|&i| w.u32(i as u32));
    }

    /// `Save2`
    fn save_config(&self, sink: &mut dyn ConfigSink, section: &str) {
        let mut w = Section { sink: &mut *sink, section };
        w.int("version", Self::VERSION as i32);
        w.name("action_name", &self.name);
        w.int("flags", self.flags as i32);
        for (i, &f) in self.floats.iter().enumerate() {
            w.floats(&format!("flt_{i:04}"), &[f]);
        }
        for (i, &v) in self.vectors.iter().enumerate() {
            w.vec3(&format!("vec_{i:04}"), v);
        }
        for (i, d) in self.domains.iter().enumerate() {
            let section = format!("domain_{section}_{i:04}");
            let mut w = Section { sink: &mut *sink, section: &section };
            w.int("type", d.kind as i32);
            for (key, v) in ["v0", "v1", "v2"].into_iter().zip(d.v) {
                w.vec3(key, v);
            }
        }
        let mut w = Section { sink, section };
        for (i, &b) in self.bools.iter().enumerate() {
            w.text(&format!("bool_{i:04}"), if b != 0 { "on" } else { "off" });
        }
        for (i, &v) in self.ints.iter().enumerate() {
            w.int(&format!("int_{i:04}"), v);
        }
    }

    /// `Compile`: the action the simulation runs. Fails for an unknown type, or when a list does
    /// not have the settings of that type.
    pub fn compile(&self) -> Result<Action> {
        let layout = Layout::of(self.type_id)?;
        if self.floats.len() != layout.floats.len()
            || self.vectors.len() != layout.vectors.len()
            || self.domains.len() != layout.domains.len()
            || self.bools.len() != layout.bools.len()
            || self.ints.len() != layout.ints.len()
        {
            return Err(DefError::UnknownAction(self.type_id));
        }
        // names below are checked against the layouts by a unit test that compiles every type
        let find = |names: &[&str], name: &str| names.iter().position(|n| *n == name).expect("a setting of this action");
        let float = |name: &str| self.floats[layout.floats.iter().position(|f| f.0 == name).expect("a setting of this action")];
        let vector = |name| self.vectors[find(layout.vectors, name)];
        let domain = |name| self.domains[find(layout.domains, name)].build();
        let bool = |name| self.bools[find(layout.bools, name)];
        let pull = || Pull { magnitude: float("Magnitude"), epsilon: float("Epsilon"), max_radius: float("Max Radius") };
        let place = |name| Placed::new(vector(name));
        let axis = || Placed::new(vector("Axis").normalize_safe());
        let region = |name| Placed::new(domain(name));
        let sqr = |v: f32| v * v;

        let kind = match layout.kind {
            at::AVOID => Kind::Avoid {
                position: region("Position"),
                look_ahead: float("Look Ahead"),
                magnitude: float("Magnitude"),
                epsilon: float("Epsilon"),
            },
            at::BOUNCE => Kind::Bounce {
                position: region("Position"),
                one_minus_friction: 1.0 - float("Friction"),
                resilience: float("Resilience"),
                cutoff_sqr: sqr(float("Cutoff")),
            },
            at::COPY_VERTEX_B => Kind::CopyVertexB { copy_pos: bool("Copy Position") as u32 },
            at::DAMPING => Kind::Damping {
                damping: vector("Damping"),
                v_low_sqr: sqr(float("V Low")),
                v_high_sqr: sqr(float("V High")),
            },
            at::EXPLOSION => Kind::Explosion {
                center: place("Center"),
                velocity: float("Velocity"),
                magnitude: float("Magnitude"),
                stdev: float("Standart Dev"),
                age: float("Age"),
                epsilon: if float("Epsilon") < 0.0 { EPS_L } else { float("Epsilon") },
            },
            at::FOLLOW => Kind::Follow(pull()),
            at::GRAVITATE => Kind::Gravitate(pull()),
            at::GRAVITY => Kind::Gravity { direction: vector("Direction") },
            at::JET => Kind::Jet { center: place("Center"), acc: region("Accelerate"), pull: pull() },
            at::KILL_OLD => Kind::KillOld { age_limit: float("Age Limit"), kill_less_than: bool("Kill Less Than") as u32 },
            at::MATCH_VELOCITY => Kind::MatchVelocity(pull()),
            at::MOVE => Kind::Move,
            at::ORBIT_LINE => Kind::OrbitLine { p: place("Position"), axis: axis(), pull: pull() },
            at::ORBIT_POINT => Kind::OrbitPoint { center: place("Center"), pull: pull() },
            at::RANDOM_ACCEL => Kind::RandomAccel { domain: region("Accelerate") },
            at::RANDOM_DISPLACE => Kind::RandomDisplace { domain: region("Displace") },
            at::RANDOM_VELOCITY => Kind::RandomVelocity { domain: region("Velocity") },
            at::RESTORE => Kind::Restore { time_left: float("Time") },
            at::SCATTER => Kind::Scatter { center: place("Center"), pull: pull() },
            at::SINK => Kind::Sink { kill_inside: bool("Kill Inside") as u32, position: region("Domain") },
            at::SINK_VELOCITY => Kind::SinkVelocity { kill_inside: bool("Kill Inside") as u32, velocity: region("Domain") },
            at::SOURCE => Kind::Source(Box::new(Source {
                position: region("Domain"),
                velocity: region("Velocity"),
                rot: domain("Rotation"),
                size: domain("Size"),
                color: domain("Color"),
                alpha: float("Color\\Alpha"),
                rate: float("Rate"),
                age: float("Starting Age"),
                age_sigma: float("Age Sigma"),
                parent_vel: Vec3::default(),
                parent_motion: float("Parent Motion"),
            })),
            at::SPEED_LIMIT => Kind::SpeedLimit { min: float("Min Speed"), max: float("Max Speed") },
            at::TARGET_COLOR => Kind::TargetColor {
                color: vector("Color"),
                alpha: float("Alpha"),
                scale: float("Scale"),
                time_from: float("TimeFrom"),
                time_to: float("TimeTo"),
            },
            at::TARGET_SIZE => Kind::TargetSize { size: vector("Size"), scale: vector("Scale") },
            at::TARGET_ROTATE => Kind::TargetRotate { rot: vector("Rotation"), scale: float("Scale") },
            at::TARGET_VELOCITY => Kind::TargetVelocity { velocity: place("Velocity"), scale: float("Scale") },
            at::VORTEX => Kind::Vortex { center: place("Center"), axis: axis(), pull: pull() },
            at::TURBULENCE => Kind::Turbulence {
                frequency: float("Frequency"),
                octaves: self.ints[find(layout.ints, "Octaves")],
                magnitude: float("Magnitude"),
                epsilon: float("Delta"),
                offset: vector("Movement"),
                age: 0.0,
            },
            other => return Err(DefError::UnknownAction(other)),
        };
        let mut flags = 0;
        if layout.kind == at::SOURCE {
            flags = fl::VERTEX_B_TRACKS | if bool("Single Size") != 0 { fl::SINGLE_SIZE } else { 0 };
        }
        if layout.bools.contains(&ROTATE) && bool(ROTATE) != 0 {
            flags |= fl::ALLOW_ROTATE;
        }
        // the C++ writes the plain type for the two types that have a second number
        Ok(Action { flags, type_id: layout.kind, kind })
    }
}

/// `CPEDef::Compile`: the enabled actions in the format [`ActionList::load`] reads.
///
/// [`ActionList::load`]: super::ActionList::load
pub fn compile(actions: &[EditAction]) -> Result<Vec<u8>> {
    let mut out = vec![0; 4];
    let mut count = 0u32;
    for a in actions.iter().filter(|a| a.flags & EditAction::ENABLED != 0) {
        let action = a.compile()?;
        let mut w = Writer(&mut out);
        w.u32(action.type_id);
        action.save(&mut w);
        count += 1;
    }
    out[..4].copy_from_slice(&count.to_le_bytes());
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Effects

/// Bits of [`EffectDef::flags`]. The renderer looks at the others.
pub mod effect_flags {
    pub const SPRITE: u32 = 1 << 0;
    pub const FRAMED: u32 = 1 << 10;
    pub const ANIMATED: u32 = 1 << 11;
    pub const RANDOM_FRAME: u32 = 1 << 12;
    pub const RANDOM_PLAYBACK: u32 = 1 << 13;
    pub const TIME_LIMIT: u32 = 1 << 14;
    pub const ALIGN_TO_PATH: u32 = 1 << 15;
    pub const COLLISION: u32 = 1 << 16;
    pub const COLLISION_DEL: u32 = 1 << 17;
    pub const VELOCITY_SCALE: u32 = 1 << 18;
    pub const COLLISION_DYN: u32 = 1 << 19;
    pub const WORLD_ALIGN: u32 = 1 << 20;
    pub const FACE_ALIGN: u32 = 1 << 21;
    pub const CULLING: u32 = 1 << 22;
    pub const CULL_CCW: u32 = 1 << 23;
}
use effect_flags as df;

/// `SFrame`: how the sprite texture is cut into frames.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub tex_size: [f32; 2],
    pub reserved: [f32; 2],
    pub dim_x: i32,
    pub count: i32,
    pub speed: f32,
}

impl Default for Frame {
    /// `InitDefault`
    fn default() -> Frame {
        Frame { tex_size: [32.0 / 256.0, 64.0 / 128.0], reserved: [0.0; 2], dim_x: 8, count: 16, speed: 24.0 }
    }
}

mod effect_chunk {
    pub const VERSION: u32 = 1;
    pub const NAME: u32 = 2;
    pub const EFFECT_DATA: u32 = 3;
    pub const ACTION_LIST: u32 = 4;
    pub const FLAGS: u32 = 5;
    pub const FRAME: u32 = 6;
    pub const SPRITE: u32 = 7;
    pub const TIME_LIMIT: u32 = 8;
    pub const COLLISION: u32 = 0x21;
    pub const VELOCITY_SCALE: u32 = 0x22;
    pub const EDIT_ACTIONS: u32 = 0x24;
    pub const ALIGN_TO_PATH: u32 = 0x25;
}

/// `CPEDef`
#[derive(Clone, Debug, PartialEq)]
pub struct EffectDef {
    pub name: Name,
    /// See [`effect_flags`].
    pub flags: u32,
    pub shader: Name,
    pub texture: Name,
    pub frame: Frame,
    /// The compiled actions, for [`ActionList::load`](super::ActionList::load).
    pub actions: Vec<u8>,
    /// Length of a simulation step in milliseconds.
    pub u_step: u32,
    /// The same in seconds.
    pub f_step: f32,
    pub time_limit: f32,
    pub max_particles: i32,
    pub velocity_scale: Vec3,
    /// Rotation for `ALIGN_TO_PATH`.
    pub path_rotation: Vec3,
    pub collide_one_minus_friction: f32,
    pub collide_resilience: f32,
    pub collide_sqr_cutoff: f32,
    pub edit_actions: Vec<EditAction>,
}

impl Default for EffectDef {
    fn default() -> EffectDef {
        EffectDef {
            name: None,
            flags: 0,
            shader: None,
            texture: None,
            frame: Frame::default(),
            actions: Vec::new(),
            u_step: 33,
            f_step: 33.0 / 1000.0,
            time_limit: 0.0,
            max_particles: 0,
            velocity_scale: Vec3::default(),
            path_rotation: Vec3 { x: -std::f32::consts::FRAC_PI_2, y: 0.0, z: 0.0 },
            collide_one_minus_friction: 1.0,
            collide_resilience: 0.0,
            collide_sqr_cutoff: 0.0,
            edit_actions: Vec::new(),
        }
    }
}

impl EffectDef {
    const VERSION: u16 = 1;

    fn nothing(name: Name) -> EffectDef {
        EffectDef { name, flags: df::TIME_LIMIT, time_limit: 1.0, actions: vec![0; 4], ..Default::default() }
    }

    fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// `Load`: reads the chunks of one effect. `None` for another version.
    pub fn load(data: &[u8]) -> Result<Option<EffectDef>> {
        Self::read(Chunks::new(data))
    }

    fn read(mut r: Chunks) -> Result<Option<EffectDef>> {
        use effect_chunk as id;
        let mut d = EffectDef::default();
        r.need(id::VERSION)?;
        if r.u16()? != Self::VERSION {
            return Ok(None);
        }
        r.need(id::NAME)?;
        d.name = r.name()?;
        r.need(id::EFFECT_DATA)?;
        d.max_particles = r.i32()?;
        let size = r.need(id::ACTION_LIST)?;
        d.actions = r.bytes(size)?.to_vec();
        d.flags = r.flags(id::FLAGS)?;
        if d.has(df::SPRITE) {
            r.need(id::SPRITE)?;
            d.shader = r.name()?;
            d.texture = r.name()?;
        }
        if d.has(df::FRAMED) {
            r.need(id::FRAME)?;
            d.frame = Frame {
                tex_size: [r.f32()?, r.f32()?],
                reserved: [r.f32()?, r.f32()?],
                dim_x: r.i32()?,
                count: r.i32()?,
                speed: r.f32()?,
            };
        }
        if d.has(df::TIME_LIMIT) {
            r.need(id::TIME_LIMIT)?;
            d.time_limit = r.f32()?;
        }
        if d.has(df::COLLISION) {
            r.need(id::COLLISION)?;
            d.collide_one_minus_friction = r.f32()?;
            d.collide_resilience = r.f32()?;
            d.collide_sqr_cutoff = r.f32()?;
        }
        if d.has(df::VELOCITY_SCALE) {
            r.need(id::VELOCITY_SCALE)?;
            d.velocity_scale = r.vec3()?;
        }
        if d.has(df::ALIGN_TO_PATH) && r.find(id::ALIGN_TO_PATH)?.is_some() {
            d.path_rotation = r.vec3()?;
        }
        // The actions as edited replace the compiled ones, unless there are none or one is of
        // another version.
        if r.find(id::EDIT_ACTIONS)?.is_some() {
            let mut valid = false;
            for _ in 0..r.u32()? {
                let type_id = r.u32()?;
                let action = EditAction::load(type_id, &mut r)?;
                valid = action.is_some();
                let Some(action) = action else { break };
                d.edit_actions.push(action);
            }
            if valid {
                d.actions = compile(&d.edit_actions)?;
            } else {
                d.edit_actions.clear();
            }
        }
        Ok(Some(d))
    }

    /// `Load2`: reads a `.pe` file. The name comes from the file's name.
    pub fn load_config<C: Config + ?Sized>(name: Name, config: &C) -> Result<EffectDef> {
        let section = |name| Values::new(config, name);
        let effect = section("_effect");
        let mut d = EffectDef { name, ..EffectDef::default() };
        if effect.has("update_step") {
            d.u_step = effect.u32("update_step")?;
            d.f_step = d.u_step as f32 / 1000.0;
        }
        d.max_particles = effect.i32("max_particles")?;
        d.flags = effect.u32("flags")?;
        if d.has(df::SPRITE) {
            d.shader = section("sprite").name("shader")?;
            d.texture = section("sprite").name("texture")?;
        }
        if d.has(df::FRAMED) {
            let r = section("frame");
            d.frame = Frame {
                tex_size: r.vec2("tex_size")?,
                reserved: r.vec2("reserved")?,
                dim_x: r.i32("dim_x")?,
                count: r.i32("frame_count")?,
                speed: r.f32("speed")?,
            };
        }
        if d.has(df::TIME_LIMIT) {
            d.time_limit = section("timelimit").f32("value")?;
        }
        if d.has(df::COLLISION) {
            let r = section("collision");
            d.collide_one_minus_friction = r.f32("one_minus_friction")?;
            d.collide_resilience = r.f32("collide_resilence")?;
            d.collide_sqr_cutoff = r.f32("collide_sqr_cutoff")?;
        }
        if d.has(df::VELOCITY_SCALE) {
            d.velocity_scale = section("velocity_scale").vec3("value")?;
        }
        if d.has(df::ALIGN_TO_PATH) {
            d.path_rotation = section("align_to_path").vec3("default_rotation")?;
        }
        for i in 0..effect.u32("action_count")? {
            let section = format!("action_{i:04}");
            let type_id = Values::new(config, &section).u32("action_type")?;
            d.edit_actions.push(EditAction::load_config(type_id, config, &section)?);
        }
        d.actions = compile(&d.edit_actions)?;
        Ok(d)
    }

    /// `Save`: the chunks [`load`](EffectDef::load) reads. The step length is not among them.
    fn save(&self, w: &mut Out) {
        use effect_chunk as id;
        w.chunk(id::VERSION, |w| w.u16(Self::VERSION));
        w.chunk(id::NAME, |w| w.name(&self.name));
        w.chunk(id::EFFECT_DATA, |w| w.u32(self.max_particles as u32));
        w.chunk(id::ACTION_LIST, |w| w.0.extend_from_slice(&self.actions));
        w.chunk(id::FLAGS, |w| w.u32(self.flags));
        if self.has(df::SPRITE) {
            w.chunk(id::SPRITE, |w| {
                w.name(&self.shader);
                w.name(&self.texture);
            });
        }
        if self.has(df::FRAMED) {
            w.chunk(id::FRAME, |w| {
                w.f32s(&self.frame.tex_size);
                w.f32s(&self.frame.reserved);
                w.u32(self.frame.dim_x as u32);
                w.u32(self.frame.count as u32);
                w.f32s(&[self.frame.speed]);
            });
        }
        if self.has(df::TIME_LIMIT) {
            w.chunk(id::TIME_LIMIT, |w| w.f32s(&[self.time_limit]));
        }
        if self.has(df::COLLISION) {
            w.chunk(id::COLLISION, |w| w.f32s(&self.collision()));
        }
        if self.has(df::VELOCITY_SCALE) {
            w.chunk(id::VELOCITY_SCALE, |w| w.vec3(self.velocity_scale));
        }
        if self.has(df::ALIGN_TO_PATH) {
            w.chunk(id::ALIGN_TO_PATH, |w| w.vec3(self.path_rotation));
        }
        w.chunk(id::EDIT_ACTIONS, |w| self.write_edit_actions(w));
    }

    fn write_edit_actions(&self, w: &mut Out) {
        w.u32(self.edit_actions.len() as u32);
        for a in &self.edit_actions {
            w.u32(a.type_id);
            a.save(w);
        }
    }

    /// The contents of the chunk that [`save`](EffectDef::save) puts the edited actions in.
    pub fn save_edit_actions(&self) -> Vec<u8> {
        let mut w = Out::default();
        self.write_edit_actions(&mut w);
        w.0
    }

    fn collision(&self) -> [f32; 3] {
        [self.collide_one_minus_friction, self.collide_resilience, self.collide_sqr_cutoff]
    }

    /// `Save2`: the contents of a `.pe` file. Neither the name nor the step length is in it.
    pub fn save_config(&self, sink: &mut dyn ConfigSink) {
        let mut to = |section, fill: &dyn Fn(&mut Section)| fill(&mut Section { sink: &mut *sink, section });
        to("_effect", &|w| {
            w.int("version", Self::VERSION as i32);
            w.int("max_particles", self.max_particles);
            w.int("flags", self.flags as i32);
        });
        if self.has(df::SPRITE) {
            to("sprite", &|w| {
                w.name("shader", &self.shader);
                w.name("texture", &self.texture);
            });
        }
        if self.has(df::FRAMED) {
            to("frame", &|w| {
                w.floats("tex_size", &self.frame.tex_size);
                w.floats("reserved", &self.frame.reserved);
                w.int("dim_x", self.frame.dim_x);
                w.int("frame_count", self.frame.count);
                w.floats("speed", &[self.frame.speed]);
            });
        }
        if self.has(df::TIME_LIMIT) {
            to("timelimit", &|w| w.floats("value", &[self.time_limit]));
        }
        if self.has(df::COLLISION) {
            to("collision", &|w| {
                for (key, v) in ["one_minus_friction", "collide_resilence", "collide_sqr_cutoff"].into_iter().zip(self.collision()) {
                    w.floats(key, &[v]);
                }
            });
        }
        if self.has(df::VELOCITY_SCALE) {
            to("velocity_scale", &|w| w.vec3("value", self.velocity_scale));
        }
        if self.has(df::ALIGN_TO_PATH) {
            to("align_to_path", &|w| w.vec3("default_rotation", self.path_rotation));
        }
        to("_effect", &|w| w.int("action_count", self.edit_actions.len() as i32));
        for (i, a) in self.edit_actions.iter().enumerate() {
            let section = format!("action_{i:04}");
            Section { sink: &mut *sink, section: &section }.int("action_type", a.type_id as i32);
            a.save_config(sink, &section);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Groups

/// Bits of [`GroupEffect::flags`].
pub mod group_effect_flags {
    pub const DEFERRED_STOP: u32 = 1 << 0;
    pub const ON_PLAY_CHILD: u32 = 1 << 1;
    pub const ENABLED: u32 = 1 << 2;
    pub const ON_PLAY_CHILD_REWIND: u32 = 1 << 4;
    pub const ON_BIRTH_CHILD: u32 = 1 << 5;
    pub const ON_DEAD_CHILD: u32 = 1 << 6;
}
use group_effect_flags as gf;

mod group_chunk {
    pub const VERSION: u32 = 1;
    pub const NAME: u32 = 2;
    pub const FLAGS: u32 = 3;
    pub const EFFECTS: u32 = 4;
    pub const TIME_LIMIT: u32 = 5;
}

/// `CPGDef::SEffect`: one effect of a group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupEffect {
    /// See [`group_effect_flags`].
    pub flags: u32,
    pub effect: Name,
    /// Effects to start along with this one, and when its particles are born and die.
    pub on_play: Name,
    pub on_birth: Name,
    pub on_dead: Name,
    /// When it starts and stops, in seconds.
    pub time0: f32,
    pub time1: f32,
}

/// `CPGDef`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupDef {
    pub name: Name,
    pub flags: u32,
    pub time_limit: f32,
    pub effects: Vec<GroupEffect>,
}

impl GroupDef {
    const VERSION: u16 = 3;

    fn nothing(name: Name) -> GroupDef {
        GroupDef { name, time_limit: 1.0, ..Default::default() }
    }

    /// `Load`: reads the chunks of one group. `None` for another version, which the C++ also
    /// writes to the log.
    pub fn load(data: &[u8]) -> Result<Option<GroupDef>> {
        Self::read(Chunks::new(data))
    }

    fn read(mut r: Chunks) -> Result<Option<GroupDef>> {
        use group_chunk as id;
        let mut d = GroupDef::default();
        r.need(id::VERSION)?;
        if r.u16()? != Self::VERSION {
            return Ok(None);
        }
        r.need(id::NAME)?;
        d.name = r.name()?;
        d.flags = r.flags(id::FLAGS)?;
        if r.find(id::TIME_LIMIT)?.is_some() {
            d.time_limit = r.f32()?;
        }
        let limit_given = d.time_limit > 0.0;
        if r.find(id::EFFECTS)?.is_some() {
            for _ in 0..r.u32()? {
                let e = GroupEffect {
                    effect: r.name()?,
                    on_play: r.name()?,
                    on_birth: r.name()?,
                    on_dead: r.name()?,
                    time0: r.f32()?,
                    time1: r.f32()?,
                    flags: r.u32()?,
                };
                if !limit_given && d.time_limit < e.time1 {
                    d.time_limit = e.time1;
                }
                d.effects.push(e);
            }
        }
        Ok(Some(d))
    }

    /// `Load2`: reads a `.pg` file. The name comes from the file's name.
    pub fn load_config<C: Config + ?Sized>(name: Name, config: &C) -> Result<GroupDef> {
        let group = Values::new(config, "_group");
        let mut d = GroupDef { name, flags: group.u32("flags")?, ..GroupDef::default() };
        for i in 0..group.u32("effects_count")? {
            let section = format!("effect_{i:04}");
            let r = Values::new(config, &section);
            d.effects.push(GroupEffect {
                effect: r.name("effect_name")?,
                on_play: r.name("on_play_child")?,
                on_birth: r.name("on_birth_child")?,
                on_dead: r.name("on_death_child")?,
                time0: r.f32("time0")?,
                time1: r.f32("time1")?,
                flags: r.u32("flags")?,
            });
        }
        d.time_limit = group.f32("timelimit")?;
        Ok(d)
    }

    /// `Save`: the chunks [`load`](GroupDef::load) reads.
    fn save(&self, w: &mut Out) {
        use group_chunk as id;
        w.chunk(id::VERSION, |w| w.u16(Self::VERSION));
        w.chunk(id::NAME, |w| w.name(&self.name));
        w.chunk(id::FLAGS, |w| w.u32(self.flags));
        w.chunk(id::EFFECTS, |w| {
            w.u32(self.effects.len() as u32);
            for e in &self.effects {
                [&e.effect, &e.on_play, &e.on_birth, &e.on_dead].into_iter().for_each(|n| w.name(n));
                w.f32s(&[e.time0, e.time1]);
                w.u32(e.flags);
            }
        });
        w.chunk(id::TIME_LIMIT, |w| w.f32s(&[self.time_limit]));
    }

    /// `Save2`: the contents of a `.pg` file. Leaves out children whose flag is off.
    pub fn save_config(&self, sink: &mut dyn ConfigSink) {
        let mut w = Section { sink: &mut *sink, section: "_group" };
        w.int("version", Self::VERSION as i32);
        w.int("flags", self.flags as i32);
        w.int("effects_count", self.effects.len() as i32);
        for (i, e) in self.effects.iter().enumerate() {
            let section = format!("effect_{i:04}");
            let mut w = Section { sink: &mut *sink, section: &section };
            w.name("effect_name", &e.effect);
            for (key, name, flag) in [
                ("on_play_child", &e.on_play, gf::ON_PLAY_CHILD),
                ("on_birth_child", &e.on_birth, gf::ON_BIRTH_CHILD),
                ("on_death_child", &e.on_dead, gf::ON_DEAD_CHILD),
            ] {
                if e.flags & flag != 0 { w.name(key, name) } else { w.text(key, "") }
            }
            w.floats("time0", &[e.time0]);
            w.floats("time1", &[e.time1]);
            w.int("flags", e.flags as i32);
        }
        Section { sink, section: "_group" }.floats("timelimit", &[self.time_limit]);
    }
}

// ---------------------------------------------------------------------------------------------
// The library

mod library_chunk {
    pub const VERSION: u32 = 1;
    pub const EFFECTS: u32 = 3;
    pub const GROUPS: u32 = 4;
}

/// `CPSLibrary`: every effect and group of the game.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Library {
    /// Sorted by name once [`finish`](Library::finish) has run.
    pub effects: Vec<EffectDef>,
    pub groups: Vec<GroupDef>,
    /// `m_all_ps`: the names of the loose files only, in the order they were added.
    pub loose_names: Vec<Name>,
    /// What [`read_file`](Library::read_file) and [`read_archive`](Library::read_archive) could not
    /// read, and why, one line each. If they fail, the last one says what stopped them.
    pub problems: Vec<CString>,
    /// The names of what was left out.
    missing: Vec<Missing>,
}

/// What to do about a definition that cannot be read: an error ends the reading.
type OnProblem<'a> = &'a mut dyn FnMut(String, Option<Missing>, DefError) -> Result<()>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Effect,
    Group,
}

impl std::fmt::Display for Sort {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(if *self == Sort::Effect { "effect" } else { "group" })
    }
}

type Missing = (Sort, Name);

/// "effect 3 (fx\\smoke)", for messages, and the name if there is one.
fn describe(sort: Sort, index: u32, mut r: Chunks) -> (String, Option<Missing>) {
    match r.need(effect_chunk::NAME).and_then(|_| r.name()) {
        Ok(name) => (format!("{sort} {index} ({})", String::from_utf8_lossy(name_bytes(&name))), Some((sort, name))),
        Err(_) => (format!("{sort} {index}"), None),
    }
}

/// `_splitpath`: the name below the particles folder, and the extension.
fn split_path(path: &[u8]) -> (Name, &[u8]) {
    let base = path.iter().rposition(|c| matches!(c, b'/' | b'\\')).map_or(0, |i| i + 1);
    let dot = path[base..].iter().rposition(|&c| c == b'.').map_or(path.len(), |i| base + i);
    (name_from(&path[..dot]), &path[dot..])
}

/// `std::lower_bound` and a comparison. Searches the way C++ does, because after a failed load
/// the list may not be sorted.
fn find_by_name<T>(items: &[T], name_of: impl Fn(&T) -> &Name, name: &[u8]) -> Option<usize> {
    let (mut first, mut count) = (0, items.len());
    while count > 0 {
        let half = count / 2;
        if name_bytes(name_of(&items[first + half])) < name {
            first += half + 1;
            count -= half + 1;
        } else {
            count = half;
        }
    }
    (first < items.len() && name_bytes(name_of(&items[first])) == name).then_some(first)
}

impl Library {
    const VERSION: u16 = 1;

    /// Adds a loose file, given its path below the particles folder. `Load` adds all `*.pe` and
    /// `*.pg` files there in the order of `FS_FileSet`, before the archive.
    pub fn add_file<C: Config + ?Sized>(&mut self, path: &[u8], config: &C) -> Result<()> {
        let (name, extension) = split_path(path);
        if extension.eq_ignore_ascii_case(b".pe") {
            self.effects.push(EffectDef::load_config(name.clone(), config)?);
        } else if extension.eq_ignore_ascii_case(b".pg") {
            self.groups.push(GroupDef::load_config(name.clone(), config)?);
        } else {
            return Err(DefError::UnknownFile(path.to_vec()));
        }
        self.loose_names.push(name);
        Ok(())
    }

    /// The second half of `Load`: adds what `particles.xr` has and no loose file replaced, and
    /// sorts. Returns what `Load` returns: false when something was of another version. If that
    /// was the archive itself, nothing is sorted either, as in C++.
    pub fn finish(&mut self, archive: Option<&[u8]>) -> Result<bool> {
        self.finish_with(archive, &mut |_, _, e| Err(e))
    }

    /// [`add_file`](Library::add_file), but a file is left out where the C++ has no defined result.
    /// Fails where the C++ stops the game.
    pub fn read_file<C: Config + ?Sized>(&mut self, path: &[u8], config: &C) -> Result<()> {
        self.add_file(path, config).or_else(|e| {
            let (name, extension) = split_path(path);
            let sort = if extension.eq_ignore_ascii_case(b".pe") { Sort::Effect } else { Sort::Group };
            self.note(&String::from_utf8_lossy(path), Some((sort, name.clone())), e)?;
            self.loose_names.push(name);
            Ok(())
        })
    }

    /// [`finish`](Library::finish), but a definition is left out where the C++ has no defined result.
    /// Fails where the C++ stops the game.
    ///
    /// The C++ stops the game too when somebody asks for particles that do not exist. So an effect or group that was
    /// left out is there all the same, if its name is known: it shows nothing, and ends after a second.
    pub fn read_archive(&mut self, archive: Option<&[u8]>) -> Result<bool> {
        let mut rest = std::mem::take(self);
        let result = rest.finish_with(archive, &mut |what, missing, e| self.note(&what, missing, e));
        rest.problems.append(&mut self.problems);
        rest.missing.append(&mut self.missing);
        *self = rest;
        let good = result?;

        for i in 0..self.effects.len() {
            if ActionList::load(&self.effects[i].actions).is_err() {
                let name = self.effects[i].name.clone();
                let what = format!("effect {}", String::from_utf8_lossy(name_bytes(&name)));
                self.note(&what, None, DefError::BadActions)?;
                self.effects[i] = EffectDef::nothing(name);
            }
        }
        for (sort, name) in std::mem::take(&mut self.missing) {
            match sort {
                Sort::Effect if self.effects.iter().all(|d| d.name != name) => self.effects.push(EffectDef::nothing(name)),
                Sort::Group if self.groups.iter().all(|d| d.name != name) => self.groups.push(GroupDef::nothing(name)),
                _ => continue,
            }
            self.sort();
        }
        Ok(good)
    }

    fn note(&mut self, what: &str, missing: Option<Missing>, e: DefError) -> Result<()> {
        self.problems.push(CString::new(format!("{what}: {e}")).unwrap_or_default());
        if !e.undefined_in_cpp() {
            return Err(e);
        }
        self.missing.extend(missing);
        Ok(())
    }

    fn sort(&mut self) {
        self.effects.sort_by(|a, b| name_bytes(&a.name).cmp(name_bytes(&b.name)));
        self.groups.sort_by(|a, b| name_bytes(&a.name).cmp(name_bytes(&b.name)));
    }

    fn finish_with(&mut self, archive: Option<&[u8]>, on_problem: OnProblem) -> Result<bool> {
        let mut good = true;
        if let Some(data) = archive {
            let mut r = Chunks::new(data);
            let version = r.need(library_chunk::VERSION).and_then(|_| r.u16());
            match version {
                Ok(Self::VERSION) => {
                    Self::add_all(&mut self.effects, &mut r, (Sort::Effect, library_chunk::EFFECTS), EffectDef::read, |d| &d.name, &mut good, on_problem)?;
                    Self::add_all(&mut self.groups, &mut r, (Sort::Group, library_chunk::GROUPS), GroupDef::read, |d| &d.name, &mut good, on_problem)?;
                }
                Ok(_) => return Ok(false),
                Err(e) => on_problem("the version".into(), None, e)?,
            }
        }
        self.sort();
        Ok(good)
    }

    /// Adds the definitions in chunks 0, 1, 2, ... of a chunk. After one of another version
    /// has turned up anywhere, only one more is looked at, as in C++.
    fn add_all<T>(
        to: &mut Vec<T>,
        r: &mut Chunks,
        (sort, id): (Sort, u32),
        load: impl Fn(Chunks) -> Result<Option<T>>,
        name_of: impl Fn(&T) -> &Name,
        good: &mut bool,
        on_problem: OnProblem,
    ) -> Result<()> {
        let data = match r.open(id) {
            Ok(Some(data)) => data,
            Ok(None) => return Ok(()),
            Err(e) => return on_problem(format!("all {sort}s"), None, e),
        };
        let mut items = data.chunks();
        let mut names: std::collections::HashSet<Name> = to.iter().map(|d| name_of(d).clone()).collect();
        for i in 0.. {
            let item = match items.open(i) {
                Ok(Some(item)) => item,
                Ok(None) => break,
                Err(e) => {
                    // after a wrong size nobody knows where the next one starts
                    let last = e != DefError::BadCompression;
                    on_problem(format!("{sort} {i}"), None, e)?;
                    if last {
                        break;
                    }
                    continue;
                }
            };
            match load(item.chunks()) {
                Ok(Some(def)) => {
                    if names.insert(name_of(&def).clone()) {
                        to.push(def);
                    }
                }
                Ok(None) => *good = false,
                Err(e) => {
                    let (what, missing) = describe(sort, i, item.chunks());
                    on_problem(what, missing, e)?;
                }
            }
            if !*good {
                break;
            }
        }
        Ok(())
    }

    /// `FindPED`: the index of an effect.
    pub fn find_effect(&self, name: &[u8]) -> Option<usize> {
        find_by_name(&self.effects, |d| &d.name, name)
    }

    /// `FindPGD`: the index of a group.
    pub fn find_group(&self, name: &[u8]) -> Option<usize> {
        find_by_name(&self.groups, |d| &d.name, name)
    }

    /// `Save`: the contents of `particles.xr`.
    pub fn save(&self) -> Vec<u8> {
        let mut w = Out::default();
        w.chunk(library_chunk::VERSION, |w| w.u16(Self::VERSION));
        w.chunk(library_chunk::EFFECTS, |w| {
            for (i, d) in self.effects.iter().enumerate() {
                w.chunk(i as u32, |w| d.save(w));
            }
        });
        w.chunk(library_chunk::GROUPS, |w| {
            for (i, d) in self.groups.iter().enumerate() {
                w.chunk(i as u32, |w| d.save(w));
            }
        });
        w.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::ActionList;

    fn config(text: &str) -> ltx::Ltx {
        ltx::load(&mut ltx::MemoryFs::new(), text.as_bytes(), &ltx::Options::default()).unwrap()
    }

    fn empty_action(l: &Layout) -> EditAction {
        EditAction {
            type_id: l.kind,
            name: name_from(b"a"),
            flags: EditAction::ENABLED,
            floats: l.floats.iter().map(|f| f.1).collect(),
            vectors: vec![Vec3::default(); l.vectors.len()],
            domains: vec![EditDomain::default(); l.domains.len()],
            bools: vec![1; l.bools.len()],
            ints: vec![1; l.ints.len()],
        }
    }

    #[test]
    fn layouts_are_in_file_order_and_every_action_compiles() {
        for l in LAYOUTS {
            assert!(l.floats.is_sorted_by_key(|f| f.0), "{}", l.kind);
            assert!([l.vectors, l.domains, l.bools, l.ints].iter().all(|n| n.is_sorted()), "{}", l.kind);
        }
        let all: Vec<EditAction> = LAYOUTS.iter().map(empty_action).collect();
        let list = ActionList::load(&compile(&all).unwrap()).unwrap();
        assert_eq!(list.actions.len(), 29);
        assert!(list.actions.iter().zip(&all).all(|(a, e)| *a == e.compile().unwrap()));
    }

    #[test]
    fn numbers() {
        let c = config("[a]\nn = 4294967295\nf = 1.5e1x\nv = 1,2.5\nw = 1,x,3\nb = TRUE_x\nc = Yes\nempty\n");
        let v = Values::new(&c, "a");
        assert_eq!(v.u32("n"), Ok(i32::MAX as u32));
        assert_eq!(v.f32("f"), Ok(15.0));
        assert_eq!(v.vec3("v"), Ok(Vec3 { x: 1.0, y: 2.5, z: 0.0 }));
        assert_eq!(v.vec2("w"), Ok([1.0, 0.0]));
        assert_eq!((v.bool("b"), v.bool("c")), (Ok(0), Ok(1)));
        assert_eq!(v.name("empty"), Ok(None));
        assert!(v.i32("empty").is_err());
        assert_eq!(fixed(-0.0), "-0.000000");
        assert_eq!(fixed(1e16), "10000000272564224.000000");
        assert_eq!(fixed(f32::INFINITY), "inf");
    }

    #[test]
    fn a_library_of_files_and_an_archive() {
        let smoke = config(
            "[_effect]\nmax_particles = 32\nflags = 1\naction_count = 1\n[sprite]\nshader = s\ntexture = t\\x\n\
             [action_0000]\naction_type = 10\nversion = 1\naction_name = old\nflags = 1\nflt_0000 = 2.5\nbool_0000 = off\n",
        );
        let fire = config(
            "[_group]\nflags = 0\neffects_count = 1\ntimelimit = 4\n[effect_0000]\neffect_name = fx\\smoke\non_play_child =\n\
             on_birth_child =\non_death_child =\ntime0 = 0\ntime1 = 3\nflags = 4\n",
        );
        let mut lib = Library::default();
        lib.add_file(b"fx\\smoke.pe", &smoke).unwrap();
        lib.add_file(b"fx\\fire.PG", &fire).unwrap();
        assert_eq!(lib.finish(None), Ok(true));
        let archive = lib.save();

        let mut again = Library::default();
        assert_eq!(again.finish(Some(&archive)), Ok(true));
        assert_eq!(again.effects, lib.effects);
        assert_eq!(again.save(), archive);
        assert_eq!(again.find_effect(b"fx\\smoke"), Some(0));
        assert_eq!(again.find_effect(b"fx\\fire"), None);
        assert_eq!(again.find_group(b"fx\\fire"), Some(0));
        let actions = ActionList::load(&again.effects[0].actions).unwrap().actions;
        assert_eq!(actions[0].kind, Kind::KillOld { age_limit: 2.5, kill_less_than: 0 });

        // a loose file wins over the archive
        let changed = config("[_effect]\nmax_particles = 5\nflags = 0\naction_count = 0\n");
        let mut both = Library::default();
        both.add_file(b"fx\\smoke.pe", &changed).unwrap();
        assert_eq!(both.finish(Some(&archive)), Ok(true));
        assert_eq!((both.effects.len(), both.effects[0].max_particles), (1, 5));
    }

    #[test]
    fn damaged_definitions_are_left_out() {
        let good = "[_effect]\nmax_particles = 5\nflags = 0\naction_count = 0\n";
        let bad = "[_effect]\nmax_particles = 5\nflags = 0\naction_count = 1\n[action_0000]\naction_type = 77\n";
        let mut lib = Library::default();
        assert_eq!(lib.read_file(b"a.pe", &config(good)), Ok(()));
        assert_eq!(lib.read_file(b"b.pe", &config(bad)), Ok(()));
        assert_eq!(lib.read_file(b"c.pe", &config(good)), Ok(()));
        assert_eq!(lib.read_archive(None), Ok(true));
        assert_eq!((lib.effects.len(), lib.loose_names.len()), (3, 3));
        assert_eq!(lib.effects[1], EffectDef::nothing(name_from(b"b"))); // somebody may ask for it
        lib.effects.remove(1);
        assert_eq!(lib.problems, [c"b.pe: there is no action of type 77".to_owned()]);
        assert!(lib.read_file(b"d.pe", &config("[_effect]\nflags = 0\n")).is_err()); // the C++ stops too
        assert_eq!(lib.problems[1], c"d.pe: [_effect] has no value for max_particles".to_owned());

        // Too many bytes for the flags do no harm. One that cannot be unpacked is left out.
        let mut archive = Out::default();
        archive.chunk(library_chunk::VERSION, |w| w.u16(Library::VERSION));
        archive.chunk(library_chunk::EFFECTS, |w| {
            w.chunk(0, |w| lib.effects[0].save(w));
            w.chunk(1, |w| {
                w.chunk(effect_chunk::VERSION, |w| w.u16(EffectDef::VERSION));
                w.chunk(effect_chunk::NAME, |w| w.name(&name_from(b"wide")));
                w.chunk(effect_chunk::EFFECT_DATA, |w| w.u32(5));
                w.chunk(effect_chunk::ACTION_LIST, |w| w.u32(0));
                w.chunk(effect_chunk::FLAGS, |w| w.0.extend([0; 5]));
            });
            w.chunk(2 | 1 << 31, |w| w.0.extend([1, 0, 0]));
            w.chunk(3, |w| lib.effects[1].save(w));
        });
        let mut read = Library::default();
        assert_eq!(read.read_archive(Some(&archive.0)), Ok(true));
        assert_eq!(read.effects.pop().map(|e| (e.name, e.max_particles, e.flags)), Some((name_from(b"wide"), 5, 0)));
        assert_eq!(read.effects, lib.effects);
        assert_eq!(read.problems.len(), 1);
        for cut in 1..archive.0.len() {
            let _ = Library::default().read_archive(Some(&archive.0[..cut]));
        }
        let mut read = Library::default();
        assert_eq!(read.read_archive(Some(&archive.0[..archive.0.len() - 1])), Ok(true));
        assert_eq!(read.effects.len(), 3); // zeros behind the file

        let mut read = Library { effects: vec![EffectDef { actions: vec![1, 0, 0, 0, 99, 0, 0, 0], ..lib.effects[0].clone() }], ..Default::default() };
        assert_eq!(read.read_archive(None), Ok(true));
        assert_eq!((&read.effects[0], &read.problems[0]), (&EffectDef::nothing(name_from(b"a")), &c"effect a: its actions are damaged".to_owned()));
    }

    #[test]
    fn damaged_files_are_refused() {
        let missing = Library::default().add_file(b"a.pe", &config("[_effect]\nflags = 0\n"));
        assert_eq!(missing, Err(DefError::MissingKey { section: "_effect".into(), key: "max_particles".into() }));
        assert_eq!(Library::default().finish(Some(b"")), Err(DefError::MissingChunk(1)));
        let mut lib = Library::default();
        lib.add_file(b"a.pe", &config("[_effect]\nmax_particles = 5\nflags = 0\naction_count = 0\n")).unwrap();
        let archive = lib.save();
        for cut in 1..archive.len() {
            // no panic, whatever is missing
            let _ = Library::default().finish(Some(&archive[..cut]));
        }
    }
}
