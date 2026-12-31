//! What the dialogs, the main menu and the windows over the game ask of the game.

use super::game_windows::Journey;
use super::open_dialogs::Input;
use super::player_menu::Person;
use crate::creatures;
use crate::engine_device::{data, reshade};
use crate::graphics::showing;
use crate::items::gun::Arm;
use crate::items::missile::{self, Missile};
use crate::items::owner::Owner;
use crate::level_picture::timed;
use crate::math::{Vec2, Vec3};
use crate::npc_memory::mind::Mind;
use crate::object::{self, Object};
use crate::player::Player;
use crate::player_input::{self, action};
use crate::scripts::listeners::Event;
use crate::scripts::owners::Carrier;
use crate::{persistent, the_level, things};
use core::ffi::CStr;
use core::ptr::null_mut;

// ---- the engine ----

/// A game for one player runs. Before the first one it does not.
pub(super) fn is_single() -> bool {
    persistent::kind() == persistent::SINGLE
}
pub(super) unsafe fn prepare_world() {
    static NAME: [u16; 13] = {
        let (text, mut wide, mut i) = (b"ui_main_menu\0", [0; 13], 0);
        while i < wide.len() {
            wide[i] = text[i] as u16;
            i += 1;
        }
        wide
    };
    timed(&NAME, || {
        if the_level::is_there() {
            showing::look_around();
        }
        draw_effects();
    });
}
/// Those of ReShade
pub(super) unsafe fn draw_effects() {
    if reshade::is_there() {
        reshade::draw();
    }
}
/// Whether files were opened since the last question
pub(super) fn opened_files() -> bool {
    #[cfg(windows)]
    return crate::engine_core::files::were_opened();
    #[cfg(not(windows))]
    false
}

// ---- the player ----

/// The one through whose eyes the game is seen
unsafe fn seen_through() -> Option<Player> {
    things::viewer().and_then(Player::of)
}
/// Lets go of the trigger and the sights, and `stops` walking first
pub(super) unsafe fn release_player(stops: bool) {
    let Some(player) = seen_through() else { return };
    if stops {
        player.stops_moving();
    }
    player.gets_input(player_input::Input::Release, action::ZOOM as i32, 0);
    player.gets_input(player_input::Input::Release, action::FIRE as i32, 0);
}
/// Returns whether somebody is played. `a` is an action, or how far the mouse moved with `b`.
pub(super) unsafe fn player_input(what: Input, a: i32, b: i32) -> bool {
    let somebody = things::owner();
    if let Some(player) = somebody.and_then(Player::of) {
        use player_input::Input as To;
        let what = match what {
            Input::Press => To::Press,
            Input::Release => To::Release,
            Input::Hold => To::Hold,
            Input::MouseMove => To::Move,
        };
        player.gets_input(what, a, b);
    }
    somebody.is_some()
}
/// What they hold and wear draws on the screen, if they see with their own eyes.
pub(super) unsafe fn draw_things() {
    const KNIFE_SLOT: u16 = 1;
    let Some(player) = things::owner().and_then(Player::of).filter(|player| player.looks_out() && player.is_alive()) else { return };
    for slot in KNIFE_SLOT..=player.bag().last_slot() {
        let thing = player.bag().in_slot(slot);
        if !thing.is_there() {
            continue;
        }
        if let Some(gun) = Arm::of(thing.object()) {
            if gun.draws_picture() {
                gun.draw_picture();
            }
        } else if let Some(it) = thing.object().whole::<Missile>() {
            if missile::shows_force(it) {
                missile::draws_force(it);
            }
        }
    }
}
pub(super) unsafe fn step_back(journey: &Journey) {
    if let Some(player) = Player::current() {
        player.is_put(journey.back_at, journey.back_angles);
    }
}
/// Where the player's eyes are, and yaw and pitch. None: the player looks around freely.
pub(super) unsafe fn player_view() -> Option<(Vec3, Vec2)> {
    let player = Player::current()?;
    let camera = player.camera().numbers();
    (!player.looks_freely()).then_some((camera.at, Vec2::new(camera.yaw, camera.pitch)))
}
pub(super) unsafe fn turn_player(look: Vec2) {
    if let Some(player) = Player::current() {
        let camera = player.camera().numbers();
        (camera.yaw, camera.pitch) = (look.x, look.y);
    }
}
/// How well they are seen, 0 to 1
pub(super) unsafe fn player_seen() -> f32 {
    seen_through().map_or(0.0, |player| crate::math::scalar::clamp(player.update().visible((*data()).time.delta), 0.0, 1.0))
}

/// What the player knows of others
pub(super) unsafe fn mind<'a>(player: Object) -> &'a Mind {
    &*Player::of(player).expect("the player").mind()
}

// ---- talks and trade ----

/// With whom somebody talks
pub(super) unsafe fn talk_partner(who: Object) -> Option<Object> {
    Owner::partner(Owner::of(who)?)
}
/// Scripts hear what a trader takes and gives.
pub(super) unsafe fn tell_trade(who: Object, takes: u32, gives: u32) {
    who.tell(Event::Trade, (f64::from(takes), f64::from(gives)));
}
/// And that the player has sold or bought a thing, for how much
pub(super) unsafe fn tell_sale(who: Object, thing: Object, sold: bool, price: u32) {
    who.tell(Event::TradeThing, (thing.for_scripts(), sold, f64::from(price)));
}

/// `Level().CurrentEntity()`, if that is the player
pub(super) unsafe fn played() -> Option<Object> {
    crate::things::owner().filter(|who| who.is(object::Kind::Actor))
}
/// The player lives and can use the bag.
pub(super) unsafe fn may_open() -> bool {
    played().is_some_and(|who| creatures::health(who) > 0.0 && !Player::of(who).is_some_and(|who| who.update().no_bag))
}
/// Whether the player of this level, if there is one, is dead
pub(super) unsafe fn is_player_dead() -> bool {
    creatures::player().is_some_and(|who| creatures::health(who) <= 0.0)
}
/// `CInventoryOwner` of the one through whose eyes the game is seen, or null
pub(super) unsafe fn viewer() -> Person {
    things::viewer().and_then(|who| Carrier::of(who)).map_or(null_mut(), |who| who.address())
}

/// The player learns this, as from scripts, if it is the player who is played.
pub(super) unsafe fn tell_player(info: &CStr) {
    let player = crate::things::owner().filter(|who| who.is(object::Kind::Actor));
    if let Some(player) = player.and_then(|who| Carrier::of(who)) {
        player.tell_info(info, true);
    }
}
