//! Motion files (`.omf`, and `.ogf` models with their own motions), ported from
//! `motions_value::load`, `CMotionDef::Load` and `motion_marks` in `src/xrEngine/SkeletonMotions.cpp`.
//!
//! [`read`] turns the two chunks of a file into plain lists. [`super::animation::store`] keeps what is in them.
//!
//! What the C++ read, this reads to the same effect, and it stops the game ([`Problem`]) only where the C++ did. Where the
//! C++ went on with what happened to be in memory, there is something harmless instead, and [`MotionFile::damage`] says so.

use crate::core_code::stream::Reader;
use crate::math::scalar::i_floor;
use crate::math::Vec3;

use super::animation::{R_KEY_ABSENT, T_KEY_16_BIT, T_KEY_PRESENT};

/// `xrOGF_SMParamsVersion`: the newest file the engine knows.
const NEWEST_VERSION: u16 = 4;
/// `CPartition::create` makes one more than `MAX_PARTS`. With another one the C++ never came to an end.
pub const MOST_PARTS: usize = 6;
/// `BI_NONE`
pub const NO_BONE: u16 = u16::MAX;
/// `esmFX`: an effect on top of other motions, not a cycle.
const FX: u32 = 1 << 0;
/// The longest text that fits into a `string128`
const LONGEST_NAME: usize = 127;
/// The number of a motion has 16 bits.
const MOST_MOTIONS: u32 = 0x10000;

/// Why the game stops at a file, or does not take it. The numbers are those of `XrRsMotionProblem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Problem {
    /// No chunk `OGF_S_SMPARAMS`: a model older than this engine
    TooOld = 1,
    TooNew = 2,
    /// The chunk that says how many motions there are has the wrong size
    BadCount = 3,
    /// One of the motions is not in the file
    NoMotion = 4,
    /// It does not stop the game, but the file is not for this model: a bone of it is missing, or the file has no motions
    Unfit = 5,
}

/// What is wrong with a file that is used all the same. The numbers are those of `XrRsMotionProblem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Damage {
    /// What comes after the end is not there, or does not move.
    EndsEarly = 16,
    /// Only the first [`MOST_PARTS`] are used.
    ManyParts = 17,
    /// The file numbers its bones higher than the model has some.
    BadBone = 18,
    LongName = 19,
    ManyMotions = 20,
    /// Nothing says how many motions there are, so there are none, as in the C++.
    NoCount = 21,
}

/// Bones that move together, such as the legs. `CPartDef`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Where the name starts in [`MotionFile::text`].
    pub name: u32,
    /// In [`MotionFile::part_bones`].
    pub first_bone: u32,
    pub bones: u32,
}

/// How a motion is played. `CMotionDef`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Def {
    pub name: u32,
    pub is_fx: bool,
    /// In [`MotionFile::marks`].
    pub first_mark: u32,
    pub marks: u32,
    pub bone_or_part: u16,
    pub motion: u16,
    pub speed: u16,
    pub power: u16,
    pub accrue: u16,
    pub falloff: u16,
    pub flags: u16,
}

/// Named moments of a motion, such as steps. `motion_marks`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub name: u32,
    /// In [`MotionFile::intervals`].
    pub first_interval: u32,
    pub intervals: u32,
}

/// From, to, in seconds.
pub type Interval = [f32; 2];

/// One motion of one bone. `CMotion`. The keys stay in the file: these are distances from the
/// start of the motions chunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub bone: u32,
    pub motion: u32,
    pub flags: u32,
    /// Keys of the motion. A turn that never changes has one key all the same.
    pub count: u32,
    /// `None` if there is nothing about it in the file.
    pub turns: Option<u32>,
    /// Checksum of the turns as the file has it, 0 for a turn that never changes.
    pub turns_crc: u32,
    pub places: u32,
    pub places_crc: u32,
    pub init_t: Vec3,
    pub size_t: Vec3,
}

#[derive(Default, Debug, PartialEq)]
pub struct MotionFile {
    /// All names, each with a zero after it.
    pub text: Vec<u8>,
    pub parts: Vec<Part>,
    /// Numbers of bones, `BI_NONE` for one that the model does not have.
    pub part_bones: Vec<u32>,
    pub defs: Vec<Def>,
    pub marks: Vec<Mark>,
    pub intervals: Vec<Interval>,
    /// How many motions each bone gets.
    pub motions: u32,
    pub tracks: Vec<Track>,
    /// The first there was
    pub damage: Option<Damage>,
}

/// The file has come to its end.
struct End;

