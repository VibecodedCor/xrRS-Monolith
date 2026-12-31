//! What maps need of the pictures of their windows.

use super::super::map::Corner;
use super::super::map_state::Stand;
use super::super::screen::{self, Point};
use super::picture::{self, Shader};
use super::*;
use crate::graphics::picture_list::kind::TRIANGLES;

/// How a window stands
pub unsafe fn stand(w: Face) -> Stand {
    let Picture { pic, look, .. } = &*picture(w);
    Stand { place: w.rect(), pivot: pic.pivot, heading: look.angle, kx: screen::narrow(), turns: look.is_turned.into() }
}
/// Whether it turns with what it shows
pub unsafe fn is_free_to_turn(w: Face) -> bool {
    let look = &picture(w).look;
    look.is_turned && !look.keeps_turn
}
pub unsafe fn let_turn(w: Face, on: bool) {
    picture(w).look.is_turned = on;
}
pub unsafe fn turn_around(w: Face, at: Vec2) {
    picture(w).pic.turn_around(Some((at, Vec2::ZERO, false)));
}
pub unsafe fn tint(w: Face) -> u32 {
    picture(w).pic.color
}
/// The texture that it was given last
pub unsafe fn texture(w: Face) -> CString {
    picture(w).name.clone().unwrap_or_default()
}
pub unsafe fn part(w: Face) -> Rect {
    picture(w).pic.texture
}
pub unsafe fn show_part(w: Face, part: Rect) {
    picture(w).pic.show_part(part);
}
/// Gives it a picture of the list, or a texture as it is. Returns what it is drawn with
pub unsafe fn load_icon(w: Face, texture: &CStr, shader: Option<&CStr>) -> Shader {
    let picture = picture(w);
    picture.load(texture.as_ptr(), shader.unwrap_or(picture::DEFAULT).as_ptr());
    picture.shader.clone()
}
pub unsafe fn use_shader(w: Face, shader: &Shader) {
    picture(w).shader = shader.clone();
}
/// Its size and angle follow an animation from the size that it has now.
pub unsafe fn swing(w: Face, animation: &CStr, over_and_over: bool) {
    set_swing(w, animation.as_ptr(), over_and_over);
}
pub unsafe fn swing_again(w: Face) {
    lights::xr_rs_light_restart(&mut (*body(w)).swing, clock().now);
}
pub unsafe fn forget_hint(w: Face) {
    picture(w).hint = CString::default();
}
/// Nothing in it is drawn outside of this. An empty one is refused.
pub unsafe fn cut_at(w: Face, to: &Rect) {
    set_clip(w, to);
}
pub unsafe fn text_in_center(w: Face) {
    (*words::of(w)).block.align = words::CENTER;
}
/// Triangles between the first corner and each two that follow each other
pub unsafe fn draw_fan(w: Face, corners: &[Corner]) {
    let Picture { pic, shader, .. } = &*picture(w);
    let point = |c: &Corner| Point { at: c.at, uv: c.uv, color: pic.color };
    let all: Vec<Point> = corners[1..].windows(2).flat_map(|two| [&corners[0], &two[1], &two[0]]).map(point).collect();
    screen::draw_points(shader.raw().cast(), TRIANGLES, all.into_iter());
}
