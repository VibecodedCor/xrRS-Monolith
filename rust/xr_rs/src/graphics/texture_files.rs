//! Which file a texture of the game is read from and what kind it is, how many of its largest sizes are left out, sequences
//! of pictures, and where the sizes of a picture are in a `.dds` file, so that Direct3D gets them straight from the file.
//! Ported from `dx10Texture.cpp` and `dx10SH_Texture.cpp`. The places in the file are new: Microsoft's D3DX did that.
//! `textures.rs` asks all this. Only the list of `system.ltx` comes from C++.

use core::ffi::{c_char, CStr};
use core::slice;

use crate::core_code::stream::Reader;
use crate::num::atoi;

/// `strstr`
fn has(text: &[u8], part: &[u8]) -> bool {
    let Some((&first, rest)) = part.split_first() else { return true };
    // The first byte alone sorts out nearly every place: `windows` with whole comparisons takes ten times as long.
    text.len() >= part.len() && (0..=text.len() - part.len()).any(|i| text[i] == first && text[i + 1..i + part.len()] == *rest)
}

/// Whether one of these strings is in `text`. The list of the game is long and asked for each texture, so the pairs of bytes in
/// `text` are noted first: a string whose first pair is not among them is not in it.
///
/// # Safety
/// All of `parts` must be strings.
unsafe fn has_one_of(text: &[u8], parts: &[*const c_char]) -> bool {
    let place = |a: u8, b: u8| (usize::from(b & 63), 1u64 << (a & 63));
    let mut pairs = [0u64; 64];
    for w in text.windows(2) {
        let (at, bit) = place(w[0], w[1]);
        pairs[at] |= bit;
    }
    parts.iter().any(|&part| {
        let first = *part as u8;
        if first != 0 {
            let second = *part.add(1) as u8;
            let (at, bit) = place(first, second);
            if second != 0 && pairs[at] & bit == 0 {
                return false;
            }
        }
        has(text, CStr::from_ptr(part).to_bytes())
    })
}

/// Where the file is
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum From {
    Own,
    Level,
    Saves,
    /// Flat surfaces, for bumps that are missing or not wanted. The second is that of "_bump#".
    Flat,
    FlatSharp,
    Missing,
}
impl From {
    /// The name of the folder for the engine
    pub fn folder(self) -> &'static CStr {
        match self {
            From::Level => c"$level$",
            From::Saves => c"$game_saves$",
            _ => c"$game_textures$",
        }
    }
    /// The texture that is shown in place of this one
    pub fn stand_in(self) -> Option<&'static CStr> {
        match self {
            From::Flat => Some(c"ed\\ed_dummy_bump"),
            From::FlatSharp => Some(c"ed\\ed_dummy_bump#"),
            From::Missing => Some(c"ed\\ed_not_existing_texture"),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Choice {
    pub of: From,
    /// A bump was wanted and is not there: goes into the log.
    pub is_fallback: bool,
}

/// The start of `CRender::texture_load`. `name` has no ending.
pub(super) fn choose(name: &[u8], no_sharp: bool, no_bump: bool, mut exists: impl FnMut(From) -> bool) -> Choice {
    if has(name, b"_bump") {
        let sharp = has(name, b"_bump#");
        let flat = if sharp { From::FlatSharp } else { From::Flat };
        if !exists(From::Own) {
            return Choice { of: flat, is_fallback: true };
        }
        if no_bump || no_sharp && sharp {
            return Choice { of: flat, is_fallback: false };
        }
    }
    let of = [From::Level, From::Saves, From::Own].into_iter().find(|&w| exists(w)).unwrap_or(From::Missing);
    Choice { of, is_fallback: false }
}

/// `get_texture_load_lod`: how many of the largest sizes are left out. `listed`: in the section "reduce_lod_texture_list".
fn skipped_sizes(listed: bool, quality: i32, enough_memory: bool) -> i32 {
    match (listed, quality) {
        (true, i32::MIN..=0) => i32::from(!enough_memory),
        (true, 1..=2) => 1,
        (true, _) => 2,
        (false, i32::MIN..=1) => 0,
        (false, 2..=3) => 1,
        (false, _) => 2,
    }
}

/// What a texture is
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Nothing,
    User,
    Ogm,
    Avi,
    Sequence,
    Gif,
    Picture,
}
impl Kind {
    pub fn ending(self) -> &'static CStr {
        match self {
            Kind::Ogm => c".ogm",
            Kind::Avi => c".avi",
            Kind::Sequence => c".seq",
            Kind::Gif => c".gif",
            _ => c"",
        }
    }
}