/// `CMotionDef::Quantize`: 0 to 100 as 16 bits.
fn quantize(v: f32) -> u16 {
    i_floor(v * 655.35).clamp(0, 65535) as u16
}

impl MotionFile {
    fn note(&mut self, damage: Damage) {
        self.damage.get_or_insert(damage);
    }

    /// Keeps a name, up to its first zero.
    fn keep(&mut self, name: &[u8], lower: bool) -> u32 {
        let at = self.text.len() as u32;
        self.text.extend(name.iter().take_while(|&&b| b != 0).map(|b| if lower { b.to_ascii_lowercase() } else { *b }));
        self.text.push(0);
        at
    }
    /// `r_stringZ` into a `string128`. The C++ wrote longer ones past its end.
    fn name<'a>(&mut self, r: &mut Reader<'a>) -> &'a [u8] {
        let name = r.any_string_z_in_chunk();
        if name.len() > LONGEST_NAME {
            self.note(Damage::LongName);
        }
        &name[..name.len().min(LONGEST_NAME)]
    }

    /// The chunk `OGF_S_SMPARAMS`. Fills in which bone of the model each bone of the file is.
    fn read_params(&mut self, r: &mut Reader, remap: &mut [u16], bone_of: impl Fn(&[u8]) -> Option<u16>) -> Result<(), End> {
        let version = r.r_u16().map_err(|_| End)?;
        for part in 0..r.r_u16().map_err(|_| End)? {
            let name = self.name(r);
            let name = self.keep(name, true);
            let count = r.r_u16().map_err(|_| End)?;
            let first_bone = self.part_bones.len() as u32;
            let used = usize::from(part) < MOST_PARTS;
            if used {
                self.parts.push(Part { name, first_bone, bones: 0 });
            } else {
                self.note(Damage::ManyParts);
            }
            for _ in 0..count {
                let name = self.name(r);
                let index = r.r_u32().map_err(|_| End)? as u16;
                let bone = bone_of(name).unwrap_or(NO_BONE);
                if used {
                    self.part_bones.push(bone.into());
                    self.parts[usize::from(part)].bones += 1;
                }
                match remap.get_mut(usize::from(index)) {
                    Some(place) => *place = bone,
                    None => self.note(Damage::BadBone),
                }
            }
        }
        for _ in 0..r.r_u16().map_err(|_| End)? {
            let name = self.name(r);
            let name = self.keep(name, true);
            self.read_def(r, name, version)?;
        }
        Ok(())
    }

    /// `CMotionDef::Load`
    fn read_def(&mut self, r: &mut Reader, name: u32, version: u16) -> Result<(), End> {
        let flags = r.r_u32().map_err(|_| End)?;
        let bone_or_part = r.r_u16().map_err(|_| End)?;
        let motion = r.r_u16().map_err(|_| End)?;
        let [speed, power, accrue, mut falloff] = r.r_floats().map_err(|_| End)?.map(quantize);
        if flags & FX == 0 && falloff >= accrue {
            falloff = accrue.wrapping_sub(1);
        }
        let at = self.defs.len();
        self.defs.push(Def {
            name,
            is_fx: flags & FX != 0,
            first_mark: self.marks.len() as u32,
            marks: 0,
            bone_or_part,
            motion,
            speed,
            power,
            accrue,
            falloff,
            flags: flags as u16,
        });
        if version < 4 {
            return Ok(());
        }
        for _ in 0..r.r_u32().map_err(|_| End)? {
            let name = self.keep(r.any_string(), false);
            let count = r.r_u32().map_err(|_| End)?;
            self.marks.push(Mark { name, first_interval: self.intervals.len() as u32, intervals: 0 });
            self.defs[at].marks += 1;
            for _ in 0..count {
                self.intervals.push(r.r_floats().map_err(|_| End)?);
                if let Some(mark) = self.marks.last_mut() {
                    mark.intervals += 1;
                }
            }
        }
        Ok(())
    }

    /// The chunk `OGF_S_MOTIONS`
    fn read_motions(&mut self, mut r: Reader, remap: &[u16]) -> Result<(), Problem> {
        let count = match r.find_chunk(0).filter(|c| c.size != 0) {
            Some(c) if c.size != 4 => return Err(Problem::BadCount),
            Some(_) => r.r_u32().unwrap_or_else(|_| {
                self.note(Damage::EndsEarly);
                0
            }),
            None => {
                self.note(Damage::NoCount);
                0
            }
        };
        self.motions = count.min(MOST_MOTIONS);
        if count > MOST_MOTIONS {
            self.note(Damage::ManyMotions);
        }
        // Those that do not fit into the number are there, without keys.
        for motion in 0..count as u16 as u32 {
            r.find_chunk(motion + 1).filter(|c| c.size != 0).ok_or(Problem::NoMotion)?;
            self.name(&mut r);
            let count = r.r_u32().unwrap_or(0);
            let mut there = true;
            for &bone in remap {
                if usize::from(bone) >= remap.len() {
                    return Err(Problem::Unfit);
                }
                let track = if there { track(&mut r, bone.into(), motion, count) } else { None };
                there = track.is_some();
                self.tracks.push(track.unwrap_or(Track { bone: bone.into(), motion, ..Track::STILL }));
            }
            if !there {
                self.note(Damage::EndsEarly);
            }
        }
        Ok(())
    }
}

