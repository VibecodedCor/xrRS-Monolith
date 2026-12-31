//! Small versions of the pictures on walls and leaves, as the .dds files have them: rays ask where a leaf has holes, and which
//! color the light has that is thrown back.

/// The sizes of a picture from one that is small enough down to the smallest
#[derive(Debug, PartialEq)]
pub struct Small {
    /// `DXGI_FORMAT`
    pub format: u32,
    pub size: [u32; 2],
    /// Bytes of a row, and how many rows
    pub mips: Vec<[u32; 2]>,
    /// One behind the other
    pub bytes: Vec<u8>,
}

fn number(file: &[u8], at: usize) -> Option<u32> {
    file.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
/// `DXGI_FORMAT` and where the pixels begin
fn format(file: &[u8]) -> Option<(u32, usize)> {
    const HEADER: usize = 128;
    let (flags, code, bits, red) = (number(file, 80)?, number(file, 84)?, number(file, 88)?, number(file, 92)?);
    if flags & 4 != 0 {
        return Some(match &code.to_le_bytes() {
            b"DXT1" => (71, HEADER),
            b"DXT2" | b"DXT3" => (74, HEADER),
            b"DXT4" | b"DXT5" => (77, HEADER),
            // Not cubes and not with depth
            b"DX10" if number(file, 132)? == 3 => (number(file, 128)?, HEADER + 20),
            _ => return None,
        });
    }
    match (bits, red) {
        (32, 0xFF_0000) => Some((if flags & 1 != 0 { 87 } else { 88 }, HEADER)),
        (32, 0xFF) => Some((28, HEADER)),
        _ => None,
    }
}
/// Bytes for a block of 4 x 4, or for a pixel
fn block(format: u32) -> Option<(u32, bool)> {
    match format {
        70..=72 | 79..=81 => Some((8, true)),
        73..=78 | 82..=84 | 94..=99 => Some((16, true)),
        28 | 29 | 87 | 88 | 91 | 93 => Some((4, false)),
        _ => None,
    }
}

/// None if it is damaged, of a kind that no card can read as it is, or has no size of at most `most`
pub fn small(file: &[u8], most: u32) -> Option<Small> {
    const CUBE: u32 = 0x200;
    if file.get(..4)? != b"DDS " || number(file, 112)? & CUBE != 0 {
        return None;
    }
    let (format, mut at) = format(file)?;
    let (unit, is_block) = block(format)?;
    let (h, w) = (number(file, 12)?, number(file, 16)?);
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return None;
    }
    let mut to = Small { format, size: [0; 2], mips: Vec::new(), bytes: Vec::new() };
    for level in 0..number(file, 28)?.clamp(1, 15) {
        let size = [w, h].map(|n| (n >> level).max(1));
        let [row, rows] = if is_block { [size[0].div_ceil(4) * unit, size[1].div_ceil(4)] } else { [size[0] * unit, size[1]] };
        let bytes = row as usize * rows as usize;
        // Direct3D wants the largest one to be made of whole blocks.
        let fits = size.iter().all(|&n| n <= most && (!is_block || n % 4 == 0));
        if fits || !to.mips.is_empty() {
            let Some(from) = file.get(at..at + bytes) else { break };
            if to.mips.is_empty() {
                to.size = size;
            }
            to.mips.push([row, rows]);
            to.bytes.extend_from_slice(from);
        }
        at += bytes;
        if size == [1, 1] {
            break;
        }
    }
    (!to.mips.is_empty()).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dds(w: u32, h: u32, mips: u32, code: &[u8; 4], pixels: usize) -> Vec<u8> {
        let mut file = vec![0; 128 + pixels];
        file[..4].copy_from_slice(b"DDS ");
        for (at, n) in [(12, h), (16, w), (28, mips), (80, 4), (84, u32::from_le_bytes(*code))] {
            file[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        file.iter_mut().enumerate().skip(128).for_each(|(i, b)| *b = (i - 128) as u8);
        file
    }

    #[test]
    fn sizes() {
        // 16x8, 8x4, 4x2, 2x1, 1x1 of DXT1: 64 + 16 + 8 + 8 + 8 bytes
        let file = dds(16, 8, 5, b"DXT1", 104);
        let s = small(&file, 8).unwrap();
        assert_eq!((s.format, s.size, &s.mips[..], s.bytes.len(), s.bytes[0]), (71, [8, 4], &[[16, 1], [8, 1], [8, 1], [8, 1]][..], 40, 64));
        // 4x2 is not made of whole blocks.
        assert_eq!(small(&file, 4), None);
        assert_eq!(small(&file[..200], 16).unwrap().mips.len(), 1);
        assert_eq!(small(&file[..150], 16), None);
        assert_eq!(small(&dds(4, 4, 0, b"ATI9", 16), 16), None);
        assert_eq!(small(b"DDS ", 16), None);
    }
}
