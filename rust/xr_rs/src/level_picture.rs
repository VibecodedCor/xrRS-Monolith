//! What a level draws, and in which order (`CLevel::OnRender`): the PDA in the hand and names of things near by into pictures of their own,
//! the world, what is shown over it, and lines for those who want to see what goes on.

use crate::debug_shapes;
use crate::engine_device::reshade;
use crate::game_settings::{flags::AF_3D_PDA, psActorFlags};
use crate::gpu::timeline::{self, xr_rs_timeline_scope_begin, xr_rs_timeline_scope_end};
#[cfg(windows)]
use crate::graphics::device::exports::xr_rs_device_overlay_end;
use crate::graphics::renderer::keep_shown;
use crate::graphics::settings::{ps_r4_hdr10_pda, ps_r__gpu_timeline};
use crate::interface::game_windows::{self, GameWindows};
use crate::interface::overlay;
use crate::interface::screen::xr_rs_cursor_draw;
use crate::physics::show;
use crate::scripts::markers;
use core::sync::atomic::{AtomicBool};

/// Of what the game is asked
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    HasGame,
    IsConsoleOpen,
    /// Names of things near by wait to be drawn by the player.
    Names,
    World,
    Bullets,
    /// The picture is one of what is seen through a scope.
    IsThroughScope,
    /// Every object and every attachment shows its body.
    Bodies,
}

/// Times a part of the picture on the graphics card. The name ends with 0.
pub(crate) unsafe fn timed<const N: usize>(name: &'static [u16; N], work: impl FnOnce()) {
    let scope = if ps_r__gpu_timeline.get() != 0 { xr_rs_timeline_scope_begin(name.as_ptr()) } else { timeline::NO_SCOPE };
    work();
    if scope != timeline::NO_SCOPE {
        xr_rs_timeline_scope_end(scope);
    }
}
macro_rules! timed {
    ($name:literal, $work:expr) => {{
        static NAME: [u16; $name.len()] = {
            let (mut wide, mut i) = ([0; $name.len()], 0);
            while i < wide.len() {
                wide[i] = $name[i] as u16;
                i += 1;
            }
            wide
        };
        timed(&NAME, || $work)
    }};
}

/// Draws all of it.
///
/// # Safety
/// The level is there, and this is the thread that draws.
pub unsafe fn draw(ask: impl Fn(Ask) -> bool) {
    if ask(Ask::HasGame) {
        if let Some(windows) = game_windows::now() {
            if psActorFlags.get() & AF_3D_PDA != 0 && windows.is_pda_shown() {
                timed!(b"ui_pda_3d\0", pda(windows, ask(Ask::IsConsoleOpen)));
            }
            ask(Ask::Names);
        }
    }
    ask(Ask::World);
    // It may have gone meanwhile.
    if !ask(Ask::HasGame) {
        return;
    }
    timed!(b"ui_tracers\0", {
        ask(Ask::Bullets);
    });
    if ask(Ask::IsThroughScope) {
        keep_shown(true);
    }
    if reshade::is_there() {
        timed!(b"reshade\0", reshade::draw());
    }
    timed!(b"ui_hud\0", {
        overlay::xr_rs_overlay_draw();
    });
    timed!(b"script_debug\0", {
        let _any = markers::draw_all();
        // The rigs have no device.
        #[cfg(windows)]
        if _any {
            xr_rs_device_overlay_end();
        }
    });
    if show::is_wanted() {
        ask(Ask::Bodies);
    }
    debug_shapes::draw();
}

/// The PDA, which the world shows in the player's hand
unsafe fn pda(windows: &GameWindows, is_console_open: bool) {
    /// Its cursor goes back to where it was when the PDA had the mouse last.
    static LOST_MOUSE: AtomicBool = AtomicBool::new(false);
    // Its colours are made for the screen only once, with the world.
    ps_r4_hdr10_pda.set(1);
    windows.draw_pda(is_console_open, &LOST_MOUSE);
    if windows.is_pda_on_top() {
        xr_rs_cursor_draw();
    }
    keep_shown(false);
    ps_r4_hdr10_pda.set(0);
}