impl Track {
    /// The bone stays where its parent is.
    const STILL: Track = Track {
        bone: 0,
        motion: 0,
        flags: R_KEY_ABSENT,
        count: 1,
        turns: None,
        turns_crc: 0,
        places: 0,
        places_crc: 0,
        init_t: Vec3::ZERO,
        size_t: Vec3::ZERO,
    };
}

/// One bone of a motion with `count` keys. `None` if the file ends before.
fn track(r: &mut Reader, bone: u32, motion: u32, count: u32) -> Option<Track> {
    let flags = r.r_u8().ok()?.into();
    let keys = |r: &mut Reader, crc: bool, count: u32, size: u32| -> Option<(u32, u32)> {
        let crc = if crc { r.r_u32().ok()? } else { 0 };
        let at = r.tell() as u32;
        r.r(count.checked_mul(size)?.try_into().ok()?).ok()?;
        Some((at, crc))
    };
    let (turns, turns_crc) = if flags & R_KEY_ABSENT != 0 { keys(r, false, 1, 8)? } else { keys(r, true, count, 8)? };
    let (mut places, mut places_crc, mut size_t) = (0, 0, Vec3::ZERO);
    if flags & T_KEY_PRESENT != 0 {
        (places, places_crc) = keys(r, true, count, if flags & T_KEY_16_BIT != 0 { 6 } else { 3 })?;
        size_t = Vec3::from(r.r_floats::<3>().ok()?);
    }
    let init_t = Vec3::from(r.r_floats::<3>().ok()?);
    Some(Track { bone, motion, flags, count, turns: Some(turns), turns_crc, places, places_crc, init_t, size_t })
}

/// Reads the unpacked chunks `OGF_S_SMPARAMS` and `OGF_S_MOTIONS` for a model with `bones` bones. `bone_of` finds one by
/// its name.
pub fn read(params: Option<Reader>, motions: Option<Reader>, bones: usize, bone_of: impl Fn(&[u8]) -> Option<u16>) -> Result<MotionFile, Problem> {
    let mut file = MotionFile::default();
    let mut r = params.ok_or(Problem::TooOld)?;
    if r.r_u16().is_ok_and(|version| version > NEWEST_VERSION) {
        return Err(Problem::TooNew);
    }
    r.rewind();
    let mut remap = vec![NO_BONE; bones];
    if file.read_params(&mut r, &mut remap, bone_of).is_err() {
        file.note(Damage::EndsEarly);
    }
    file.read_motions(motions.ok_or(Problem::Unfit)?, &remap)?;
    Ok(file)
}

// ---- marks -------------------------------------------------------------------------------

/// `motion_marks::pick_mark`: the interval that `t` is in. They are sorted by their start.
pub fn pick_mark(intervals: &[Interval], t: f32) -> Option<usize> {
    for (i, &[from, to]) in intervals.iter().enumerate() {
        if from <= t && to >= t {
            return Some(i);
        }
        if from > t {
            break;
        }
    }
    None
}

/// `motion_marks::is_mark_between`
pub fn is_mark_between(intervals: &[Interval], t0: f32, t1: f32) -> bool {
    for &[from, to] in intervals {
        if from == t0 {
            return true;
        }
        if from > t0 {
            return to <= t1 || from <= t1;
        }
        // Not `to >= t0`, which would be another answer for NaN.
        if to < t0 {
            continue;
        }
        return true;
    }
    false
}

/// `motion_marks::time_to_next_mark`: `f32::MAX` if there is none.
pub fn time_to_next_mark(intervals: &[Interval], time: f32) -> f32 {
    let mut nearest = f32::MAX;
    for &[from, _] in intervals {
        let distance = from - time;
        if distance > 0.0 && distance < nearest {
            nearest = distance;
        }
    }
    nearest
}

// ---- C interface, declared for C++ in src/xrEngine/xr_rs_motion.h -------------------------

