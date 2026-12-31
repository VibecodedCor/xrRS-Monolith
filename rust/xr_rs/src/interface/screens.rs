//! The smaller screens: the main menu's wheel (`ui/UIMMShniaga.cpp`), tutorials and films
//! (`ui/UIGameTutorial.cpp`, `ui/UIGameTutorialSimpleItem.cpp`, `ui/UIGameTutorialVideoItem.cpp`), the
//! buttons and the legend of the PDA's map (`ui/UIMapWnd2.cpp`, `ui/UIMapLegend.cpp`), the options for keys
//! (`ui/UIKeyBinding.cpp`), the menus of recorded games (`ui/UIDemoPlayControl.cpp`), the cursor
//! (`UICursor.cpp`) and the keys that dialogs get (`UIDialogHolder.cpp`).
//!
//! The C++ has the windows, sounds, films and scripts. Times are in milliseconds of the engine's clock, which
//! starts again at 0 after 49 days.

use crate::math::crt;
use crate::math::scalar::{clamp, i_floor, is_zero, max};
use crate::math::{IVec2, Vec2, EPS, EPS_S};

// ---- the main menu's wheel ----

/// Where the wheel rolls to and how long it takes
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Roll {
    pub to: f32,
    pub time: u32,
}

/// A C++ `u32(x)` on x64: the lower half of a whole number with 64 bits
fn whole(x: f32) -> u32 {
    if x.abs() < 9.0e18 {
        x as i64 as u32
    } else {
        0
    }
}

/// The wheel begins to roll to a button. Far ways take longer, but not in proportion.
pub fn roll(from: f32, button: f32, magnifier: f32, offset: f32, height: f32) -> Roll {
    let to = button - magnifier + offset;
    let time = whole(crt::logf(1.0 + (from - to).abs()) / crt::logf(height) * 300.0);
    Roll { to, time: time.max(100) }
}

/// Where the wheel is; none when it has arrived. It is fast first and then slows down.
pub fn wheel_at(from: f32, to: f32, start: u32, time: u32, now: u32) -> Option<f32> {
    if start <= now.wrapping_sub(time) {
        return None;
    }
    let passed = now.wrapping_sub(start);
    let part = if passed <= time { crt::logf(1.0 + passed as f32 * 10.0 / time as f32) / crt::logf(11.0) } else { 1.0 };
    let way = part * (to - from).abs();
    Some(if to - from < 0.0 { from - way } else { from + way })
}

/// What a key does in the main menu
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum MenuKey {
    /// The key is for someone else.
    NotMine,
    Nothing,
    Previous,
    Next,
    Press,
    /// Back to the first page
    Back,
}

pub fn menu_key(key: i32, selected: i32, buttons: i32, is_first_page: bool) -> MenuKey {
    const ESCAPE: i32 = 0x01;
    const RETURN: i32 = 0x1C;
    const UP: i32 = 0xC8;
    const DOWN: i32 = 0xD0;
    match key {
        UP if selected > 0 => MenuKey::Previous,
        DOWN if selected < buttons - 1 => MenuKey::Next,
        ESCAPE if !is_first_page => MenuKey::Back,
        RETURN => MenuKey::Press,
        UP | DOWN | ESCAPE => MenuKey::Nothing,
        _ => MenuKey::NotMine,
    }
}

// ---- tutorials ----

/// A word in the file with the tutorials, in any case
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Word {
    Other,
    On,
    Off,
    One,
    Any,
    Video,
}

pub fn word(text: &[u8]) -> Word {
    [(&b"on"[..], Word::On), (b"off", Word::Off), (b"1", Word::One), (b"any", Word::Any), (b"video", Word::Video)]
        .into_iter()
        .find(|(name, _)| text.eq_ignore_ascii_case(name))
        .map_or(Word::Other, |(_, word)| word)
}

