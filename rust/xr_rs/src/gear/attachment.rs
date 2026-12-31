//! What a thing that scripts attach knows of itself: how it hangs on its parent, its screen, whether it plays a motion,
//! and where the tree of the level last saw it. The rest of `script_attachment` (`src/xrGame/script_attachment_manager.cpp`)
//! is in [`crate::attached`]. The rules are in [`super::attachments`].

use super::attachments::{angles, bounds, middle, placed, Moves, Offset};
use crate::math::{Matrix, Sphere, Vec3};

/// `script_attachment_type`
mod kind {
    pub const HUD: u16 = 0;
    pub const WORLD: u16 = 1;
    pub const NONE: u16 = 3;
}

/// How something hangs. Scripts set it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Hung {
    pub position: Vec3,
    /// In degrees
    pub rotation: Vec3,
    pub origin: Vec3,
    pub scale: Vec3,
    /// What the others come to
    pub place: Matrix,
}

impl Hung {
    const STRAIGHT: Hung = Hung { position: Vec3::ZERO, rotation: Vec3::ZERO, origin: Vec3::ZERO, scale: Vec3::splat(1.0), place: Matrix::IDENTITY };

    fn settle(&mut self, is_scaled: bool) {
        let mut o = Offset {
            position: self.position,
            rotation: self.rotation,
            origin: self.origin,
            scale: self.scale,
            is_scaled: is_scaled as u32,
            place: self.place,
        };
        o.decide();
        self.place = o.place;
    }
}

/// `XrRsAttachment`
#[repr(C)]
pub struct Attachment {
    pub hung: Hung,
    pub screen: Hung,
    /// Its place in the frame before
    pub place_before: Matrix,
    /// 0 is that of what draws it
    pub fov: f32,
    /// When its motion is over, in ms
    pub motion_end: u32,
    /// The frame in which it was last updated
    pub frame: u32,

    pub kind: u16,
    /// Which shaders its model has: the same as `kind`, or none yet
    pub shaders: u16,
    /// Of its parent
    pub bone: u16,
    /// Its own
    pub screen_bone: u16,
    pub light_bone: u16,
    /// Who drew it last
    pub owner: u16,

    pub hud_category: u8,
    pub is_visible: bool,
    pub plays: bool,
    pub stops_camera: bool,
    /// It hangs on nothing but the level.
    pub on_level: bool,
    /// Its shapes are part of the body of its parent.
    pub has_solids: bool,
    pub is_frozen: bool,
    pub draws_often: bool,
}

/// Also what only Rust sees
#[repr(C)]
pub struct Whole {
    pub seen: Attachment,
    /// Where it was when the tree of the level was last asked
    last: Option<Vec3>,
}

/// `spatial_update`: what is known of its model and of the tree
#[repr(C)]
pub struct Bounds {
    pub place: Matrix,
    /// In the model
    pub ball: Sphere,
    /// Of the tree. Also the answer
    pub known: Sphere,
}

const EPS_MOVES: f32 = 0.25;

impl Whole {
    pub fn new() -> Whole {
        Whole {
            seen: Attachment {
                hung: Hung::STRAIGHT,
                screen: Hung::STRAIGHT,
                place_before: Matrix::IDENTITY,
                fov: 0.0,
                motion_end: 0,
                frame: 0,
                kind: kind::WORLD,
                shaders: kind::NONE,
                bone: 0,
                screen_bone: 0,
                light_bone: 0,
                owner: u16::MAX,
                hud_category: 0,
                is_visible: true,
                plays: false,
                stops_camera: true,
                on_level: false,
                has_solids: false,
                is_frozen: false,
                draws_often: false,
            },
            last: None,
        }
    }

    /// `RecalcOffset`. In the level its body has the scale.
    pub fn settle(&mut self) {
        self.seen.hung.settle(!self.seen.on_level);
    }

    /// `RecalcScriptUIOffset`
    pub fn settle_screen(&mut self) {
        self.seen.screen.settle(true);
    }