/// For the rigs, which have the intervals from C++
///
/// # Safety
/// `list` must be `count` intervals.
#[cfg(not(windows))]
#[no_mangle]
pub unsafe extern "C" fn xr_rs_marks_between(list: *const Interval, count: u32, t0: f32, t1: f32) -> i32 {
    let list = if count == 0 { &[] } else { core::slice::from_raw_parts(list, count as usize) };
    is_mark_between(list, t0, t1).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One part of two bones, one motion of two keys.
    fn file() -> (Vec<u8>, Vec<u8>) {
        let mut p = Vec::new();
        for v in [4u16, 1] {
            p.extend(v.to_le_bytes());
        }
        p.extend(b"Legs\0\x02\0left\0\x01\0\0\0right\0\0\0\0\0");
        p.extend(b"\x01\0Walk\0\x02\0\0\0\0\0\0\0");
        for v in [1.0f32, 1.0, 2.0, 5.0] {
            p.extend(v.to_le_bytes());
        }
        p.extend(b"\x01\0\0\0Step\r\n\x01\0\0\0");
        for v in [0.5f32, 0.75] {
            p.extend(v.to_le_bytes());
        }
        let mut body = b"walk\0\x02\0\0\0".to_vec();
        for _ in 0..2 {
            body.push(R_KEY_ABSENT as u8);
            body.extend([1; 8]);
            body.extend([0; 12]);
        }
        let mut m = b"\0\0\0\0\x04\0\0\0\x01\0\0\0\x01\0\0\0".to_vec();
        m.extend((body.len() as u32).to_le_bytes());
        m.extend(body);
        (p, m)
    }

    fn read(params: &[u8], motions: Option<&[u8]>, bones: &[&[u8]]) -> Result<MotionFile, Problem> {
        super::read(Reader::new(params).ok(), motions.map(|m| Reader::new(m).unwrap()), bones.len(), |name| bones.iter().position(|&b| b == name).map(|b| b as u16))
    }

    #[test]
    fn reads_a_file() {
        let (p, m) = file();
        let Ok(f) = read(&p, Some(&m), &[b"left", b"right"]) else { panic!() };
        assert_eq!(f.text, b"legs\0walk\0Step\0");
        assert_eq!(f.part_bones, [0, 1]);
        assert_eq!((f.defs[0].speed, f.defs[0].falloff, f.defs[0].accrue), (655, 1309, 1310));
        assert_eq!(f.intervals, [[0.5, 0.75]]);
        assert_eq!(f.tracks.iter().map(|t| t.bone).collect::<Vec<_>>(), [1, 0]);
        assert_eq!((f.tracks[0].count, f.damage), (2, None));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let (p, m) = file();
        assert_eq!(read(&p, None, &[b"left", b"right"]), Err(Problem::Unfit));
        assert_eq!(read(&p, Some(&m), &[b"left", b"tail"]), Err(Problem::Unfit));
        assert_eq!(read(b"\x05\0", Some(&m), &[b"left", b"right"]), Err(Problem::TooNew));
        assert_eq!(read(&p, Some(&m[..12]), &[b"left", b"right"]), Err(Problem::NoMotion));
    }

    #[test]
    fn goes_on_with_what_is_there() {
        let (p, m) = file();
        // The last moment is cut off.
        let f = read(&p[..p.len() - 1], Some(&m), &[b"left", b"right"]).unwrap();
        assert_eq!((f.damage, f.defs[0].marks, f.marks[0].intervals), (Some(Damage::EndsEarly), 1, 0));
        // The last bone is.
        let f = read(&p, Some(&m[..m.len() - 1]), &[b"left", b"right"]).unwrap();
        assert_eq!((f.damage, f.tracks[0].turns.is_some(), f.tracks[1].turns), (Some(Damage::EndsEarly), true, None));
        // More bones than the model has: only that of the model moves.
        let f = read(&p, Some(&m), &[b"right"]).unwrap();
        assert_eq!((f.damage, f.part_bones, f.tracks.len()), (Some(Damage::BadBone), vec![u32::from(NO_BONE), 0], 1));
    }

    #[test]
    fn marks() {
        let list = [[1.0, 2.0], [3.0, 4.0]];
        assert_eq!((pick_mark(&list, 3.5), pick_mark(&list, 2.5)), (Some(1), None));
        assert!(is_mark_between(&list, 2.5, 3.0) && !is_mark_between(&list, 2.25, 2.5));
        assert_eq!(time_to_next_mark(&list, 1.0), 2.0);
        assert_eq!(time_to_next_mark(&list, 3.0), f32::MAX);
    }
}