/// What a step of a tutorial shows on the PDA
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PdaPage {
    Nothing,
    Tasks,
    Ranking,
    Logs,
    SecondTask,
}

pub fn pda_page(section: &[u8]) -> PdaPage {
    [
        (&b"pda_tasks"[..], PdaPage::Tasks),
        (b"pda_ranking", PdaPage::Ranking),
        (b"pda_logs", PdaPage::Logs),
        (b"pda_show_second_task_wnd", PdaPage::SecondTask),
    ]
    .into_iter()
    .find(|(name, _)| section.eq_ignore_ascii_case(name))
    .map_or(PdaPage::Nothing, |(_, page)| page)
}

/// What becomes of the game's clock
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Pause {
    AsItIs,
    Stop,
    GoOn,
}

/// A tutorial that needs a pause makes one, and one that needs the clock ends it. At the end all is as it
/// was before: `was_paused`.
pub fn pause(needs_pause: bool, needs_clock: bool, was_paused: bool, is_start: bool) -> Pause {
    match (was_paused, is_start) {
        (false, true) if needs_pause => Pause::Stop,
        (false, false) if needs_pause => Pause::GoOn,
        (true, true) if needs_clock => Pause::GoOn,
        (true, false) if needs_clock => Pause::Stop,
        _ => Pause::AsItIs,
    }
}

fn seconds(time: u32) -> f32 {
    time as f32 / 1000.0
}

/// When a step began, in seconds; below zero as long as it has not been drawn. Its clock starts with the
/// second frame.
pub fn step_start(start: f32, now: u32) -> f32 {
    if start < -2.0 {
        -1.0
    } else if start < 0.0 {
        seconds(now)
    } else {
        start
    }
}

pub fn is_step_playing(start: f32, length: f32, now: u32) -> bool {
    start < 0.0 || start + length > seconds(now)
}

/// The part of a step that is over, for scripts
pub fn step_part(start: f32, length: f32, now: u32) -> f32 {
    if start < 0.0 || is_zero(length, EPS_S) {
        0.0
    } else {
        (seconds(now) - start) / length
    }
}

/// Whether a text or picture of a step is there now
pub fn is_picture_there(start: f32, from: f32, length: f32, now: u32) -> bool {
    let now = seconds(now);
    let start = if start < 0.0 { now } else { start };
    now > start + from - EPS && now < start + from + length + EPS
}

/// The key that ends every step: any key
pub const ANY_KEY: i32 = 9999;

/// Whether a step that waits for `wanted` may end now that `key` is pressed. No key is bound to -1.
pub fn may_end(wanted: i32, key: i32) -> bool {
    wanted == -1 || wanted == ANY_KEY || wanted == key
}

/// The game's number for a button of the mouse; 0 for others
pub fn mouse_key(button: i32) -> i32 {
    const FIRST: i32 = 0xED + 100;
    if (0..8).contains(&button) {
        FIRST + button
    } else {
        0
    }
}

/// Actions whose held keys are pressed again when others get the keys: walking, looking, crouching and
/// firing. The numbers are those of `EGameActions`.
pub fn is_pressed_again(action: i32) -> bool {
    matches!(action, 0..=3 | 5 | 6 | 8..=13 | 30)
}

// ---- films ----

/// As wide as the screen. On wide screens everything is squeezed, so films are higher there.
pub fn film_size(width: f32, height: f32, is_wide: bool) -> Vec2 {
    const SCREEN: f32 = 1024.0;
    let height = height * (SCREEN / width);
    Vec2::new(SCREEN, if is_wide { height * 1.2 } else { height })
}

pub fn film_start(now: u32, delay: f32) -> u32 {
    now.wrapping_add(i_floor(delay * 1000.0) as u32)
}

// ---- the map ----

/// How the map moves with the buttons up, left, right and down; none if none is pressed
pub fn map_move(is_pressed: [bool; 4], step: f32) -> Option<Vec2> {
    let ways = [Vec2::new(0.0, step), Vec2::new(step, 0.0), Vec2::new(-step, 0.0), Vec2::new(0.0, -step)];
    is_pressed.iter().position(|&p| p).map(|i| ways[i])
}

