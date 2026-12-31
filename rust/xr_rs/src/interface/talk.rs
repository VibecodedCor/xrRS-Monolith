//! The window for talking to someone, from `ui/UITalkWnd.cpp` and `ui/UITalkDialogWnd.cpp`: what
//! happens next in a dialogue, keys and numbers of the questions, how high a line is, the camera that
//! turns to the other one, and the file with the voice.
//!
//! Only numbers and short texts: the C++ has the windows, the sounds and the dialogues. Which phrases and
//! dialogues are offered, and in what order, is in [`crate::rules::dialogs`].

use super::pda::Text;
use crate::math::angle;
use crate::math::scalar::max;
use crate::math::{Vec2, Vec3, PI_DIV_6};

/// What to do when the questions are listed anew
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Next {
    /// The other one is to speak.
    Nothing,
    /// List the dialogues that can be started.
    Topics,
    /// All phrases are empty: say any of them without asking the player.
    SayAny,
    /// List the phrases.
    Phrases,
    /// Look again from the start.
    Again,
}

/// The dialogue as it is now
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Dialogue {
    pub is_open: u32,
    pub do_we_speak: u32,
    pub phrases: u32,
    /// None of the phrases has a text. Also true without any phrases.
    pub are_all_empty: u32,
}

/// `has_said`: the player has just said an empty phrase, so nobody asks any more who speaks.
pub fn next(d: Dialogue, has_said: bool) -> Next {
    match (d.is_open != 0, d.are_all_empty != 0) {
        (false, _) if has_said => Next::Again,
        (false, _) => Next::Topics,
        (true, _) if !has_said && d.do_we_speak == 0 => Next::Nothing,
        (true, false) => Next::Phrases,
        (true, true) if !has_said && d.phrases != 0 => Next::SayAny,
        (true, true) => Next::Again,
    }
}

/// The number in front of a question and the key for it. Only the first ten have them, and the tenth
/// has the 0.
pub fn number(place: i32) -> Option<(Text<16>, i32)> {
    const ESCAPE: i32 = 1; // DIK_ESCAPE; 1 to 9 and 0 come after it
    let number = place.wrapping_add(1);
    if number > 10 {
        return None;
    }
    let mut text = Text::new();
    text.number(if number == 10 { 0 } else { number }, 1).text(b".");
    Some((text, ESCAPE.wrapping_add(number)))
}

/// How high a question is, with its text at `text_at`
pub fn question_height(least: f32, text_at: f32, text_height: f32) -> f32 {
    max(least, text_at + text_height)
}

pub fn answer_height(least: f32, text_at: f32, text_height: f32, below: f32) -> f32 {
    question_height(least, text_at, text_height) + below
}

/// What a key does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Key {
    /// Nothing here: the windows inside get it.
    Other,
    Close,
    Trade,
    Upgrade,
}

/// `[use or quit, sprint]`: which actions the key is for
pub fn key(is_for: [bool; 2], can_close: bool, is_mechanic: bool) -> Key {
    match is_for {
        [true, _] if can_close => Key::Close,
        [false, true] => button(is_mechanic),
        _ => Key::Other,
    }
}

/// What the button in the window does
pub fn button(is_mechanic: bool) -> Key {
    if is_mechanic {
        Key::Upgrade
    } else {
        Key::Trade
    }
}

/// Where the camera looks after `dt` seconds, as yaw and pitch, when the other one is at `center`
pub fn look(eye: Vec3, center: Vec3, radius: f32, now: Vec2, dt: f32) -> Vec2 {
    let to = Vec3::new(center.x, center.y + radius * 0.5, center.z);
    let (h, p) = (to - eye).hp();
    let turn = |now: f32, to: f32| {
        // In the C++ this 0.2 is a double.
        if f64::from(angle::difference(now, to)) > 0.2 {
            angle::inertion_var(now, to, 0.15, 0.2, PI_DIV_6, dt)
        } else {
            now
        }
    };
    Vec2::new(turn(now.x, -h), turn(now.y, -p))
}

/// Where the voice comes from: about the head of someone who stands at `at`
pub fn mouth(at: Vec3) -> Vec3 {
    Vec3::new(at.x, at.y + 1.8, at.z)
}

/// `string_path`
pub const PATH: usize = 520;

/// The file with the voice for a phrase, named like the phrase. A long name is cut so that the ending
/// still fits. There is none for an empty name.
pub fn voice(phrase: &[u8]) -> Option<Text<PATH>> {
    const FOLDER: &[u8] = b"characters_voice\\dialogs\\";
    const ENDING: &[u8] = b".ogg";
    if phrase.is_empty() {
        return None;
    }
    let room = PATH - FOLDER.len() - ENDING.len() - 1;
    let mut path = Text::new();
    path.text(FOLDER).text(&phrase[..phrase.len().min(room)]).text(ENDING);
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_next() {
        let d = |is_open, do_we_speak, phrases, are_all_empty| Dialogue { is_open, do_we_speak, phrases, are_all_empty };
        assert_eq!(next(d(0, 0, 0, 0), false), Next::Topics);
        assert_eq!(next(d(1, 0, 3, 0), false), Next::Nothing);
        assert_eq!(next(d(1, 1, 3, 0), false), Next::Phrases);
        assert_eq!(next(d(1, 1, 3, 1), false), Next::SayAny);
        assert_eq!(next(d(1, 1, 0, 1), false), Next::Again);
        assert_eq!(next(d(1, 0, 3, 0), true), Next::Phrases);
        assert_eq!(next(d(1, 1, 3, 1), true), Next::Again);
        assert_eq!(next(d(0, 0, 0, 0), true), Next::Again);
    }

    #[test]
    fn questions() {
        let text = |place| number(place).map(|(t, key)| (String::from_utf8(t.as_bytes().to_vec()).unwrap(), key));
        assert_eq!(text(0), Some(("1.".into(), 2)));
        assert_eq!(text(9), Some(("0.".into(), 11)));
        assert_eq!(text(10), None);
        assert_eq!(answer_height(15.0, 4.0, 20.0, 3.0), 27.0);
        assert_eq!(answer_height(15.0, 4.0, 2.0, 3.0), 18.0);
    }

    #[test]
    fn keys() {
        assert_eq!(key([true, true], true, true), Key::Close);
        assert_eq!(key([true, true], false, true), Key::Other);
        assert_eq!(key([false, true], false, true), Key::Upgrade);
        assert_eq!(key([false, true], true, false), Key::Trade);
        assert_eq!(key([false, false], true, false), Key::Other);
    }

    #[test]
    fn camera() {
        let look = |yaw| look(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 5.0), 2.0, Vec2::new(yaw, 0.0), 0.1);
        assert_eq!(look(0.19), Vec2::new(0.19, 0.0));
        assert!(look(1.0).x < 1.0);
    }

    #[test]
    fn voices() {
        assert!(voice(b"").is_none());
        assert_eq!(voice(b"hello").unwrap().as_bytes(), b"characters_voice\\dialogs\\hello.ogg");
        let long = voice(&[b'x'; 900]).unwrap();
        assert_eq!(long.as_bytes().len(), PATH - 1);
        assert!(long.as_bytes().ends_with(b"x.ogg"));
    }
}