/// The questions of `CTexture::Load`
pub(super) fn kind(name: &[u8], mut exists: impl FnMut(Kind) -> bool) -> Kind {
    if name.eq_ignore_ascii_case(b"$null") {
        return Kind::Nothing;
    }
    if has(name, b"$user$") {
        return Kind::User;
    }
    [Kind::Ogm, Kind::Avi, Kind::Sequence, Kind::Gif].into_iter().find(|&k| exists(k)).unwrap_or(Kind::Picture)
}

/// One picture of a sequence. `XrRsTextureFrame` in C++.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Where its name starts in the text
    pub name: u32,
    /// The first one with the same file, or itself
    pub first: u32,
}
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sequence {
    /// Forwards and backwards in turn
    pub cycled: bool,
    /// Milliseconds a picture stays
    pub ms: u32,
    /// Names with a zero after each
    pub names: Vec<u8>,
    pub frames: Vec<Frame>,
}

const LINE: u32 = 256; // the buffer of the C++
const ENDINGS: [&[u8]; 5] = [b".tga", b".dds", b".bmp", b".ogm", b".gif"];

/// A `.seq` file. `None`: the C++ stops the game over it.
pub(crate) fn read_sequence(file: &[u8]) -> Option<Sequence> {
    let mut reader = Reader::new(file).ok()?;
    let mut line = reader.r_string_buf(LINE).ok()?;
    let mut to = Sequence::default();
    if line.eq_ignore_ascii_case(b"cycled") {
        to.cycled = true;
        line = reader.r_string_buf(LINE).ok()?;
    }
    to.ms = 1000u32.checked_div(atoi(line) as u32)?;
    let mut files: Vec<Vec<u8>> = Vec::new();
    while !reader.eof() {
        let line = reader.r_string_buf(LINE).ok()?;
        let Some(from) = line.iter().position(|&c| c > b' ') else { continue };
        let end = line.iter().rposition(|&c| c > b' ').map_or(from, |at| at + 1);
        let name = &line[from..end];
        let end = name.iter().rposition(|&c| c == b'.').filter(|&at| ENDINGS.iter().any(|e| name[at..].eq_ignore_ascii_case(e)));
        let file = name[..end.unwrap_or(name.len())].to_ascii_lowercase();
        let first = files.iter().position(|f| *f == file).unwrap_or(files.len());
        files.push(file);
        to.frames.push(Frame { name: to.names.len() as u32, first: first as u32 });
        to.names.extend_from_slice(name);
        to.names.push(0);
    }
    Some(to)
}

/// `CTexture::apply_seq`: the picture to show now
pub(crate) fn frame_now(now: u32, ms: u32, count: u32, cycled: bool) -> u32 {
    let Some(frame) = now.checked_div(ms) else { return 0 };
    if !cycled {
        return frame.checked_rem(count).unwrap_or(0);
    }
    let at = frame.checked_rem(count.wrapping_mul(2)).unwrap_or(0);
    if at >= count {
        (count - 1) - at % count
    } else {
        at
    }
}

/// The sizes of 8192 down to 1
pub(crate) const MOST_LEVELS: usize = 14;
/// Where one size of a picture is
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Level {
    pub at: u32,
    /// Bytes of a row, of blocks if the format has them, and how many rows
    pub row: u32,
    pub rows: u32,
}
/// Where the sizes of a picture are in its file
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    /// `DXGI_FORMAT`
    pub format: u32,
    level: [Level; MOST_LEVELS],
}
impl Layout {
    pub fn levels(&self) -> &[Level] {
        &self.level[..self.levels as usize]
    }
}

/// How large a part of a picture is that is stored in one piece
#[derive(Clone, Copy)]
enum Part {
    /// Bytes of a block of four by four pixels
    Block(u32),
    /// Bytes of a pixel
    Pixel(u32),
}
/// The formats whose bytes are the same in the file and for Direct3D, by their number there
fn part_of(format: u32) -> Option<Part> {
    Some(match format {
        71 | 72 | 80 | 81 => Part::Block(8),                         // BC1, BC4
        74 | 75 | 77 | 78 | 83 | 84 | 95 | 96 | 98 | 99 => Part::Block(16), // BC2, BC3, BC5, BC6H, BC7
        28 | 29 | 87 | 91 => Part::Pixel(4),                         // R8G8B8A8, B8G8R8A8
        _ => return None,
    })
}

const HEADER: usize = 128;
const HEADER_DX10: usize = HEADER + 20;