/// A line of the legend is as high as its text, if that is higher than the layout says.
pub fn legend_height(text: f32, text_height: f32, height: f32) -> f32 {
    max(text + text_height, height)
}

// ---- the cursor ----

/// Size of the interface, whatever the window's
const WHOLE: Vec2 = Vec2::new(1024.0, 768.0);

fn on_screen(at: Vec2) -> Vec2 {
    Vec2::new(clamp(at.x, 0.0, WHOLE.x), clamp(at.y, 0.0, WHOLE.y))
}

/// Where the cursor is when that of Windows is over `pixel` of a window
pub fn cursor_in_window(pixel: IVec2, window: [u32; 2]) -> Vec2 {
    on_screen(Vec2::new(pixel.x as f32 * (WHOLE.x / window[0] as f32), pixel.y as f32 * (WHOLE.y / window[1] as f32)))
}

pub fn cursor_moved(at: Vec2, dx: i32, dy: i32) -> Vec2 {
    on_screen(Vec2::new(at.x + dx as f32, at.y + dy as f32))
}

/// The pixel of a window below the cursor
pub fn cursor_pixel(at: Vec2, window: [u32; 2]) -> IVec2 {
    IVec2::new(i_floor(at.x / (WHOLE.x / window[0] as f32)), i_floor(at.y / (WHOLE.y / window[1] as f32)))
}

// ---- dialogs ----

/// The button of the mouse that dialogs know behind a key: 1 left, 2 right, 3 middle, 0 none
pub fn click(key: i32) -> u32 {
    (1..=3).find(|&button| mouse_key(button - 1) == key).unwrap_or(0) as u32
}

/// Whether a key that a dialog leaves alone still reaches the player: from jumping up to the cameras, so
/// not the keys that turn the view.
pub fn is_for_player(action: i32) -> bool {
    const DOWN: i32 = 3;
    const FIRST_CAMERA: i32 = 14;
    action > DOWN && action < FIRST_CAMERA
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_arrives() {
        let r = roll(0.0, 300.0, 100.0, 5.0, 768.0);
        assert_eq!(r.to, 205.0);
        assert!(r.time > 200 && r.time < 300);
        assert_eq!(wheel_at(0.0, 205.0, 1000, r.time, 1000), Some(0.0));
        assert!(wheel_at(0.0, 205.0, 1000, r.time, 1000 + r.time / 2).unwrap() > 102.5);
        assert_eq!(wheel_at(0.0, 205.0, 1000, r.time, 1000 + r.time), None);
        assert_eq!(roll(5.0, 5.0, 0.0, 0.0, 768.0).time, 100);
    }

    #[test]
    fn steps() {
        assert_eq!(step_start(step_start(-3.0, 5000), 6000), 6.0);
        assert!(is_step_playing(-1.0, 0.0, 9999));
        assert!(!is_step_playing(6.0, 1.0, 7000));
        assert_eq!(step_part(6.0, 2.0, 7000), 0.5);
        assert!(is_picture_there(6.0, 1.0, 1.0, 7500) && !is_picture_there(6.0, 1.0, 1.0, 6500));
        assert_eq!(pause(true, false, false, true), Pause::Stop);
        assert_eq!(pause(true, false, true, false), Pause::AsItIs);
        assert_eq!(word(b"ON"), Word::On);
        assert!(is_pressed_again(30) && !is_pressed_again(4));
    }

    #[test]
    fn places() {
        assert_eq!(film_size(512.0, 256.0, false), Vec2::new(1024.0, 512.0));
        assert_eq!(map_move([false, true, true, false], 10.0), Some(Vec2::new(10.0, 0.0)));
        assert_eq!(map_move([false; 4], 10.0), None);
    }
}
