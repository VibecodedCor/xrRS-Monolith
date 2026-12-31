//! Sounds that belong to a level, and its music: `CLevelSoundManager`. The sounds themselves are the engine's.

use super::calls::{self, Sound, Who, LOOPED};
use super::{random, yes, Ask, Game};
use crate::configs::Item;
use crate::core_code::stream;
use crate::math::scalar::i_floor;
use crate::math::Vec3;
use crate::num::{scan_fields, Field};
use core::cell::Cell;
use std::ffi::CStr;

/// `Ivector2`: from and to.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Span {
    x: i32,
    y: i32,
}

impl Span {
    const ZERO: Span = Span { x: 0, y: 0 };
}

/// `SStaticSound` without its sound.
#[derive(Clone, Copy, PartialEq, Debug)]
struct StaticSound {
    /// The time of day when it is heard, in ms.
    active: Span,
    play: Span,
    pause: Span,
    next_time: u32,
    stop_time: u32,
    position: Vec3,
    volume: f32,
    freq: f32,
}

/// Reads a sound of `level.snd_static`: its name, and the rest, 0 where the data ends too early. None if the name has no end.
fn read_static(data: &[u8]) -> Option<(&CStr, StaticSound)> {
    let name = CStr::from_bytes_until_nul(data).ok()?;
    let rest = &data[name.to_bytes_with_nul().len()..];
    let mut numbers = [0; 44];
    let there = rest.len().min(numbers.len());
    numbers[..there].copy_from_slice(&rest[..there]);
    let word = |i: usize| u32::from_le_bytes([numbers[i * 4], numbers[i * 4 + 1], numbers[i * 4 + 2], numbers[i * 4 + 3]]);
    let float = |i| f32::from_bits(word(i));
    let span = |i| Span { x: word(i) as i32, y: word(i + 1) as i32 };
    let sound = StaticSound {
        active: span(5),
        play: span(7),
        pause: span(9),
        next_time: 0,
        stop_time: 0,
        position: Vec3 { x: float(0), y: float(1), z: float(2) },
        volume: float(3),
        freq: float(4),
    };
    Some((name, sound))
}

const NEVER: u32 = u32::MAX;

impl StaticSound {
    fn update(&mut self, game_time: u32, now: u32, game: Game) {
        let time = game_time as i32;
        if self.active != Span::ZERO && !(time >= self.active.x && time < self.active.y) {
            if yes(game, Ask::Playing, 0) {
                game(Ask::Stop, 0);
            }
            return;
        }
        if yes(game, Ask::Playing, 0) {
            if now >= self.stop_time {
                game(Ask::Stop, 0);
            }
        } else if self.pause == Span::ZERO {
            game(Ask::Play, 1);
            self.stop_time = NEVER;
        } else if now >= self.next_time {
            if self.play == Span::ZERO {
                game(Ask::Play, 0);
                let length = f32::from_bits(game(Ask::Length, 0) as u32);
                self.stop_time = NEVER;
                self.next_time = now.wrapping_add(i_floor(length * 1000.0) as u32);
            } else {
                game(Ask::Play, 1);
                self.stop_time = now.wrapping_add(random(game, self.play.x, self.play.y) as u32);
                self.next_time = self.stop_time;
            }
            let pause = random(game, self.pause.x, self.pause.y);
            self.next_time = self.next_time.wrapping_add(pause as u32);
        }
    }
}

/// When a music track may play: part of `SMusicTrack`.
#[derive(Clone, Copy, PartialEq, Debug)]
struct TrackTimes {
    /// The time of day, in ms. May go past midnight.
    active: Span,
    /// The silence after it, in ms.
    pause: Span,
}

