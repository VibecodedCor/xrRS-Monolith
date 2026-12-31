//! Objects that shoot, weapons and others alike: how hard they hit, the light of a shot and which shells are seen. From
//! `src/xrGame/ShootingObject.cpp`. How far bullets stray is in [`crate::weapon`], how they fly in `bullet`.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::math::Vec3;
use crate::num::atof;

/// The power of a hit for each difficulty, the easiest first. The text begins with that of the hardest; the
/// others take what it says, or the same.
pub(crate) fn powers(text: &[u8]) -> [f32; 4] {
    let item = |i| {
        let word: &[u8] = text.split(|&c| c == b',').nth(i).unwrap_or(b"");
        let word = &word[..word.len().min(31)]; // the engine's buffer
        let start = word.iter().position(|&c| c > b' ').unwrap_or(word.len());
        atof(&word[start..]) as f32
    };
    let count = item_count(text);
    std::array::from_fn(|difficulty| {
        let i = 3 - difficulty;
        item(if i < count { i } else { 0 })
    })
}

/// `_GetItemCount`: ends at the first empty item but one at the beginning
pub(crate) fn item_count(text: &[u8]) -> usize {
    let mut count = 0;
    let mut rest = text;
    while let Some(comma) = rest.iter().position(|&c| c == b',') {
        rest = &rest[comma + 1..];
        count += 1;
        if rest.first() == Some(&b',') {
            break;
        }
    }
    count + !rest.is_empty() as usize
}

/// The light of a shot
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub color: [f32; 3],
    pub range: f32,
}

pub(crate) fn light(full: &Light, left: f32, lifetime: f32) -> Light {
    let scale = left / lifetime;
    Light { color: full.color.map(|c| c * scale), range: 0.1_f32.max(full.range * scale) }
}

/// Whether a shell that drops is near enough to be seen
pub fn shell_seen(camera: &Vec3, at: &Vec3) -> bool {
    let d = [camera.x - at.x, camera.y - at.y, camera.z - at.z];
    let away = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    !(away > 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_by_difficulty() {
        assert_eq!(powers(b"0.5"), [0.5; 4]);
        assert_eq!(powers(b"1, 2, 3, 4"), [4.0, 3.0, 2.0, 1.0]);
        assert_eq!(powers(b" 1 ,2"), [1.0, 1.0, 2.0, 1.0]);
        assert_eq!(powers(b"1,,3,4"), [1.0, 1.0, 0.0, 1.0]); // the engine counts two items
        assert_eq!(powers(b""), [0.0; 4]);
    }

    #[test]
    fn light_fades() {
        let full = Light { color: [1.0, 0.5, 0.0], range: 8.0 };
        assert_eq!(light(&full, 0.5, 1.0), Light { color: [0.5, 0.25, 0.0], range: 4.0 });
        assert_eq!(light(&full, 0.0, 1.0).range, 0.1);
    }
}
