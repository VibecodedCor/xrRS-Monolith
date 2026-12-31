//! 3D icons of items (`CUI3dStatic`): how much room each gets in the picture that all are drawn into, and
//! how a model is turned, sized and placed so that it fills its icon.

use crate::math::scalar::{max, min};
use crate::math::{Box3, Matrix, Rect, Vec2, Vec3};

/// Between two icons, for each of them.
pub const PADDING: u32 = 4;
/// Around an icon, for the filter and the shadows.
const FILTER_MARGIN: u32 = 6;
/// `UI_3D_ICON_ORTHO_HEIGHT`: how much of the world is seen from the bottom to the top.
const SEEN_HEIGHT: f32 = 2.0;
const EPS_S: f32 = 0.000_000_1;

/// `PrepareAtlas`: how large an icon is in the picture.
#[derive(Clone, Copy)]
pub struct Room {
    /// On the screen, in pixels.
    pub size: Vec2,
    /// Pixels of the picture for each of the screen.
    pub resolution: f32,
    /// How much the model is enlarged.
    pub scale: f32,
    pub picture: [u32; 2],
    /// Answers
    pub content: [u32; 2],
    pub margin: [u32; 2],
    pub whole: [u32; 2],
    pub fits: u32,
}

fn up(x: f32) -> u32 {
    x.ceil() as i64 as u32
}

impl Room {
    pub fn decide(&mut self) {
        // a model that is enlarged reaches out of its icon
        let more = max(0.0, self.scale.abs() - 1.0);
        self.content = [self.size.x, self.size.y].map(|s| up(s * self.resolution).max(1));
        self.margin = self.content.map(|s| FILTER_MARGIN.wrapping_add(up(s as f32 * more * 0.5)));
        for i in 0..2 {
            self.whole[i] = self.content[i].wrapping_add(self.margin[i].wrapping_mul(2));
        }
        self.fits = (0..2).all(|i| self.whole[i].wrapping_add(PADDING * 2) <= self.picture[i]) as u32;
    }
}

/// `PrepareAtlas`: icons stand in rows, like on shelves. The highest come first.
#[derive(Clone, Copy)]
pub struct Shelf {
    pub room: Room,
    /// Where the next one goes, and how high the shelf is so far. Begins with 4, 4, 0.
    pub x: u32,
    pub y: u32,
    pub height: u32,
    /// Answers: whether there is place left, the icon with its margins, without them, and its margins on the
    /// screen.
    pub is_placed: u32,
    pub whole: Rect,
    pub content: Rect,
    pub margin: Vec2,
}

impl Shelf {
    pub fn decide(&mut self) {
        let Room { size, picture, content, margin, whole, .. } = self.room;
        if self.x.wrapping_add(whole[0]).wrapping_add(PADDING) > picture[0] {
            self.x = PADDING;
            self.y = self.y.wrapping_add(self.height).wrapping_add(PADDING * 2);
            self.height = 0;
        }
        self.is_placed = (self.y.wrapping_add(whole[1]).wrapping_add(PADDING) <= picture[1]) as u32;
        if self.is_placed == 0 {
            return;
        }
        let at = |x: u32, y: u32, size: [u32; 2]| Rect::new(x as f32, y as f32, x.wrapping_add(size[0]) as f32, y.wrapping_add(size[1]) as f32);
        self.whole = at(self.x, self.y, whole);
        self.content = at(self.x.wrapping_add(margin[0]), self.y.wrapping_add(margin[1]), content);
        self.margin = Vec2::new(margin[0] as f32 * size.x / content[0] as f32, margin[1] as f32 * size.y / content[1] as f32);
        self.x = self.x.wrapping_add(whole[0]).wrapping_add(PADDING * 2);
        self.height = self.height.max(whole[1]);
    }
}

/// `DrawVisualIcon`: where a model is so that it fills its icon.
#[derive(Clone, Copy)]
pub struct Fit {
    pub bounds: Box3,
    pub radius: f32,
    /// Heading, pitch and bank that the icon asks for.
    pub angles: Vec3,
    pub scale: f32,
    /// How far from the eye.
    pub distance: f32,
    pub icon: Rect,
    pub picture: Vec2,
    /// Height by width.
    pub aspect: f32,
    pub view: Matrix,
    /// Answer
    pub place: Matrix,
}

