//! What moves in the window: the crab on its X-ray film, and how things come and go.

use eframe::egui::{emath::easing, epaint::Vertex, pos2, vec2, Color32, Mesh, Pos2, Rect, TextureId, Vec2};

/// How far something is that began at `since` and takes `length` seconds: fast at first, then slowly to its place
pub fn eased(clock: f32, since: f32, length: f32) -> f32 {
    easing::cubic_out(((clock - since) / length).clamp(0.0, 1.0))
}

/// From 0 to 1 between two numbers, smooth at both ends
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// Something that slides from one number to another
#[derive(Clone, Copy)]
pub struct Slide {
    from: f32,
    to: f32,
    since: f32,
}

impl Slide {
    const LENGTH: f32 = 0.32;
    pub fn at(place: f32) -> Self {
        Slide { from: place, to: place, since: -Self::LENGTH }
    }
    pub fn go(&mut self, clock: f32, to: f32) {
        if self.to != to {
            *self = Slide { from: self.now(clock), to, since: clock };
        }
    }
    pub fn now(&self, clock: f32) -> f32 {
        self.from + (self.to - self.from) * eased(clock, self.since, Self::LENGTH)
    }
    pub fn moves(&self, clock: f32) -> bool {
        clock - self.since < Self::LENGTH
    }
}

/// Size of the picture, in which all places below are
const FILM: Vec2 = vec2(907.0, 575.0);
/// The picture bends at the corners of this many fields.
const FIELDS: [usize; 2] = [60, 38];

/// How the crab is at a moment
#[derive(Clone, Copy, Default)]
pub struct Pose {
    /// Seconds, for what it does all the time
    pub clock: f32,
    /// 0 to 1: how far the claws are closed
    pub snap: f32,
}

fn turned(p: Pos2, around: Pos2, angle: f32, weight: f32) -> Vec2 {
    let (sin, cos) = (angle * weight).sin_cos();
    let d = p - around;
    vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos) - d
}

/// How far a place of the picture goes. The feet stay where they are.
fn bend(p: Pos2, pose: Pose) -> Vec2 {
    let breath = (pose.clock * 1.1).sin() * 2.5 * (1.0 - smooth(250.0, 520.0, p.y));
    let right = p.x > FILM.x / 2.0;
    // Both arms are nearly the same, seen in a mirror.
    let q = if right { pos2(FILM.x - 5.0 - p.x, p.y - 12.0) } else { p };
    let phase = if right { 1.9 } else { 0.0 };
    // The arm turns in its elbow. Beside it are the shoulder and the legs, which don't.
    let high = smooth(290.0, 220.0, q.y);
    let inner = 165.0 + 110.0 * high;
    let arm = smooth(390.0, 230.0, q.y) * smooth(inner + 90.0, inner, q.x);
    let swing = (pose.clock * 0.7 + phase).sin() * 0.03 + 0.05 * pose.snap;
    let mut way = turned(q, pos2(130.0, 390.0), swing, arm);
    // The two halves of the claw turn in the ball.
    let close = (pose.clock * 0.9 + phase).sin() * 0.03 + 0.15 * pose.snap;
    // Between them is a line that leans outwards.
    let inner_half = smooth(120.0, 150.0 + 0.7 * (140.0 - q.y).max(0.0), q.x);
    let first = inner_half * smooth(310.0, 255.0, q.x) * smooth(240.0, 200.0, q.y);
    let second = smooth(140.0, 90.0, q.y) * (1.0 - inner_half);
    way += turned(q, pos2(135.0, 175.0), -close, first) + turned(q, pos2(100.0, 150.0), close, second);
    if right {
        way.x = -way.x;
    }
    way + vec2(0.0, breath)
}

/// The film in `area`, bent. `color`: of a place, which is given in parts of the picture
pub fn film(texture: TextureId, area: Rect, pose: Pose, color: impl Fn(Pos2) -> Color32) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    let [w, h] = FIELDS;
    for y in 0..=h {
        for x in 0..=w {
            let uv = pos2(x as f32 / w as f32, y as f32 / h as f32);
            let place = (uv.to_vec2() * FILM).to_pos2();
            let to = (place + bend(place, pose)).to_vec2() / FILM * area.size();
            mesh.vertices.push(Vertex { pos: area.min + to, uv, color: color(uv) });
            if x < w && y < h {
                let n = (y * (w + 1) + x) as u32;
                let below = n + w as u32 + 1;
                mesh.add_triangle(n, n + 1, below);
                mesh.add_triangle(n + 1, below + 1, below);
            }
        }
    }
    mesh
}

/// A rectangle that goes from one color at the top to another at the bottom
pub fn fade(area: Rect, top: Color32, bottom: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    for (p, c) in [(area.left_top(), top), (area.right_top(), top), (area.left_bottom(), bottom), (area.right_bottom(), bottom)] {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    mesh
}

/// Whether the player switched animations off in Windows
#[cfg(windows)]
pub fn wants_calm() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on = 1i32;
    // SAFETY: what is asked for is one BOOL.
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    known != 0 && on == 0
}
#[cfg(not(windows))]
pub fn wants_calm() -> bool {
    std::env::var_os("XRRS_CALM").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slide_can_turn_around() {
        let mut slide = Slide::at(0.0);
        slide.go(10.0, 2.0);
        assert_eq!(slide.now(10.0), 0.0);
        let half = slide.now(10.1);
        assert!(half > 0.0 && half < 2.0);
        slide.go(10.1, 0.0);
        assert!((slide.now(10.1) - half).abs() < 1e-4);
        assert_eq!(slide.now(11.0), 0.0);
        assert!(!slide.moves(11.0));
    }

    #[test]
    fn the_film_never_folds() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), FILM);
        for n in 0..200 {
            let pose = Pose { clock: n as f32 * 0.37, snap: (n % 5) as f32 / 4.0 };
            let mesh = film(TextureId::default(), area, pose, |_| Color32::WHITE);
            for t in mesh.indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.vertices[i as usize].pos);
                let (d, e) = (b - a, c - a);
                assert!(d.x * e.y - d.y * e.x > 0.0, "at {a:?}, {n}");
            }
        }
    }
}
