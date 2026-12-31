//! The grass of the level that is played, `CDetailManager`: when it is looked for and drawn, and what bends it.

use super::models::{PICTURE, SHADOWS};
use super::{card, numbers, parts, Bends, Measured};
use crate::engine_settings::psDeviceFlags;
use crate::file_system::game;
use crate::gpu::dx11::binding;
use crate::gpu::dx11::objects::Answer;
use crate::graphics::backend::QuickName;
use crate::graphics::detail::{Frame, Picture};
use crate::graphics::detail_draw::{self, Drawing, File, Meadow};
use crate::graphics::detail_wind::Swing;
use crate::graphics::engine::engine;
use crate::graphics::lamp::Lamp;
use crate::graphics::settings::{flags::R2FLAG_EXP_MT_CALC, ps_r2_ls_flags, ps_ssfx_grass_interactive, ps_ssfx_int_grass_params_1};
use crate::graphics::{constants, hom, painter, sector};
use crate::math::{Vec3, Vec4};
use core::mem::MaybeUninit;
use core::ptr::{null_mut, NonNull};
use core::sync::atomic::{AtomicPtr, Ordering};

/// `rsDetails`
const DRAW_GRASS: u32 = 1 << 6;

static MEADOW: AtomicPtr<Meadow> = AtomicPtr::new(null_mut());
/// That of the level, which stays until [`unload`]
fn meadow() -> Option<&'static Meadow> {
    // SAFETY: only the thread that draws loads and unloads it, while nobody looks for grass.
    unsafe { MEADOW.load(Ordering::Acquire).as_ref() }
}
/// The one to draw, if the player wants any
fn wanted() -> Option<&'static Meadow> {
    meadow().filter(|_| psDeviceFlags.get() & DRAW_GRASS != 0)
}
pub(super) fn is_there() -> bool {
    meadow().is_some()
}

/// Of `[details]` in the settings of the game
unsafe fn swing([a1, a2, r1, r2, speed]: [&core::ffi::CStr; 5]) -> Swing {
    let number = |name: &core::ffi::CStr| (parts().grass_setting)(name.as_ptr());
    Swing { turn: [number(r1), number(r2)], bend: [number(a1), number(a2)], speed: number(speed) }
}
pub(in crate::graphics) unsafe fn load() {
    detail_draw::xr_rs_meadow_take_settings();
    let files = game::files();
    if !files.exists(Some(c"$level$"), b"level.details") {
        return;
    }
    let Some(file) = files.open(&files.path_in(c"$level$", b"level.details")) else { return };
    let made = Meadow::read(&File {
        device: (*card().screen()).device,
        random: painter::random(),
        data: file.as_ptr(),
        size: file.len() as u32,
        swings: [
            swing([c"swing_normal_amp1", c"swing_normal_amp2", c"swing_normal_rot1", c"swing_normal_rot2", c"swing_normal_speed"]),
            swing([c"swing_fast_amp1", c"swing_fast_amp2", c"swing_fast_rot1", c"swing_fast_rot2", c"swing_fast_speed"]),
        ],
    });
    match made {
        Ok(made) => MEADOW.store(Box::into_raw(Box::new(made)), Ordering::Release),
        Err(why) => return engine().stop(why.to_bytes()),
    }
    if ps_r2_ls_flags.get() & R2FLAG_EXP_MT_CALC != 0 {
        (parts().grass_beside)(true, look);
    }
}
pub(in crate::graphics) unsafe fn unload() {
    (parts().grass_beside)(false, look);
    if let Some(gone) = NonNull::new(MEADOW.swap(null_mut(), Ordering::AcqRel)) {
        drop(Box::from_raw(gone.as_ptr()));
    }
}
/// With the settings of now
pub(super) unsafe fn reload() {
    unload();
    load();
    engine().say(meadow().map_or("! details_reload: no level.details".into(), |m| format!("* details_reload: {} mesh(es)", m.kinds())));
}

/// Finds what is seen, once for each picture. Whoever comes second, this thread or another, waits for the first.
unsafe extern "C-unwind" fn look() {
    let Some(meadow) = wanted() else { return };
    let (p, n) = (parts(), numbers());
    let frame = Frame {
        level: (p.level)(),
        hom: hom::game(),
        passable: p.passable,
        xform: (*n).full_saved,
        eye: (*n).position_saved,
        number: *p.frame,
        outdoor: sector::outdoors(),
    };
    // This thread may come here before the one that draws what hides others.
    hom::draw_frame();
    (p.measure)(Measured::GrassSeen, true);
    detail_draw::xr_rs_meadow_look(meadow, &frame);
    (p.measure)(Measured::GrassSeen, false);
}

