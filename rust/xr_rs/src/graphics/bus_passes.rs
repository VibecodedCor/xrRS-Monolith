//! Numbers and rules of the passes that mods add to the picture and of the pixels that mods read back (`bus`).

use super::made_pictures::Vertex;
use crate::math::{scalar, Vec2, Vec4, EPS_S};

/// When a pass ran last
#[derive(Clone, Copy, Default)]
pub struct Clock {
    last: f64,
    last_frame: u32,
    /// Since its target was cleared
    runs: u32,
    clears: u32,
    enables: u32,
}
impl Clock {
    /// Counts a run at `now`. For the shader: seconds and frames since the last run, how many there were, and 1 for the first one.
    /// `clears` and `enables` say how often its target was cleared and it was turned on, `delta` how long this frame takes.
    pub fn run(&mut self, now: f64, frame: u32, clears: u32, enables: u32, delta: f32) -> Vec4 {
        let runs = if clears != self.clears { 0 } else { self.runs };
        let (delta, frames) =
            if runs == 0 || self.enables != enables { (delta, 1.0) } else { ((now - self.last) as f32, frame.wrapping_sub(self.last_frame) as f32) };
        *self = Self { last: now, last_frame: frame, runs: runs.wrapping_add(1), clears, enables };
        Vec4::new(delta, frames, runs as f32, if runs == 0 { 1.0 } else { 0.0 })
    }
}

/// The part of the screen that a pass draws: lower left, upper left, lower right, upper right
pub fn quad(rect: &Vec4, width: f32, height: f32) -> [Vertex; 4] {
    let (left, top) = (rect.x, rect.y);
    let (right, bottom) = (scalar::min(left + rect.z, 1.0), scalar::min(top + rect.w, 1.0));
    [(left, bottom), (left, top), (right, bottom), (right, top)].map(|(u, v)| Vertex { p: Vec4::new(u * width, v * height, EPS_S, 1.0), color: 0, uv: Vec2::new(u, v) })
}

/// `D3D11_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION`
pub const MOST_GROUPS: u32 = 65535;
/// How many groups of a compute shader cover so many pixels or rows
pub fn groups(size: u32, group: u32) -> u32 {
    size.wrapping_add(group).wrapping_sub(1).checked_div(group).unwrap_or(0)
}

/// A picture, and what of it is wanted: the middle as a part of the picture, and a size
pub struct BlockInput {
    pub format: u32,
    pub samples: u32,
    pub width: u32,
    pub height: u32,
    pub x: f32,
    pub y: f32,
    pub w: u32,
    pub h: u32,
}
/// Pixels to read back
pub struct Block {
    pub readable: u32,
    pub left: u32,
    pub top: u32,
    pub w: u32,
    pub h: u32,
}
/// The formats that can be read back, numbers of `DXGI_FORMAT`: four floats, four halves, 10 bits, 11 bits, bytes, two halves,
/// a float, a half
const READABLE: [u32; 8] = [2, 10, 24, 26, 28, 34, 41, 54];
/// First pixel and size of a block around a place, all of it in the picture
fn span(middle: f32, wanted: u32, size: u32) -> (u32, u32) {
    let length = wanted.min(size);
    let first = ((middle * size as f32) as i32).wrapping_sub((length / 2) as i32);
    (first.max(0).min((size - length) as i32) as u32, length)
}
pub fn block(b: &BlockInput) -> Block {
    let ((left, w), (top, h)) = (span(b.x, b.w, b.width), span(b.y, b.h, b.height));
    Block { readable: (b.samples == 1 && READABLE.contains(&b.format)) as u32, left, top, w, h }
}

/// What a pass writes, and at which stage
pub struct Input {
    pub stage: u32,
    pub writes_scene: bool,
    pub writes_heat: bool,
}
/// `ShaderBus::stage_*`
mod stage {
    pub const GBUFFER: u32 = 1;
    pub const LIGHTING: u32 = 2;
    pub const SCENE: u32 = 3;
    pub const POST: u32 = 4;
}
/// Why a pass cannot read a texture: it writes it itself
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    Scene,
    Albedo,
    Heat,
    Light,
    PingPong,
    /// Which of its outputs
    Output(usize),
}
/// The target of a mod behind a texture's name, as `bus_alias` makes it: as a picture, as rows of floats or of whole numbers
fn target_of(name: &[u8]) -> Option<(bool, &[u8])> {
    let rest = name.strip_prefix(b"$user$bus")?;
    match rest.strip_prefix(b"_") {
        Some(id) => Some((true, id)),
        None => rest.strip_prefix(b"buf_").or_else(|| rest.strip_prefix(b"bufu_")).map(|id| (false, id)),
    }
}
/// Why a pass cannot read this texture: it would read what it writes. `name` has no ending.
pub fn refusal(name: &[u8], outputs: &[&[u8]], pingpong: &[u8], p: &Input) -> Option<Refusal> {
    if p.writes_scene {
        let is_scene = match p.stage {
            stage::POST => name == b"$user$albedo" || name == b"$user$generic",
            stage::SCENE => name == b"$user$generic0",
            _ => false,
        };
        match (p.stage, name) {
            _ if !p.writes_heat && is_scene => return Some(Refusal::Scene),
            (stage::GBUFFER, b"$user$albedo") => return Some(Refusal::Albedo),
            (_, b"$user$heat") if p.writes_heat => return Some(Refusal::Heat),
            (stage::LIGHTING, b"$user$accum") => return Some(Refusal::Light),
            _ => {}
        }
    }
    let Some((is_picture, id)) = target_of(name) else { return None };
    if !p.writes_scene {
        if let Some(number) = outputs.iter().position(|&o| o == id) {
            return Some(Refusal::Output(number));
        }
    }
    let is_pingpong = is_picture && !pingpong.is_empty() && pingpong == id;
    is_pingpong.then_some(Refusal::PingPong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_does_not_read_what_it_writes() {
        let pass = |stage, writes_scene| Input { stage, writes_scene, writes_heat: false };
        let ask = |name: &[u8], p: Input| refusal(name, &[b"glow", b"mist"], b"other", &p);
        assert_eq!(ask(b"$user$generic0", pass(stage::SCENE, true)), Some(Refusal::Scene));
        assert_eq!(ask(b"$user$generic0", pass(stage::POST, true)), None);
        assert_eq!(ask(b"$user$busbufu_mist", pass(stage::POST, false)), Some(Refusal::Output(1)));
        assert_eq!(ask(b"$user$bus_mist", pass(stage::POST, true)), None);
        assert_eq!(ask(b"$user$bus_other", pass(stage::POST, false)), Some(Refusal::PingPong));
        assert_eq!(ask(b"$user$busbuf_other", pass(stage::POST, false)), None);
    }
}
