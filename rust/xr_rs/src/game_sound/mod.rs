//! The game's side of sound, from `src/xrGame`: what NPCs say (`CSoundPlayer`), the sounds of hands and weapons
//! (`HudSound`), and level sounds and music (`CLevelSoundManager`). The sounds themselves are the engine's.

pub mod calls;
pub mod ffi;
pub mod level;
pub mod voices;
pub mod weapon;

/// What the rules for the sounds of a level ask. The number that goes with it is in brackets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ask {
    /// (track) Is it playing?
    Playing,
    /// (track, or 1 if a level sound is looped) Start it.
    Play,
    /// (track) Let it end.
    Stop,
    /// The length in seconds, the bits of a float.
    Length,
    /// (upper limit) The engine's `Random.randI`.
    Random,
    /// Put the music tracks in a random order.
    Shuffle,
}

/// Answers a question.
type Game<'a> = &'a dyn Fn(Ask, u32) -> u64;

fn yes(game: Game, what: Ask, a: u32) -> bool {
    game(what, a) as u32 != 0
}

/// `Random.randI(min, max)`.
fn random(game: Game, min: i32, max: i32) -> i32 {
    min.wrapping_add(game(Ask::Random, max.wrapping_sub(min) as u32) as i32)
}

/// `_GetItemCount` for a list with commas. It stops at the first empty item.
pub(crate) fn item_count(list: &[u8]) -> usize {
    item_count_by(list, b',')
}

/// The same with something else between the items
pub(crate) fn item_count_by(list: &[u8], mark: u8) -> usize {
    let (mut rest, mut count) = (list, 0);
    while let Some(end) = rest.iter().position(|&c| c == mark) {
        rest = &rest[end + 1..];
        count += 1;
        if rest.first() == Some(&mark) {
            break;
        }
    }
    count + !rest.is_empty() as usize
}

/// `_GetItem` for a list with commas and a buffer of `size`. Empty if there is no such item.
pub(crate) fn item(list: &[u8], index: usize, size: usize) -> &[u8] {
    item_by(list, index, size, b',')
}

pub(crate) fn item_by(list: &[u8], index: usize, size: usize, mark: u8) -> &[u8] {
    let item = list.split(|&c| c == mark).nth(index).unwrap_or(&[]);
    let item = &item[..item.len().min(size - 1)];
    let blank = |c: &u8| *c <= b' ';
    let start = item.iter().position(|c| !blank(c)).unwrap_or(item.len());
    let end = item.iter().rposition(|c| !blank(c)).map_or(start, |i| i + 1);
    &item[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items() {
        assert_eq!(item_count(b""), 0);
        assert_eq!(item_count(b"a, b ,c"), 3);
        assert_eq!(item_count(b"a,"), 1);
        assert_eq!(item_count(b"a,,b,c"), 2);
        assert_eq!(item(b"a, b\t,c", 1, 256), b"b");
        assert_eq!(item(b"a", 1, 256), b"");
        assert_eq!(item(b"abcdef", 0, 4), b"abc");
    }
}
