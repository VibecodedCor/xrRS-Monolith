//! Fonts from their files: which of the pictures of a font fits the height of the screen, and where each letter is in it.
//! Port of parts of `GetFontTextureName` and `CGameFont::Initialize` of `src/xrEngine/GameFont.cpp`. The rest is in
//! [`super::game_font`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use crate::configs::Sect;
use crate::num::{atof, atoi, scan_floats};
use std::ffi::CStr;

/// The old names of pictures: from this height of the screen on, below that one, and the height they were made for
const OLD_NAMES: [(&CStr, u32, u32, u32); 4] = [
    (c"texture800", 0, 601, 600),
    (c"texture", 601, 1024, 768),
    (c"texture1600", 1024, 1440, 1200),
    (c"texture2160", 1440, u32::MAX, 2160),
];
/// `texture_h1080` is made for a height of 1080.
const NEW_NAME: &[u8] = b"texture_h";
/// Differences below this do not count (`EPS_S`).
const SAME: f32 = 0.0000001;

#[derive(Clone, Copy)]
pub(super) struct Picture<'a> {
    pub name: &'a CStr,
    pub made_for: u32,
    /// How far that is from the height of the screen
    distance: f32,
    new: bool,
}

impl Picture<'_> {
    fn is_better_than(&self, other: &Self) -> bool {
        if (self.distance - other.distance).abs() > SAME {
            self.distance < other.distance
        } else if self.new != other.new {
            self.new
        } else {
            self.made_for > other.made_for
        }
    }
}

/// The height in a new name. 0 if it is none
fn made_for(name: &[u8]) -> u32 {
    let Some(digits) = name.strip_prefix(NEW_NAME) else { return 0 };
    if !digits.iter().all(u8::is_ascii_digit) {
        return 0;
    }
    digits.iter().fold(0u32, |v, d| v.wrapping_mul(10).wrapping_add(u32::from(d - b'0')))
}

/// The old name for this height, or the next smaller one that the font has
fn old_name(has: impl Fn(&CStr) -> bool, height: u32) -> Option<usize> {
    let fits = OLD_NAMES.iter().position(|&(_, from, to, _)| (from..to).contains(&height)).unwrap_or(1);
    (0..=fits).rev().find(|&i| has(OLD_NAMES[i].0))
}

/// The pictures of a font, the best one for the height first
pub(super) fn pictures<'a>(names: impl Iterator<Item = &'a CStr> + Clone, height: u32) -> Vec<Picture<'a>> {
    let picture = |name, made_for, new| Picture { name, made_for, distance: (made_for as f32 / height as f32).ln().abs(), new };
    let mut left: Vec<Picture> =
        names.clone().map(|n| (n, made_for(n.to_bytes()))).filter(|(_, h)| *h != 0).map(|(n, h)| picture(n, h, true)).collect();
    if let Some(i) = old_name(|n| names.clone().any(|m| m == n), height) {
        left.push(picture(OLD_NAMES[i].0, OLD_NAMES[i].3, false));
    }
    let mut sorted = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let best = (1..left.len()).fold(0, |best, i| if left[i].is_better_than(&left[best]) { i } else { best });
        sorted.push(left.remove(best));
    }
    sorted
}

/// Where the letters of a font are in its picture: left, top and the width
#[derive(Debug, Default)]
pub(super) struct Letters {
    pub places: Vec<[f32; 3]>,
    pub height: f32,
    /// For texts whose letters may have two bytes
    pub wide: bool,
}

/// A line that has to be there
#[derive(Debug)]
pub(super) struct Missing {
    pub section: &'static CStr,
    pub line: String,
}

/// The lines of one kind of file
struct Lines<'a> {
    name: &'static CStr,
    section: Option<&'a Sect>,
}

impl Lines<'_> {
    fn text(&self, line: &str) -> Option<&[u8]> {
        Some(self.section?.line(line.as_bytes())?.second.text())
    }
    fn needed(&self, line: &str) -> Result<&[u8], Missing> {
        self.text(line).ok_or_else(|| Missing { section: self.name, line: line.into() })
    }
    fn number(&self, line: &str) -> Result<f32, Missing> {
        Ok(atof(self.needed(line)?) as f32)
    }
}

