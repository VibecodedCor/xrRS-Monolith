//! What a sound file says about itself, ported from `SoundRender_Source_loader.cpp`.
//!
//! The game's sound parameters sit in the first Vorbis comment of each `.ogg` file, as binary
//! numbers. libvorbis finds the comment; [`Params::read_comment`] reads it.

/// `sdef_target_block`: length of one OpenAL buffer in milliseconds.
pub const BLOCK_MS: u32 = 400;

/// The parameters of a `CSoundRender_Source`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub base_volume: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub max_ai_distance: f32,
    pub game_type: u32,
}

impl Default for Params {
    /// What a file without a usable comment gets.
    fn default() -> Self {
        Params { base_volume: 1.0, min_distance: 1.0, max_distance: 300.0, max_ai_distance: 300.0, game_type: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comment {
    Read,
    /// Not a comment of the game; the parameters are left alone.
    UnknownVersion,
    /// It ends too early. The C++ read on past its end. Here the numbers that are there count if both
    /// distances are among them, and the others stay as they are without a comment.
    Truncated,
}

impl Params {
    /// Reads a comment of version 1, 2 or 3. Bytes after the last number are ignored.
    pub fn read_comment(&mut self, comment: &[u8]) -> Comment {
        let word = |i: usize| comment.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let Some(version) = word(0) else { return Comment::Truncated };
        let count = match version {
            1 => 3,
            2 => 4,
            3 => 5,
            _ => return Comment::UnknownVersion,
        };
        let float = |i: usize| word(i).map(f32::from_bits);
        let (Some(min_distance), Some(max_distance)) = (float(1), float(2)) else { return Comment::Truncated };

        self.min_distance = min_distance;
        self.max_distance = max_distance;
        let (base_volume, game_type) = if version == 1 { (Some(1.0), word(3)) } else { (float(3), word(4)) };
        self.base_volume = base_volume.unwrap_or(self.base_volume);
        self.game_type = game_type.unwrap_or(self.game_type);
        self.max_ai_distance = if version == 3 { float(5) } else { None }.unwrap_or(max_distance);
        if word(count).is_some() { Comment::Read } else { Comment::Truncated }
    }
}

/// Size and length of the decoded sound, 16 bits per sample.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    pub block_align: u32,
    pub bytes_per_second: u32,
    pub bytes_total: u32,
    pub seconds: f32,
}

impl Format {
    pub fn new(channels: u16, rate: u32, samples: i64) -> Format {
        let block_align = channels.wrapping_mul(2) as u32;
        let bytes_per_second = rate.wrapping_mul(block_align);
        let bytes_total = samples.wrapping_mul(block_align as i64) as u32;
        Format { block_align, bytes_per_second, bytes_total, seconds: bytes_total as f32 / bytes_per_second as f32 }
    }
}

/// Size of one OpenAL buffer for a sound (`CSoundRender_TargetA::start`), always whole samples.
///
/// The voices of other sounds get buffers of this size too, so it is never less than it has always been: with small ones a
/// voice runs dry when a frame takes long.
pub fn buffer_bytes(rate: u32, block_align: u32) -> u32 {
    if rate == 0 {
        return 0; // a file that stays silent
    }
    (BLOCK_MS.wrapping_mul(rate.max(44100).wrapping_mul(block_align)) / 1000) & !7
}

/// Which part of the sound cache line `line` holds: the first sample to decode, and how many
/// bytes from there (`CSoundRender_Source::decompress`).
///
/// For stereo and even for mono the C++ takes the sample number for a byte offset when it works
/// out what is left, so it asks for more than there is near the end. The decoder stops by itself.
pub fn line_span(line: u32, line_bytes: u32, channels: u16, bytes_total: u32) -> (u32, u32) {
    let first_sample = line.wrapping_mul(line_bytes) / 2 / channels as u32;
    (first_sample, bytes_total.wrapping_sub(first_sample).min(line_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_hold_whole_samples() {
        assert_eq!([buffer_bytes(44100, 2), buffer_bytes(44100, 4), buffer_bytes(0, 0)], [35280, 70560, 0]);
        assert_eq!([buffer_bytes(8000, 2), buffer_bytes(22050, 4), buffer_bytes(48000, 2)], [35280, 70560, 38400]);
        assert_eq!(buffer_bytes(44101, 2) % 8, 0);
    }

    #[test]
    fn comments_that_are_cut_off() {
        let numbers = [3, 2f32.to_bits(), 40f32.to_bits(), 0.5f32.to_bits(), 7, 60f32.to_bits()];
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        let read = |len: usize| {
            let mut p = Params::default();
            let how = p.read_comment(&bytes[..len]);
            (how, p.min_distance, p.max_distance, p.base_volume, p.game_type, p.max_ai_distance)
        };
        assert_eq!(read(24), (Comment::Read, 2.0, 40.0, 0.5, 7, 60.0));
        assert_eq!(read(23), (Comment::Truncated, 2.0, 40.0, 0.5, 7, 40.0));
        assert_eq!(read(12), (Comment::Truncated, 2.0, 40.0, 1.0, 0, 40.0));
        assert_eq!(read(11), (Comment::Truncated, 1.0, 300.0, 1.0, 0, 300.0));
        assert_eq!(read(0), (Comment::Truncated, 1.0, 300.0, 1.0, 0, 300.0));
    }
}