    /// Its body has moved in the level.
    pub fn body_moved(&mut self, place: &Matrix) {
        self.seen.hung.position = place.c;
        self.seen.hung.rotation = angles(place, true);
    }

    /// Where it is, on a bone of its parent or on the parent itself
    pub fn place(&self, parent: &Matrix, bone: Option<&Matrix>) -> Matrix {
        placed(parent, bone, &self.seen.hung.place)
    }

    /// `spatial_move`: the ball around it in the world
    pub fn ball(&self, b: &Bounds) -> Sphere {
        bounds(&b.place, self.seen.hung.scale, &b.ball)
    }

    /// `spatial_update`: whether the tree has to put it somewhere else, and where
    pub fn moves(&mut self, b: &mut Bounds) -> bool {
        let position = b.place.c;
        let mut m = Moves {
            position,
            has_last: self.last.is_some() as u32,
            last: self.last.unwrap_or(Vec3::ZERO),
            middle: middle(b.ball.p),
            known_middle: b.known.p,
            radius: b.ball.r,
            known_radius: b.known.r,
            eps_position: EPS_MOVES,
            eps_radius: EPS_MOVES,
            is_same_place: 0,
            moves: 0,
        };
        m.decide();
        if m.is_same_place == 0 {
            self.last = Some(position);
        }
        if m.moves != 0 {
            b.known = self.ball(b);
        }
        m.moves != 0
    }

    /// A motion begins. 0 is one that goes on for ever.
    pub fn begin(&mut self, now: u32, millis: u32) {
        self.seen.plays = millis > 0;
        if millis > 0 {
            self.seen.motion_end = now.wrapping_add(millis);
        }
    }

    /// Whether its motion has just ended
    pub fn is_over(&mut self, now: u32) -> bool {
        let over = self.seen.plays && now >= self.seen.motion_end;
        self.seen.plays &= !over;
        over
    }

    /// What hangs on another thing is drawn together with it: whether its model needs the other shaders now.
    pub fn changes_shaders(&mut self, root: &Attachment) -> bool {
        let shaders = if root.kind == kind::WORLD || root.on_level { kind::WORLD } else { kind::HUD };
        std::mem::replace(&mut self.seen.shaders, shaders) != shaders
    }

    /// Kinds that there are not are in the world. False if nothing changes
    pub fn set_kind(&mut self, to: u16) -> bool {
        let to = if to < kind::NONE { to } else { kind::WORLD };
        std::mem::replace(&mut self.seen.kind, to) != to
    }
}

impl Default for Whole {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motion_ends_once() {
        let mut a = Whole::new();
        assert!(!a.is_over(9));
        a.begin(10, 5);
        assert!(!a.is_over(14) && a.is_over(15) && !a.is_over(16));
        a.begin(20, 5);
        a.begin(20, 0);
        assert!(!a.is_over(99));
    }

    #[test]
    fn shaders_go_with_what_it_hangs_on() {
        let (mut root, mut a) = (Whole::new(), Whole::new());
        assert!(a.changes_shaders(&root.seen) && !a.changes_shaders(&root.seen));
        assert!(root.set_kind(2) && !root.set_kind(2) && a.changes_shaders(&root.seen));
        root.seen.on_level = true;
        assert!(a.changes_shaders(&root.seen) && root.set_kind(7) && root.seen.kind == kind::WORLD);
    }

    #[test]
    fn the_tree_hears_of_moves() {
        let mut a = Whole::new();
        let ball = Sphere { p: Vec3::ZERO, r: 1.0 };
        let mut b = Bounds { place: Matrix::translate(Vec3::new(0.1, 0.0, 0.0)), ball, known: ball };
        assert!(a.moves(&mut b) && b.known.p.x == 0.1);
        assert!(!a.moves(&mut b));
        b.place.c.x = 0.4;
        assert!(a.moves(&mut b) && b.known.p.x == 0.4);
    }
}
