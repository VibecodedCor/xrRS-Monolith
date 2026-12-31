//! Light of lamps that is seen in the air

use super::host::LightShader;
use super::numbers::{beam, beam_whole, color, shadow};
use super::{canvas, Kept, Lamp, Painter, State, Stencil, Target};

impl Painter<'_> {
    /// Beams are as strong as the setting up to 20 metres, and gone at 120. Only with a setting for that.
    fn fade_beam(&self, lamp: &mut Lamp) {
        let [on, strength] = [self.now.beams.x, self.now.beams.y];
        if on > 0.0 {
            lamp.beam_strength = strength - ((lamp.seen.distance - 20.0) * 0.01).max(0.0).min(1.0) * strength;
            lamp.beam = !(lamp.beam_strength <= 0.0);
        }
    }
    fn into_lamp_beams(&self, kept: &mut Kept) {
        if self.now.sss_beams == 0 {
            return self.into_beams(kept);
        }
        self.targets([Target::SssVolumetric, Target::None, Target::None], canvas::Depth::None);
        if kept.lamp_beams == 0 {
            kept.lamp_beams = 1;
            self.clear(Target::SssVolumetric);
        }
    }
}

pub fn slices(p: &Painter, kept: &mut Kept, lamp: &mut Lamp) {
    p.fade_beam(lamp);
    p.into_lamp_beams(kept);
    p.world(&lamp.place);
    let maps = shadow(p.now, lamp, false);
    let beam = beam(p.now, lamp);
    let light = color(p.now, beam.color, lamp.direction, lamp.position, lamp.beam_length * lamp.range * 0.95);

    (p.host.give_map)(p.host.canvas.to, LightShader::LampSlices);
    p.element(LightShader::LampSlices, None, -1, 0);
    p.vector(c"Ldynamic_pos", &light.position.with_w(light.falloff));
    p.vector(c"Ldynamic_color", &light.color.with_w(light.gloss));
    p.set_maps(&maps.shadow, &maps.picture);
    p.vector(c"vMinBounds", &beam.min.with_w(0.0));
    p.vector(c"vMaxBounds", &beam.max.with_w(0.0));
    for (row, plane) in (0..).zip(&beam.planes) {
        p.row(c"FrustumClipPlane", row, plane);
    }
    p.state(State::Colors, canvas::WITHOUT_ALPHA);
    (p.host.draw_slices)(p.host.canvas.to, beam.slices);
    p.state(State::Colors, canvas::ALL_COLORS);
}

/// One drawing, whose shader goes along the beam
pub fn whole(p: &Painter, kept: &mut Kept, lamp: &mut Lamp) {
    p.fade_beam(lamp);
    if !lamp.beam {
        return;
    }
    p.into_lamp_beams(kept);
    p.world(&lamp.place);
    let light = beam_whole(lamp);
    p.brush.element(canvas::Shader::Combine, 5);
    p.state(State::Cull, canvas::CULL_CW);
    p.stencil(Stencil::off());
    p.state(State::Colors, canvas::ALL_COLORS);
    p.vector(c"Ldynamic_pos", &lamp.position.with_w(light.falloff));
    p.vector(c"Ldynamic_dir", &light.direction.with_w(light.cone));
    p.vector(c"Ldynamic_color", &light.color.with_w(lamp.fade));
    p.set_matrix(c"m_shadow", &shadow(p.now, lamp, true).shadow);
    p.draw_volume(lamp.kind);
}