/// `FromTargetToItem`: a place in the picture as one in front of the eye.
pub fn before_eye(at: Vec2, picture: Vec2, aspect: f32) -> Vec2 {
    let (half_width, half_height) = (picture.x * 0.5, picture.y * 0.5);
    let half_seen = SEEN_HEIGHT * 0.5;
    Vec2::new((at.x - half_width) * (half_seen / aspect) / half_width, (half_height - at.y) * half_seen / half_height)
}

impl Fit {
    pub fn decide(&mut self) {
        let Rect { x1, y1, x2, y2 } = self.icon;
        let seen = |x: f32, y: f32| before_eye(Vec2::new(x, y), self.picture, self.aspect);
        let (from, to) = (seen(x1, y1), seen(x2, y2));
        let (width, height) = ((to.x - from.x).abs(), (to.y - from.y).abs());

        let to_middle = |b: &Box3| {
            let c = b.center();
            Matrix::translate(Vec3::new(-c.x, -c.y, -c.z))
        };
        let turned = Matrix::from_hpb(self.angles.x, self.angles.y, self.angles.z).mul_43(&to_middle(&self.bounds));
        // measured after it is turned, so that it fills the icon
        let bounds = self.bounds.xform(&turned);
        let size = bounds.size();
        let scale = if size.x > EPS_S && size.y > EPS_S {
            min(width / size.x, height / size.y) * self.scale
        } else {
            min(width, height) / max(self.radius * 2.0, EPS_S) * self.scale
        };
        let middle = seen((x1 + x2) * 0.5, (y1 + y2) * 0.5);
        let in_middle = to_middle(&bounds).mul_43(&turned);
        let sized = Matrix::scale(Vec3::new(scale, scale, scale)).mul_43(&in_middle);
        let placed = Matrix::translate(Vec3::new(middle.x, middle.y, self.distance)).mul_43(&sized);
        self.place = self.view.invert().mul_43(&placed);
    }
}

/// `DrawAttachmentIcon`: where something is that hangs on a bone of the model, or on the model itself.
pub fn attached(to: &Matrix, bone: Option<&Matrix>, offset: &Matrix) -> Matrix {
    bone.map_or(*to, |b| to.mul_43(b)).mul_43(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_on_shelves() {
        let mut shelf = Shelf {
            room: Room {
                size: Vec2::new(80.0, 40.0),
                resolution: 1.0,
                scale: 1.0,
                picture: [256, 128],
                content: [0; 2],
                margin: [0; 2],
                whole: [0; 2],
                fits: 0,
            },
            x: PADDING,
            y: PADDING,
            height: 0,
            is_placed: 0,
            whole: Rect::new(0.0, 0.0, 0.0, 0.0),
            content: Rect::new(0.0, 0.0, 0.0, 0.0),
            margin: Vec2::new(0.0, 0.0),
        };
        shelf.room.decide();
        assert_eq!((shelf.room.whole, shelf.room.fits), ([92, 52], 1));
        let mut placed = Vec::new();
        for _ in 0..5 {
            shelf.decide();
            if shelf.is_placed != 0 {
                placed.push((shelf.whole.x1, shelf.whole.y1));
            }
        }
        assert_eq!(placed, [(4.0, 4.0), (104.0, 4.0), (4.0, 64.0), (104.0, 64.0)]);
    }

    #[test]
    fn a_model_fills_its_icon() {
        let bounds = Box3::new(Vec3::new(1.0, 2.0, 3.0), Vec3::new(5.0, 3.0, 4.0));
        let mut fit = Fit {
            bounds,
            radius: 2.0,
            angles: Vec3::ZERO,
            scale: 1.0,
            distance: 10.0,
            icon: Rect::new(0.0, 0.0, 1024.0, 768.0),
            picture: Vec2::new(1024.0, 768.0),
            aspect: 0.75,
            view: Matrix::IDENTITY,
            place: Matrix::IDENTITY,
        };
        fit.decide();
        let left = fit.place.transform_tiny(bounds.min);
        assert!((left.x + 1.0 / 0.75).abs() < 1e-5 && (left.y + 1.0 / 3.0).abs() < 1e-5, "{left:?}");
    }
}