/// `SMusicTrack::Load`: the times and the volume.
fn parse_track(params: &[u8]) -> (TrackTimes, f32) {
    let (mut active, mut pause, mut volume) = (Span::ZERO, Span::ZERO, 1.0);
    scan_fields(
        params,
        &mut [
            Field::Int(&mut active.x),
            Field::Int(&mut active.y),
            Field::Float(&mut volume),
            Field::Int(&mut pause.x),
            Field::Int(&mut pause.y),
        ],
    );
    if pause.x == pause.y {
        pause.y = pause.y.wrapping_add(1);
    }
    let times = |s: Span, by: i32| Span { x: s.x.wrapping_mul(by), y: s.y.wrapping_mul(by) };
    let hours_to_ms = 60 * 60 * 1000;
    (TrackTimes { active: times(active, hours_to_ms), pause: times(pause, 1000) }, volume)
}

impl TrackTimes {
    /// `SMusicTrack::in`.
    fn is_time(&self, game_time: u32) -> bool {
        let Span { x, y } = self.active;
        let time = game_time as i32;
        if x == 0 && y != 0 {
            true
        } else if y >= x {
            time >= x && time < y
        } else {
            time >= x || time <= y
        }
    }
}

/// What music goes by
struct Music<'a> {
    /// The track that plays, or -1.
    current: &'a mut i32,
    next_time: &'a mut u32,
    /// The tracks that were played since the last shuffle.
    played: &'a mut Vec<u32>,
}

/// The music half of `CLevelSoundManager::Update`. `times` tells when a track may play.
fn update_music(m: Music, count: u32, times: impl Fn(u32) -> TrackTimes, skip: bool, game_time: u32, now: u32, game: Game) {
    if count == 0 {
        return;
    }
    let skipped = if skip { *m.current } else { -1 };
    if skip {
        if *m.current >= 0 {
            game(Ask::Stop, *m.current as u32);
        }
        *m.current = -1;
        *m.next_time = 0;
    }

    if *m.current < 0 && now > *m.next_time {
        let is_time = |k: u32| times(k).is_time(game_time);
        let mut next = None;
        for k in 0..count {
            if yes(game, Ask::Playing, k) {
                game(Ask::Stop, k);
            }
            if next.is_none() && is_time(k) && !m.played.contains(&k) {
                next = Some(k);
            }
        }
        // a skip starts the next round right away
        if skip && next.is_none() {
            m.played.clear();
            next = (0..count).find(|&k| k as i32 != skipped && is_time(k));
            if next.is_none() && skipped >= 0 && is_time(skipped as u32) {
                next = Some(skipped as u32);
            }
        }
        if let Some(k) = next {
            *m.current = k as i32;
            game(Ask::Play, k);
            m.played.push(k);
        } else {
            m.played.clear();
            game(Ask::Shuffle, 0);
            *m.next_time = now.wrapping_add(10000);
        }
    }

    if *m.current >= 0 && !yes(game, Ask::Playing, *m.current as u32) {
        let pause = times(*m.current as u32).pause;
        *m.current = -1;
        *m.next_time = now;
        if pause != Span::ZERO {
            *m.next_time = now.wrapping_add(random(game, pause.x, pause.y) as u32);
        }
    }
}

struct Track {
    sound: Sound,
    times: TrackTimes,
    volume: f32,
}

/// `CLevelSoundManager`
#[derive(Default)]
pub struct LevelSounds {
    statics: Vec<(Sound, StaticSound)>,
    tracks: Vec<Track>,
    /// The track that plays, or -1
    current: i32,
    next_time: u32,
    played: Vec<u32>,
}

/// `sg_SourceType`: the type is in the file. `sg_Undefined`: none
const TYPE_OF_FILE: i32 = -1;
const NO_TYPE: i32 = 0;

impl LevelSounds {
    /// A level begins.
    pub fn begin(&mut self) {
        self.current = -1;
    }

