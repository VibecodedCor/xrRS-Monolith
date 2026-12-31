//! Files of a level that the game reads when it is loaded: the particles that always play at their place
//! (`level.ps_static`), and what else a level keeps until its end. Port of parts of `CLevel` in `src/xrGame/Level.cpp` and
//! `Level_load.cpp`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::core_code::stream::{Chunk, Error, Reader};
use crate::handles::{Particles, Sound};
use crate::level_client::bare_name;
use crate::math::{Matrix, Vec3};
use core::ffi::CStr;
use std::collections::btree_map::{BTreeMap, Entry};
use std::ffi::CString;

/// Longest name of particles, with its end
const NAME_ROOM: usize = 256;
/// They play a little above their place
const LIFT: f32 = 0.01;

/// What a chunk says of particles: in which kinds of game they play, unless in all, their name with its end, and their place.
///
/// A chunk may say that it is shorter than what is in it: a mod changed the name of particles without the size (Anguish,
/// `l01_escape`). C++ read on into the file, so these play too, unless what is there cannot be a name and a place.
fn particles(chunk: &Chunk, has_games: bool) -> Result<(Option<u32>, Vec<u8>, [f32; 16]), Error> {
    let mut chunk = chunk.reader();
    let games = if has_games { Some(chunk.r_u16()? as u32) } else { None };
    let name = chunk.r_string_z()?;
    if name.len() >= NAME_ROOM {
        return Err(Error::DestTooSmall);
    }
    let mut transform = chunk.r_floats::<16>()?;
    if chunk.elapsed() < 0 {
        let named = !name.is_empty() && name.iter().all(|c| matches!(c, b' '..=b'~'));
        if !(named && transform.iter().all(|x| x.is_finite()) && transform[15] == 1.0) {
            return Err(Error::OutOfBounds);
        }
    }
    transform[13] += LIFT;
    Ok((games, [name, b"\0"].concat(), transform))
}

/// Each of the level's particles that plays in a game of the kind `game`, with its name and place. Tells how many are
/// damaged and left out.
///
/// The first chunk can have a version. From version 1 on particles say in which kinds of game they play.
fn static_particles(bytes: &[u8], game: u32, mut place: impl FnMut(&[u8], &[f32; 16])) -> Result<u32, Error> {
    let mut file = Reader::new(bytes)?;
    let (mut version, mut end, mut damaged) = (0, None, 0);
    while let Some((id, chunk)) = file.open_chunk_iterator(end)? {
        end = Some(chunk.end);
        if id == 0 && chunk.data().len() == 4 {
            version = chunk.reader().r_u32()?;
            continue;
        }
        match particles(&chunk, version > 0) {
            Ok((games, name, transform)) if games.is_none_or(|games| games & game != 0) => place(&name, &transform),
            Ok(_) => {}
            Err(_) => damaged += 1,
        }
    }
    Ok(damaged)
}

/// What a level has for as long as it is there. Its particles go before its sounds.
#[allow(dead_code)] // The particles only have to be there.
pub struct Things {
    particles: Vec<Particles>,
    /// By [`bare_name`]. Nobody plays them: whoever wants one of them later has its file at once.
    sounds: BTreeMap<CString, Sound>,
}

impl Things {
    pub fn new() -> Things {
        Things { particles: Vec::new(), sounds: BTreeMap::new() }
    }

    /// `CLevel::PrefetchSound`
    pub fn prefetch(&mut self, name: &[u8]) {
        let name = CString::new(bare_name(name)).unwrap_or_default();
        if let Entry::Vacant(place) = self.sounds.entry(name) {
            let sound = Sound::new(place.key());
            place.insert(sound);
        }
    }

    /// The particles of `level.ps_static` begin to play. How many are left out because they are damaged. If the file itself is, all
    /// behind that place count as one.
    pub fn play_static_particles(&mut self, file: &[u8], game: u32) -> u32 {
        let place = |name: &[u8], transform: &[f32; 16]| {
            let particles = Particles::of_level(CStr::from_bytes_until_nul(name).unwrap_or_default());
            // SAFETY: a matrix is sixteen numbers.
            particles.move_to(&unsafe { core::mem::transmute::<[f32; 16], Matrix>(*transform) }, &Vec3::ZERO);
            particles.play();
            self.particles.push(particles);
        };
        static_particles(file, game, place).unwrap_or(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of version 1 with one chunk for each: its name, and how much shorter it says to be
    fn file(ones: &[(&[u8], usize)]) -> Vec<u8> {
        let mut to = [0u32, 4, 1].map(u32::to_le_bytes).concat();
        for (i, &(name, short)) in ones.iter().enumerate() {
            let mut place = [0f32; 16];
            place[12..].copy_from_slice(&[1.0, 2.0, 3.0, 1.0]);
            let what = [b"\xff\xff", name, b"\0", &place.map(f32::to_le_bytes).concat()].concat();
            to.extend([i as u32 + 1, (what.len() - short) as u32].map(u32::to_le_bytes).concat());
            to.extend(what);
        }
        to
    }

    fn placed(file: &[u8]) -> (Vec<Vec<u8>>, u32) {
        let mut names = Vec::new();
        let damaged = static_particles(file, 1, |name, place| {
            assert_eq!(place[13], 2.0 + LIFT);
            names.push(name.to_vec());
        });
        (names, damaged.unwrap())
    }

    #[test]
    fn a_longer_name_without_its_size_still_plays() {
        let two = file(&[(b"fire\\one", 0), (b"idle\\two", 6)]);
        assert_eq!(placed(&two), (vec![b"fire\\one\0".to_vec(), b"idle\\two\0".to_vec()], 0));
    }

    #[test]
    fn what_is_not_in_the_file_is_left_out() {
        let mut cut = file(&[(b"fire\\one", 0), (b"idle\\two", 6)]);
        cut.truncate(cut.len() - 6);
        assert_eq!(placed(&cut), (vec![b"fire\\one\0".to_vec()], 1));
    }
}