fn three(text: &[u8]) -> [f32; 3] {
    let mut v = [0.0; 3];
    scan_floats(text, &mut v);
    v
}

/// Reads the file next to a picture.
pub(super) fn letters(all: &[Sect]) -> Result<Letters, Missing> {
    let section = |name: &'static CStr| Lines {
        name,
        section: all.binary_search_by(|s| s.name.text().cmp(name.to_bytes())).ok().map(|at| &all[at]),
    };

    let wide = section(c"mb_symbol_coords");
    if wide.section.is_some() {
        let place = |v: [f32; 3]| [v[0], v[1], 1.0 + v[2] - v[0]];
        let height = wide.number("height")?;
        let all: Vec<Option<[f32; 3]>> = (0..0x10000).map(|i| wide.text(&format!("{i:05}")).map(|t| place(three(t)))).collect();
        // A black square stands for the letters that the font does not have.
        let other = all[9608].or_else(|| all.iter().flatten().next().copied()).unwrap_or_default();
        let mut places: Vec<[f32; 3]> = all.into_iter().map(|p| p.unwrap_or(other)).collect();
        // Spaces, the usual one and that of Chinese and Japanese
        places[0x0020] = [0.0; 3];
        places[0x3000] = [0.0; 3];
        return Ok(Letters { places, height, wide: true });
    }

    // Letters of the same height in rows
    let row = |i: u32, across: u32, width: f32, height: f32| [(i % across) as f32 * width, (i / across) as f32 * height, 0.0];
    let coords = section(c"symbol_coords");
    if coords.section.is_some() {
        let height = coords.number("height")?;
        let place = |i| Ok(three(coords.needed(&format!("{i:03}"))?)).map(|v| [v[0], v[1], v[2] - v[0] + 0.0]);
        return Ok(Letters { places: (0..256).map(place).collect::<Result<_, _>>()?, height, wide: false });
    }
    let widths = section(c"char widths");
    if widths.section.is_some() {
        let height = widths.number("height")?;
        let place = |i: u32| {
            let [x, y, _] = row(i, 16, height, height);
            Ok([x, y, widths.number(&i.to_string())?])
        };
        return Ok(Letters { places: (0..256).map(place).collect::<Result<_, _>>()?, height, wide: false });
    }
    let size = section(c"font_size");
    let height = size.number("height")?;
    let width = size.number("width")?;
    // The C++ stopped at a font without letters in a row.
    let across = (atoi(size.needed("cpl")?) as u32).max(1);
    let places = (0..256).map(|i| {
        let [x, y, _] = row(i, across, width, height);
        [x, y, width]
    }).collect();
    Ok(Letters { places, height, wide: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(names: &[&'static CStr], height: u32) -> Vec<String> {
        pictures(names.iter().copied(), height).iter().map(|p| p.name.to_str().unwrap().into()).collect()
    }

    #[test]
    fn the_picture_for_the_height_comes_first() {
        let old = [c"size", c"texture", c"texture1600", c"texture800"];
        assert_eq!(order(&old, 600), ["texture800"]);
        assert_eq!(order(&old, 768), ["texture"]);
        assert_eq!(order(&old, 1080), ["texture1600"]);
        assert_eq!(order(&old, 2160), ["texture1600"]);
        assert_eq!(order(&[c"texture1600"], 800), [""; 0]);
        let new = [c"texture", c"texture_h1080", c"texture_h1440", c"texture_h12a", c"texture_h2160"];
        assert_eq!(order(&new, 1440), ["texture_h1440", "texture_h1080", "texture_h2160", "texture"]);
        assert_eq!(order(&new, 1080), ["texture_h1080", "texture_h1440", "texture", "texture_h2160"]);
        // As good as the old one: the new one
        assert_eq!(order(&[c"texture", c"texture_h768"], 768), ["texture_h768", "texture"]);
    }

    #[test]
    fn heights_in_names() {
        assert_eq!(made_for(b"texture_h1080"), 1080);
        assert_eq!(made_for(b"texture_h"), 0);
        assert_eq!(made_for(b"texture_h1x"), 0);
        assert_eq!(made_for(b"texture"), 0);
    }
}