    /// The sounds of the file `level.snd_static`
    pub fn add_statics(&mut self, file: &[u8]) -> Result<(), stream::Error> {
        let mut file = stream::Reader::new(file)?;
        let mut end = None;
        while let Some((_, sound)) = file.open_chunk_iterator(end)? {
            end = Some(sound.end);
            let mut sound = sound.reader();
            if sound.find_chunk(0).is_none() {
                calls::fatal("level.snd_static is damaged");
            }
            let from = (sound.tell() as usize).min(sound.memory().len());
            self.add_static(&sound.memory()[from..]);
        }
        Ok(())
    }

    /// The tracks of a section with files and their times, in any order
    pub fn add_tracks(&mut self, tracks: &[Item]) {
        for i in calls::shuffled(tracks.len() as u32) {
            let track = &tracks[i as usize];
            self.add_track(track.first.c_str().unwrap_or_default(), track.second.text());
        }
    }

    pub fn add_static(&mut self, data: &[u8]) {
        match read_static(data) {
            Some((name, sound)) => self.statics.push((calls::create(name, false, TYPE_OF_FILE), sound)),
            None => calls::fatal("level.snd_static is cut off"),
        }
    }

    pub fn add_track(&mut self, name: &CStr, params: &[u8]) {
        let (times, volume) = parse_track(params);
        self.tracks.push(Track { sound: calls::create(name, true, NO_TYPE), times, volume });
    }

    pub fn clear(&mut self) {
        self.statics.drain(..).for_each(|(sound, _)| calls::free(sound));
        self.tracks.drain(..).for_each(|track| calls::free(track.sound));
        self.played.clear();
    }

    /// `skip`: another track is wanted.
    pub fn update(&mut self, skip: bool, game_time: u32, now: u32) {
        for (sound, about) in &mut self.statics {
            let (place, volume, pitch) = (about.position, about.volume, about.freq);
            about.update(game_time, now, &|what, a| {
                match what {
                    Ask::Playing => return calls::is_playing(*sound).into(),
                    Ask::Play => {
                        calls::play(*sound, Who::NOBODY, place, if a != 0 { LOOPED } else { 0 }, 0.0);
                        // It is dampened by walls when it is heard, so it is as loud here as whoever made the level wanted.
                        calls::set_volume(*sound, volume);
                        calls::set_pitch(*sound, pitch);
                    }
                    Ask::Length => return calls::length(*sound).to_bits().into(),
                    Ask::Random => return calls::random(a).into(),
                    Ask::Stop | Ask::Shuffle => calls::fade(*sound),
                }
                0
            });
        }
        let LevelSounds { tracks, current, next_time, played, .. } = self;
        // The order only changes at the end of an update that starts no track.
        let is_shuffled = Cell::new(false);
        let count = tracks.len() as u32;
        update_music(Music { current, next_time, played }, count, |k| tracks[k as usize].times, skip, game_time, now, &|what, a| {
            let track = || &tracks[a as usize];
            match what {
                Ask::Playing => return calls::is_playing(track().sound).into(),
                Ask::Play => {
                    let volume = calls::play_track(track().sound);
                    calls::set_volume(track().sound, volume * track().volume);
                }
                Ask::Stop => calls::fade(track().sound),
                Ask::Random => return calls::random(a).into(),
                Ask::Length => {}
                Ask::Shuffle => is_shuffled.set(true),
            }
            0
        });
        if is_shuffled.get() {
            let mut old: Vec<_> = std::mem::take(tracks).into_iter().map(Some).collect();
            tracks.extend(calls::shuffled(count).into_iter().filter_map(|k| old[k as usize].take()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_times() {
        let (t, volume) = parse_track(b"22,5,0.5,10,10");
        assert_eq!(volume, 0.5);
        assert_eq!(t.pause, Span { x: 10000, y: 11000 });
        let hour = 3_600_000;
        assert!(t.is_time(23 * hour) && t.is_time(5 * hour) && !t.is_time(6 * hour));
        // a blank before a comma ends it
        let (t, volume) = parse_track(b"1,2 ,0.5,10,10");
        assert_eq!((t.active, volume), (Span { x: hour as i32, y: 2 * hour as i32 }, 1.0));
    }
}