unsafe extern "C-unwind" fn failed(answer: Answer) {
    engine().say(format!("! Detail instance buffer Map failed: 0x{answer:08x}"));
}
/// `fade`: from this distance on blades get smaller in maps of light, or -1: with the distance to the lamp
unsafe fn drawing(fade: f32, lamp: Option<&Lamp>) -> Drawing<'static> {
    let p = parts();
    let shadow = *p.phase == SHADOWS;
    let outdoors = sector::outdoors();
    let sees = |scene| outdoors != sector::NONE && crate::graphics::scene::xr_rs_scene_sees(scene, outdoors);
    let in_sight = sees(p.scene) && lamp.filter(|_| shadow).is_none_or(|lamp| sees(lamp.scene));
    let mut what = Picture { shadow: shadow.into(), lamp: 0, lamp_pos: Vec3::ZERO, lamp_range_sqr: 0.0, fade, light: Vec3::ZERO };
    if let Some(lamp) = lamp {
        what.light = lamp.light.position;
        if shadow {
            (what.lamp, what.lamp_pos, what.lamp_range_sqr) = (1, lamp.light.position, lamp.light.range * lamp.light.range);
        }
    }
    Drawing {
        context: (*card().screen()).context.0,
        full: &(*numbers()).full,
        time: *p.time,
        frame: *p.frame,
        what,
        normal: (*p.phase == PICTURE).into(),
        in_sight: in_sight.into(),
        benders: tell_benders,
        failed,
    }
}
unsafe fn bends() -> Bends {
    let mut to = MaybeUninit::uninit();
    (parts().bends)(&mut to);
    to.assume_init()
}
pub(super) unsafe fn draw(fade: f32) {
    let Some(meadow) = wanted() else { return };
    look(); // if the other thread has not done it, or not yet
    let (p, bends) = (parts(), bends());
    (p.measure)(Measured::GrassDrawn, true);
    // Shaders are told that grass is drawn.
    *bends.is_grass = 1.0;
    detail_draw::xr_rs_meadow_render(meadow, &drawing(fade, None), bends.wind, *p.time_step);
    *bends.is_grass = 0.0;
    (p.measure)(Measured::GrassDrawn, false);
}
/// Into the map of a lamp
pub(super) unsafe fn draw_for(lamp: &Lamp) {
    if let Some(meadow) = meadow() {
        detail_draw::xr_rs_meadow_draw(meadow, &drawing(-1.0, Some(lamp)));
    }
}
/// After all pictures of a frame
pub(super) fn clear() {
    if let Some(meadow) = meadow() {
        detail_draw::xr_rs_meadow_clear(meadow);
    }
}

/// 16 places, then 16 directions
const BENDERS: usize = 32;
/// `upload_benders`: tells the shaders in use, of grass or trees, who bends them.
pub(super) unsafe extern "C-unwind" fn tell_benders() {
    static SETUP: QuickName = QuickName::new(c"benders_setup");
    static NOW: QuickName = QuickName::new(c"benders_pos");
    static BEFORE: QuickName = QuickName::new(c"benders_prevpos");
    let [by_player, how_many, ..] = ps_ssfx_grass_interactive.get();
    let r = card();
    // The first one is the player.
    let count = if how_many > 0.0 { (how_many + 1.0).min(16.0) as u32 } else { 0 };
    if count != 0 {
        r.row(r.quick(&SETUP), &ps_ssfx_int_grass_params_1.get());
    }
    // Places that nobody has now are 0, so that nobody who was there before still bends it.
    let (mut now, mut before) = ([Vec4::new(0.0, 0.0, 0.0, 0.0); BENDERS], [Vec4::new(0.0, 0.0, 0.0, 0.0); BENDERS]);
    let player = (by_player > 0.0).then(|| &*(&raw const (*numbers()).position).cast());
    crate::grass::for_shader(crate::grass::game(), player, count, now.as_mut_ptr().cast(), before.as_mut_ptr().cast());
    for (name, rows) in [(&NOW, &now), (&BEFORE, &before)] {
        // Some shaders have only the places, not where the grass goes.
        let Some((_, room)) = constants::array(r.quick(name), binding::VERTEX) else { continue };
        let count = (room as usize / size_of::<Vec4>()).min(BENDERS);
        let to = r.memory(r.quick(name), binding::VERTEX, (count * size_of::<Vec4>()) as u32);
        if !to.is_null() {
            to.cast::<Vec4>().copy_from_nonoverlapping(rows.as_ptr(), count);
        }
    }
}

// ---- For the renderer. SAFETY of all: only the thread that draws, while nobody else looks for grass

#[no_mangle]
pub(in crate::graphics) unsafe extern "C-unwind" fn xr_rs_grass_reload() {
    reload();
}