/// Where the sizes of a plain picture are in a `.dds` file. `None` for all that needs more than that, and for damaged files:
/// D3DX reads those.
pub(super) fn layout(file: &[u8]) -> Option<Layout> {
    let word = |i: usize| file.get(4 * i..4 * i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if file.len() < HEADER || &file[..4] != b"DDS " || word(1)? != 124 || word(19)? != 32 {
        return None;
    }
    let (flags, height, width, levels) = (word(2)?, word(3)?, word(4)?, word(7)?);
    const DEPTH: u32 = 0x80_0000;
    const LEVELS: u32 = 0x2_0000;
    const CUBE_OR_VOLUME: u32 = 0x20_FE00;
    if flags & DEPTH != 0 || word(28)? & CUBE_OR_VOLUME != 0 || levels > 1 && flags & LEVELS == 0 {
        return None;
    }
    let (kind, code) = (word(20)?, word(21)?.to_le_bytes());
    let mut at = HEADER;
    let format = match kind {
        4 => match &code {
            b"DXT1" => 71,
            b"DXT3" => 74,
            b"DXT5" => 77,
            b"ATI1" | b"BC4U" => 80,
            b"BC4S" => 81,
            b"ATI2" | b"BC5U" => 83,
            b"BC5S" => 84,
            b"DX10" => {
                at = HEADER_DX10;
                // A picture with two dimensions, not a cube, and only one
                if word(33)? != 3 || word(34)? & 4 != 0 || word(35)? != 1 {
                    return None;
                }
                word(32)?
            }
            _ => return None,
        },
        // Red first. Those with blue first come here after `dds_swap_red_blue`.
        0x41 if [word(22)?, word(23)?, word(24)?, word(25)?, word(26)?] == [32, 0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000] => 28,
        _ => return None,
    };
    let part = part_of(format)?;
    let most = 1 << (MOST_LEVELS - 1);
    if width == 0 || height == 0 || width > most || height > most || matches!(part, Part::Block(_)) && (width | height) & 3 != 0 {
        return None;
    }
    let levels = levels.max(1);
    if levels > width.max(height).ilog2() + 1 {
        return None;
    }
    let mut to = Layout { width, height, levels, format, ..Default::default() };
    let mut at = at as u32;
    for (i, level) in to.level.iter_mut().take(levels as usize).enumerate() {
        let (w, h) = ((width >> i).max(1), (height >> i).max(1));
        let (row, rows) = match part {
            Part::Block(bytes) => (w.div_ceil(4) * bytes, h.div_ceil(4)),
            Part::Pixel(bytes) => (w * bytes, h),
        };
        *level = Level { at, row, rows };
        at += row * rows; // at most 4/3 of 2^28 bytes
    }
    (at as usize <= file.len()).then_some(to)
}

/// The same without the largest sizes, for a lower quality. Only for pictures that have all sizes down to one pixel: D3DX may
/// make up missing ones, and what it does with a picture of too few sizes is its own business.
pub(crate) fn smaller_layout(file: &[u8], skipped: usize) -> Option<Layout> {
    let mut to = layout(file)?;
    if skipped == 0 {
        return Some(to);
    }
    let levels = to.levels as usize;
    if skipped >= levels || to.levels != to.width.max(to.height).ilog2() + 1 {
        return None;
    }
    (to.width, to.height) = ((to.width >> skipped).max(1), (to.height >> skipped).max(1));
    if matches!(part_of(to.format)?, Part::Block(_)) && (to.width | to.height) & 3 != 0 {
        return None;
    }
    to.level.copy_within(skipped..levels, 0);
    to.level[levels - skipped..].fill(Level::default());
    to.levels -= skipped as u32;
    Some(to)
}

/// # Safety
/// `name` must be a string, and `listed` have `count` of them.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_texture_skipped(name: *const c_char, listed: *const *const c_char, count: u32, quality: i32, enough_memory: bool) -> i32 {
    let name = CStr::from_ptr(name).to_bytes();
    let listed = count != 0 && has_one_of(name, slice::from_raw_parts(listed, count as usize));
    skipped_sizes(listed, quality, enough_memory)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_searched_like_strstr() {
        let slow = |text: &[u8], part: &[u8]| part.is_empty() || text.windows(part.len()).any(|w| w == part);
        let mut seed = 7u32;
        let mut word = |most: u32| {
            let mut next = |n: u32| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 16) % n
            };
            // bytes that share their low six bits are among them
            (0..next(most + 1)).map(|_| b"ab\\A!"[next(5) as usize]).collect::<Vec<u8>>()
        };
        let mut found = 0;
        for _ in 0..200_000 {
            let text = word(12);
            let parts: Vec<_> = (0..3).map(|_| std::ffi::CString::new(word(5)).unwrap()).collect();
            let expected = parts.iter().any(|p| slow(&text, p.as_bytes()));
            for p in &parts {
                assert_eq!(has(&text, p.as_bytes()), slow(&text, p.as_bytes()));
            }
            let pointers: Vec<_> = parts.iter().map(|p| p.as_ptr()).collect();
            assert_eq!(unsafe { has_one_of(&text, &pointers) }, expected);
            found += u32::from(expected);
        }
        assert!((10_000..190_000).contains(&found), "{found}");
        assert!(!unsafe { has_one_of(b"", &[c"a".as_ptr()]) });
    }

    /// `cargo test --release time_of_the_list -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn time_of_the_list() {
        let list: Vec<_> = (0..2000).map(|i| std::ffi::CString::new(format!("act\\act_stalker_{i}_body")).unwrap()).collect();
        let list: Vec<_> = list.iter().map(|p| p.as_ptr()).collect();
        for name in [&b"d:\\anomaly\\gamedata\\textures\\wpn\\wpn_ak74_details_bump.dds"[..], b"d:\\anomaly\\gamedata\\textures\\act\\act_mutant.dds"] {
            let from = std::time::Instant::now();
            let n = (0..1000).filter(|_| unsafe { has_one_of(std::hint::black_box(name), &list) }).count();
            println!("{n} {:?}", from.elapsed() / 1000);
        }
    }

    fn dds(width: u32, height: u32, levels: u32, code: &[u8; 4], data: usize) -> Vec<u8> {
        let mut words = [0u32; 32];
        words[0] = u32::from_le_bytes(*b"DDS ");
        (words[1], words[2], words[3], words[4], words[7]) = (124, 0x2_1007, height, width, levels);
        (words[19], words[20], words[21]) = (32, 4, u32::from_le_bytes(*code));
        let mut file: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        file.resize(HEADER + data, 7);
        file
    }

    #[test]
    fn places_in_a_file() {
        let file = dds(16, 8, 5, b"DXT1", 64 + 16 + 8 * 3);
        let l = layout(&file).unwrap();
        assert_eq!((l.width, l.height, l.levels, l.format), (16, 8, 5, 71));
        assert_eq!(l.level[..5].iter().map(|l| (l.at, l.row, l.rows)).collect::<Vec<_>>(), [(128, 32, 2), (192, 16, 1), (208, 8, 1), (216, 8, 1), (224, 8, 1)]);
        assert!(layout(&file[..file.len() - 1]).is_none());
        assert!(layout(&dds(16, 8, 6, b"DXT1", 999)).is_none());
        assert!(layout(&dds(16, 6, 1, b"DXT1", 999)).is_none());
        assert!(layout(&dds(16, 8, 1, b"DXT2", 999)).is_none());
        for n in 0..file.len() {
            assert!(layout(&file[..n]).is_none());
        }
    }

    #[test]
    fn without_the_largest_sizes() {
        let file = dds(16, 8, 5, b"DXT1", 64 + 16 + 8 * 3);
        assert_eq!(smaller_layout(&file, 0), layout(&file));
        let l = smaller_layout(&file, 1).unwrap();
        assert_eq!((l.width, l.height, l.levels, l.level[0].at, l.level[3].at, l.level[4].at), (8, 4, 4, 192, 224, 0));
        assert!(smaller_layout(&file, 2).is_none()); // 4 by 2 is no whole block
        assert!(smaller_layout(&file, 5).is_none());
        assert!(smaller_layout(&dds(16, 8, 4, b"DXT1", 999), 1).is_none());
    }

    #[test]
    fn sequences() {
        let s = read_sequence(b"cycled\r\n25\r\nA\\b.tga\r\n  a\\B\r\n\r\nc.d ").unwrap();
        assert_eq!((s.cycled, s.ms, &s.names[..]), (true, 40, &b"A\\b.tga\0a\\B\0c.d\0"[..]));
        assert_eq!(s.frames.iter().map(|f| (f.name, f.first)).collect::<Vec<_>>(), [(0, 0), (8, 0), (12, 2)]);
        assert!(read_sequence(b"0\r\na\r\n").is_none());
        assert_eq!((0..8).map(|n| frame_now(n * 40, 40, 3, true)).collect::<Vec<_>>(), [0, 1, 2, 2, 1, 0, 0, 1]);
    }
}
