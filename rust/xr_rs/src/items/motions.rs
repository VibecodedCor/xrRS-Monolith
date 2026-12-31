//! Which motion and which sound of an item in the hands fits: how it rests while its owner stands, walks or runs, and what a
//! weapon shows when it is raised, lowered, loaded, aimed and shot. A weapon need not have them all. From `CHudItem`,
//! `CWeaponMagazined`, `CWeaponMagazinedWGrenade`, `CWeaponBM16`, `CWeaponRPG7`, `CWeaponAutomaticShotgun` and `CArtefact`;
//! `src/xrGame/xr_rs_hand_calls.h` is the C++ side.

use super::hand_calls::{At, Hand, Item, NOW};
use core::ffi::{c_char, CStr};
use core::ptr;

/// `XrRsHandKind`
pub mod kind {
    pub const THING: u32 = 0;
    /// Stands for a scope that is attached to a weapon: it always rests.
    pub const SCOPE: u32 = 1;
    pub const ARTEFACT: u32 = 2;
    /// One without a magazine
    pub const WEAPON: u32 = 3;
    pub const MAGAZINED: u32 = 4;
    pub const ROCKET: u32 = 5;
    /// Its motions have the number of rounds in their names.
    pub const DOUBLE_BARREL: u32 = 6;
}

/// `CHUDState::EHudStates`, `CWeapon::EWeaponStates`
mod state {
    pub const IDLE: u32 = 0;
    pub const HIDDEN: u32 = 3;
    #[cfg(test)]
    pub const RELOAD: u32 = 7;
    pub const SWITCH: u32 = 9;
}

/// `XrRsHolding`: what an item in the hands is like now
#[repr(C)]
pub struct Holding {
    pub kind: u32,
    pub state: u32,
    pub rounds: i32,
    /// What the player shoots with is the launcher under the barrel
    pub uses_launcher: bool,
    pub has_launcher: bool,
    pub aims: bool,
    pub jammed: bool,
    /// A knife or binoculars, which leave no movement to the layers
    pub steady: bool,
    /// One that rests as ever while its owner has lowered the weapon
    pub device: bool,
    /// There is ammunition for two barrels
    pub has_two: bool,
    pub same_ammo: bool,
    /// When the reload began
    pub was_empty: bool,
    /// Options of the player: layers for aiming, and layers for all movement
    pub sways: bool,
    pub blends: bool,

    /// The rest is about the player.
    pub is_players: bool,
    pub moves: bool,
    pub lowered: bool,
    pub sprints: bool,
    pub crouches: bool,
    pub hurries: bool,

    /// Set when the motion for a jam begins
    pub clears_jam: *mut bool,
    pub scope: Item,
}

const _: () = assert!(size_of::<Holding>() == 48);

impl Holding {
    pub const NOTHING: Holding = Holding {
        kind: kind::THING,
        state: state::HIDDEN,
        rounds: 0,
        uses_launcher: false,
        has_launcher: false,
        aims: false,
        jammed: false,
        steady: false,
        device: false,
        has_two: false,
        same_ammo: false,
        was_empty: false,
        sways: false,
        blends: false,
        is_players: false,
        moves: false,
        lowered: false,
        sprints: false,
        crouches: false,
        hurries: false,
        clears_jam: ptr::null_mut(),
        scope: ptr::null_mut(),
    };

    fn hold(&self) -> Hold {
        if self.uses_launcher { Hold::Launcher } else { Hold::WithLauncher }
    }

    /// `MovingAnimAllowedNow`
    fn shows_steps(&self) -> bool {
        self.kind < kind::WEAPON || self.steady || !(self.aims || self.blends)
    }

    fn step(&self) -> Step {
        match () {
            _ if !self.moves => Step::Stands,
            _ if self.sprints => Step::Sprints,
            _ if self.crouches => Step::Crouches,
            _ => Step::Walks,
        }
    }

    /// `NeedBlendAnm`: whether the item leaves the movement of the hands to the layers
    pub fn needs_layers(&self) -> bool {
        let weapon = self.kind >= kind::WEAPON;
        if weapon && self.steady {
            return false;
        }
        let of_weapon = self.state == state::IDLE && self.lowered || self.aims && self.sways || self.blends;
        weapon && of_weapon || self.state != state::IDLE && self.state != state::HIDDEN
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Stands,
    Sprints,
    Walks,
    Crouches,
}

/// `XrRsHandAct`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Idle,
    Bore,
    Show,
    Hide,
    Reload,
    Shoot,
    /// To the launcher under the barrel or back
    Switch,
    AimBegins,
    AimEnds,
    /// Loads one cartridge after the other
    Opens,
    AddsShell,
    Closes,
}

impl Act {
    pub fn from(n: u32) -> Option<Act> {
        use Act::*;
        [Idle, Bore, Show, Hide, Reload, Shoot, Switch, AimBegins, AimEnds, Opens, AddsShell, Closes].get(n as usize).copied()
    }
}

// ---- the motions of a weapon with a magazine ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Show,
    Hide,
    Reload,
    Unjam,
    Idle,
    Aim,
    Move,
    Sprint,
    Crouch,
    Shoot,
    AimedShoot,
    Bore,
    SwitchMode,
    SwitchLauncher,
    Close,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hold {
    Plain,
    WithLauncher,
    Launcher,
}

const HOLDS: usize = 3;
const NONE: &CStr = c"";
/// Each has a second name, for the last round or for a weapon without any.
const NAMES: [[[&CStr; 2]; HOLDS]; 15] = [
    [[c"anm_show", c"anm_show_empty"], [c"anm_show_w_gl", c"anm_show_empty_w_gl"], [c"anm_show_g", c"anm_show_empty_g"]],
    [[c"anm_hide", c"anm_hide_empty"], [c"anm_hide_w_gl", c"anm_hide_empty_w_gl"], [c"anm_hide_g", c"anm_hide_empty_g"]],
    [[c"anm_reload", c"anm_reload_empty"], [c"anm_reload_w_gl", c"anm_reload_empty_w_gl"], [c"anm_reload_g", NONE]],
    [[c"anm_reload_misfire", NONE], [c"anm_reload_misfire_w_gl", NONE], [NONE, NONE]],
    [[c"anm_idle", c"anm_idle_empty"], [c"anm_idle_w_gl", c"anm_idle_empty_w_gl"], [c"anm_idle_g", c"anm_idle_empty_g"]],
    [
        [c"anm_idle_aim", c"anm_idle_aim_empty"],
        [c"anm_idle_w_gl_aim", c"anm_idle_empty_w_gl_aim"],
        [c"anm_idle_g_aim", c"anm_idle_empty_g_aim"],
    ],
    [
        [c"anm_idle_moving", c"anm_idle_moving_empty"],
        [c"anm_idle_moving_w_gl", c"anm_idle_moving_empty_w_gl"],
        [c"anm_idle_moving_g", c"anm_idle_moving_empty_g"],
    ],
    [
        [c"anm_idle_sprint", c"anm_idle_sprint_empty"],
        [c"anm_idle_sprint_w_gl", c"anm_idle_sprint_empty_w_gl"],
        [c"anm_idle_sprint_g", c"anm_idle_sprint_empty_g"],
    ],
    [
        [c"anm_idle_moving_crouch", c"anm_idle_moving_crouch_empty"],
        [c"anm_idle_moving_crouch_w_gl", c"anm_idle_moving_crouch_empty_w_gl"],
        [c"anm_idle_moving_crouch_g", c"anm_idle_moving_crouch_empty_g"],
    ],
    [[c"anm_shots", c"anm_shot_l"], [c"anm_shots_w_gl", c"anm_shot_w_gl_l"], [c"anm_shots_g", c"anm_shot_g_l"]],
    [
        [c"anm_shots_aim", c"anm_shots_aim_l"],
        [c"anm_shots_w_gl_aim", c"anm_shot_w_gl_l_aim"],
        [c"anm_shots_g_aim", c"anm_shot_g_l_aim"],
    ],
    [[c"anm_bore", c"anm_bore_empty"], [c"anm_bore_w_gl", c"anm_bore_empty_w_gl"], [c"anm_bore_g", c"anm_bore_empty_g"]],
    [
        [c"anm_switch_mode", c"anm_switch_mode_empty"],
        [c"anm_switch_mode_w_gl", c"anm_switch_mode_w_gl_empty"],
        [NONE, NONE],
    ],
    [[NONE, NONE], [c"anm_switch", c"anm_switch_empty"], [c"anm_switch_g", c"anm_switch_g_empty"]],
    [[c"anm_close", c"anm_close_empty"], [NONE, NONE], [NONE, NONE]],
];

fn name(number: usize) -> &'static CStr {
    NAMES[number / 2 / HOLDS][number / 2 % HOLDS][number % 2]
}

/// How the weapon is when it needs a motion
struct Gun {
    rounds: i32,
    hold: Hold,
    aims: bool,
    jammed: bool,
    hurries: bool,
    /// For [`Kind::Idle`] with a launcher
    step: Step,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Motion {
    /// Its place in [`NAMES`]
    number: usize,
    speed: f32,
}

const CAREFUL: f32 = 0.75;
const CROUCHED: f32 = 0.7;

/// Picks a motion that the weapon has. `None`: it has none of its own for this, or what every item has will do.
fn motion(kind: Kind, gun: &Gun, has: impl Fn(usize) -> bool) -> Option<Motion> {
    use Kind::*;
    let number = |kind: Kind, last: bool| (kind as usize * HOLDS + gun.hold as usize) * 2 + last as usize;
    let play = |kind, last, speed| Motion { number: number(kind, last), speed };
    let empty = gun.rounds == 0;
    // The one for a weapon without rounds
    let special = |kind, speed| (empty && has(number(kind, true))).then(|| play(kind, true, speed));
    let either = |kind, speed| Some(special(kind, speed).unwrap_or_else(|| play(kind, false, speed)));
    let normal = |kind| has(number(kind, false)).then(|| play(kind, false, 1.0));
    match kind {
        Show | Hide | Aim | Close => either(kind, 1.0),
        // With a launcher a jam counts even in an empty weapon.
        Reload if gun.jammed && (gun.hold != Hold::Plain || !empty) => normal(Unjam).or(Some(play(Reload, false, 1.0))),
        Reload => either(Reload, 1.0),
        Move => special(Move, if gun.hurries { 1.0 } else { CAREFUL }),
        Sprint => special(Sprint, 1.0),
        Crouch => special(Crouch, 1.0).or_else(|| special(Move, CROUCHED)),
        Idle if gun.hold == Hold::Plain => either(Idle, 1.0),
        Idle if gun.aims => either(Aim, 1.0),
        Idle => match gun.step {
            Step::Stands => either(Idle, 1.0),
            Step::Sprints => either(Sprint, 1.0),
            Step::Walks => either(Move, 1.0),
            Step::Crouches => special(Crouch, 1.0).or_else(|| either(Move, CROUCHED)),
        },
        Shoot => {
            let last = gun.rounds <= 1 && has(number(Shoot, true));
            let aimed = gun.aims && has(number(AimedShoot, last));
            Some(play(if aimed { AimedShoot } else { Shoot }, last, 1.0))
        }
        Bore => special(Bore, 1.0).or_else(|| if gun.hold == Hold::Plain { None } else { normal(Bore) }),
        SwitchMode => normal(SwitchMode).map(|m| special(SwitchMode, 1.0).unwrap_or(m)),
        SwitchLauncher => special(SwitchLauncher, 1.0).or_else(|| normal(SwitchLauncher)),
        Unjam | AimedShoot => None, // others lead to these
    }
}

/// How the end of what came before is mixed in
#[derive(Clone, Copy, PartialEq)]
enum Mix {
    All,
    /// Not in the item's own model
    Hands,
    Nothing,
}

struct Player {
    hand: Hand,
    now: Holding,
}

impl Player {
    fn of(hand: Hand) -> Player {
        let mut now = Holding::NOTHING;
        hand.look(&mut now);
        Player { hand, now }
    }

    fn play(&self, motion: &CStr, mix: Mix, speed: f32) {
        self.hand.play_so(motion, NOW, speed, mix != Mix::Nothing, mix != Mix::All);
    }

    fn try_play(&self, motion: &CStr) -> bool {
        let there = self.hand.has_motion(motion);
        if there {
            self.play(motion, Mix::All, 1.0);
        }
        there
    }

    fn gun(&self, hold: Hold) -> Gun {
        let now = &self.now;
        Gun { rounds: now.rounds, hold, aims: now.aims, jammed: now.jammed, hurries: now.hurries, step: Step::Stands }
    }

    /// `PlayFitting`: whether there is one
    fn fitting(&self, kind: Kind, gun: &Gun, mix: Mix) -> bool {
        self.fitting_in(kind, gun, mix, NOW)
    }

    fn fitting_in(&self, kind: Kind, gun: &Gun, mix: Mix, state: u32) -> bool {
        let Some(m) = motion(kind, gun, |number| self.hand.has_motion(name(number))) else { return false };
        self.hand.play_so(name(m.number), state, m.speed, mix != Mix::Nothing, mix != Mix::All);
        if m.number / 2 / HOLDS == Kind::Unjam as usize && !self.now.clears_jam.is_null() {
            // SAFETY: a flag of the weapon, which is still there
            unsafe { *self.now.clears_jam = true };
        }
        true
    }

    fn plain(&self, kind: Kind, mix: Mix) -> bool {
        self.fitting(kind, &self.gun(Hold::Plain), mix)
    }

    // ---- at rest ----

    fn idles(&self) {
        let now = &self.now;
        match now.kind {
            kind::ARTEFACT => self.hand.play_so(c"anm_idle", state::IDLE, 1.0, true, false),
            kind::SCOPE => self.play(c"anm_idle", Mix::All, 1.0),
            kind::DOUBLE_BARREL => self.idles_double(),
            kind::MAGAZINED | kind::ROCKET if now.has_launcher => {
                if now.state != state::SWITCH {
                    let shows = !now.aims && !now.blends && now.is_players && !now.lowered;
                    let gun = Gun { step: if shows { now.step() } else { Step::Stands }, ..self.gun(now.hold()) };
                    self.fitting(Kind::Idle, &gun, Mix::All);
                }
            }
            kind::MAGAZINED | kind::ROCKET => {
                if now.state != state::IDLE {
                    return;
                }
                if now.scope.is_null() {
                    return self.idles_magazined();
                }
                play(Hand::new(now.scope), Act::Idle);
                Player::of(self.hand).idles_magazined(); // a script may have heard of the scope's motion
            }
            _ => {
                if !self.walks() {
                    self.play(c"anm_idle", Mix::All, 1.0);
                }
            }
        }
    }

    fn idles_magazined(&self) {
        if self.now.aims {
            self.plain(Kind::Aim, Mix::All);
        } else if !self.walks() {
            self.plain(Kind::Idle, Mix::All);
        }
    }

    /// `TryPlayAnimIdle`: whether the owner's steps are shown
    fn walks(&self) -> bool {
        let now = &self.now;
        let shows = now.shows_steps() && now.is_players && (!now.lowered || now.device);
        let magazined = now.kind >= kind::MAGAZINED;
        match now.step() {
            _ if !shows => return false,
            Step::Stands => return false,
            Step::Sprints => {
                if !(magazined && self.plain(Kind::Sprint, Mix::All)) {
                    self.play(c"anm_idle_sprint", Mix::All, 1.0);
                }
            }
            Step::Walks => {
                if !(magazined && self.plain(Kind::Move, Mix::All)) {
                    self.play(c"anm_idle_moving", Mix::All, if now.hurries { 1.0 } else { CAREFUL });
                }
            }
            Step::Crouches => {
                let shown = magazined && self.plain(Kind::Crouch, Mix::All) || self.try_play(c"anm_idle_moving_crouch");
                // An empty weapon goes on with what it showed.
                if !shown && !(magazined && now.rounds == 0) {
                    self.play(c"anm_idle_moving", Mix::All, CROUCHED);
                }
            }
        }
        true
    }

    fn bores(&self) -> bool {
        let now = &self.now;
        match now.kind {
            kind::DOUBLE_BARREL => self.numbered(c"anm_bore_").is_some_and(|name| self.try_play(&name)),
            kind::MAGAZINED | kind::ROCKET if now.has_launcher => self.fitting(Kind::Bore, &self.gun(now.hold()), Mix::All),
            kind::MAGAZINED | kind::ROCKET if self.plain(Kind::Bore, Mix::All) => true,
            _ => self.try_play(c"anm_bore"),
        }
    }

    // ---- at work ----

    fn works(&self, act: Act) -> bool {
        let now = &self.now;
        let launcher = now.has_launcher;
        let hold = if launcher { now.hold() } else { Hold::Plain };
        match act {
            Act::Idle => {
                self.idles();
                true
            }
            Act::Bore => self.bores(),
            _ if now.kind == kind::DOUBLE_BARREL && matches!(act, Act::Show | Act::Hide | Act::Reload | Act::Shoot) => {
                self.works_double(act);
                true
            }
            Act::Show => self.fitting(Kind::Show, &self.gun(hold), Mix::Nothing),
            Act::Hide => self.fitting(Kind::Hide, &self.gun(hold), Mix::All),
            Act::Reload if now.kind == kind::ROCKET => {
                self.play(c"anm_reload", Mix::Hands, 1.0);
                true
            }
            Act::Reload => self.fitting(Kind::Reload, &self.gun(if launcher { Hold::WithLauncher } else { hold }), Mix::All),
            Act::Shoot => {
                let hold = if now.uses_launcher { Hold::Launcher } else { hold };
                self.fitting(Kind::Shoot, &self.gun(hold), Mix::Hands)
            }
            Act::Switch => self.fitting_in(Kind::SwitchLauncher, &self.gun(now.hold()), Mix::All, state::SWITCH),
            Act::AimBegins | Act::AimEnds => {
                let (usual, empty) = aiming(act == Act::AimEnds, hold);
                self.play(if now.rounds == 0 && self.hand.has_motion(empty) { empty } else { usual }, Mix::All, 1.0);
                true
            }
            Act::Opens => {
                self.play(c"anm_open", Mix::Hands, 1.0);
                true
            }
            Act::AddsShell => {
                self.hand.play_so(c"anm_add_cartridge", NOW, 1.0, false, false);
                true
            }
            Act::Closes => {
                let gun = Gun { rounds: !now.was_empty as i32, ..self.gun(Hold::Plain) };
                let Some(m) = motion(Kind::Close, &gun, |number| self.hand.has_motion(name(number))) else { return false };
                self.hand.play_so(name(m.number), NOW, m.speed, false, false);
                true
            }
        }
    }

    // ---- a double-barrelled gun ----

    /// The motion with this beginning for the rounds in the barrels
    fn numbered(&self, begins: &CStr) -> Option<Name> {
        let least = (begins == c"anm_shot_") as i32;
        (least..=2).contains(&self.now.rounds).then(|| Name::new(begins, self.now.rounds as u8))
    }

    fn play_numbered(&self, begins: &CStr, mix: Mix, speed: f32) {
        if let Some(name) = self.numbered(begins) {
            self.play(&name, mix, speed);
        }
    }

    fn works_double(&self, act: Act) {
        match act {
            Act::Show => self.play_numbered(c"anm_show_", Mix::Hands, 1.0),
            Act::Hide => self.play_numbered(c"anm_hide_", Mix::All, 1.0),
            Act::Shoot => self.play_numbered(c"anm_shot_", Mix::Hands, 1.0),
            _ => {
                let one = (self.now.rounds == 1 || !self.now.has_two) && self.now.same_ammo;
                self.play(if one { c"anm_reload_1" } else { c"anm_reload_2" }, Mix::All, 1.0);
            }
        }
    }

    fn idles_double(&self) {
        let now = &self.now;
        let step = if !now.lowered && now.shows_steps() { now.step() } else { Step::Stands };
        match step {
            _ if !now.is_players => {}
            _ if now.aims => self.play_numbered(c"anm_idle_aim_", Mix::All, 1.0),
            Step::Stands => self.play_numbered(c"anm_idle_", Mix::All, 1.0),
            Step::Sprints => self.play_numbered(c"anm_idle_sprint_", Mix::All, 1.0),
            Step::Walks => self.play_numbered(c"anm_idle_moving_", Mix::All, if now.hurries { 1.0 } else { CAREFUL }),
            Step::Crouches => {
                if self.numbered(c"anm_idle_moving_crouch_").is_some_and(|name| !self.try_play(&name)) {
                    self.play_numbered(c"anm_idle_moving_", Mix::All, CROUCHED);
                }
            }
        }
    }
}

/// The motion for the start or the end of aiming, and that of an empty weapon
fn aiming(ends: bool, hold: Hold) -> (&'static CStr, &'static CStr) {
    match (hold, ends) {
        (Hold::Plain, false) => (c"anm_idle_aim_start", c"anm_idle_aim_start_empty"),
        (Hold::Plain, true) => (c"anm_idle_aim_end", c"anm_idle_aim_end_empty"),
        (Hold::Launcher, false) => (c"anm_idle_aim_start_g", c"anm_idle_aim_start_g_empty"),
        (Hold::Launcher, true) => (c"anm_idle_aim_end_g", c"anm_idle_aim_end_g_empty"),
        (Hold::WithLauncher, false) => (c"anm_idle_aim_start_w_gl", c"anm_idle_aim_start_w_gl_empty"),
        (Hold::WithLauncher, true) => (c"anm_idle_aim_end_w_gl", c"anm_idle_aim_end_w_gl_empty"),
    }
}

/// A name that ends with a digit. It keeps nothing that a script which throws would leave behind.
struct Name([u8; 32]);

impl Name {
    fn new(begins: &CStr, digit: u8) -> Name {
        let mut name = [0; 32];
        let begins = begins.to_bytes();
        name[..begins.len()].copy_from_slice(begins);
        name[begins.len()] = b'0' + digit;
        Name(name)
    }
}

impl core::ops::Deref for Name {
    type Target = CStr;

    fn deref(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.0).unwrap_or(NONE)
    }
}

/// Shows it; whether there was something to show
pub fn play(hand: Hand, act: Act) -> bool {
    Player::of(hand).works(act)
}

/// The motion for another fire mode: a number for [`play_mode`], 0 for none
pub fn find_mode(hand: Hand, launcher: bool) -> u32 {
    let player = Player::of(hand);
    let gun = player.gun(if launcher { Hold::WithLauncher } else { Hold::Plain });
    motion(Kind::SwitchMode, &gun, |number| hand.has_motion(name(number))).map_or(0, |m| m.number as u32 + 1)
}

/// `eSwitchMode`
const SWITCH_MODE: u32 = 10;

pub fn play_mode(hand: Hand, number: u32) {
    if (1..=NAMES.len() as u32 * HOLDS as u32 * 2).contains(&number) {
        hand.play_so(name(number as usize - 1), SWITCH_MODE, 1.0, true, false);
    }
}

// ---- sounds ----

/// What a weapon is heard to do
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Noise {
    Click,
    Reload,
    Show,
    Hide,
    Close,
}

/// The first of these that the weapon has, or the one that every weapon has. `special`: a weapon that was empty.
fn sound(noise: Noise, actor: bool, jammed: bool, special: bool, has: impl Fn(&CStr) -> bool) -> &'static CStr {
    let first =
        |wanted: &[(bool, &'static CStr)], usual| wanted.iter().find(|&&(fits, name)| fits && has(name)).map_or(usual, |w| w.1);
    match noise {
        Noise::Click => first(
            &[(actor && jammed, c"sndClickMisfireActor"), (jammed, c"sndClickMisfire"), (actor && !jammed, c"sndEmptyClickActor")],
            c"sndEmptyClick",
        ),
        Noise::Reload => {
            let jam = jammed && !special;
            let empty = special;
            first(
                &[
                    (actor && jam, c"sndReloadMisfireActor"),
                    (actor && empty, c"sndReloadEmptyActor"),
                    (actor, c"sndReloadActor"),
                    (jam, c"sndReloadMisfire"),
                    (empty, c"sndReloadEmpty"),
                ],
                c"sndReload",
            )
        }
        Noise::Show => first(&[(actor, c"sndShowActor")], c"sndShow"),
        Noise::Hide => first(&[(actor, c"sndHideActor")], c"sndHide"),
        Noise::Close => first(&[(special, c"sndCloseEmpty")], c"sndClose"),
    }
}

/// `PlayFittingSound`, from the barrel
pub fn sounds(hand: Hand, noise: Noise) {
    let now = Player::of(hand).now;
    let actor = now.is_players;
    let double = now.kind == kind::DOUBLE_BARREL && noise == Noise::Reload;
    let name = match noise {
        _ if double => if now.rounds == 1 { c"sndReload1" } else { c"sndReload" },
        Noise::Close => sound(noise, actor, false, now.was_empty, |s| hand.has_sound(s)),
        _ => sound(noise, actor, now.jammed, noise == Noise::Reload && now.rounds == 0, |s| hand.has_sound(s)),
    };
    hand.sound(name, At::Barrel);
}

/// What is added to the name of the sound of a shot, the first one that there is
fn shot_endings(actor: bool, jammed: bool, first: bool) -> impl Iterator<Item = &'static CStr> {
    let endings = [(actor && jammed, c"MisfireActor"), (actor && first, c"ActorFirst"), (actor, c"Actor"), (jammed, c"Misfire")];
    endings.into_iter().filter(|&(fits, _)| fits).map(|(_, ending)| ending)
}

/// `PlaySoundShot`. `usual` is what it sounds like now, with a silencer or without.
///
/// # Safety
/// `usual` is a text.
pub unsafe fn sounds_shot(hand: Hand, usual: *const c_char, first: bool, last_has_own: bool) {
    let now = Player::of(hand).now;
    if last_has_own && now.rounds <= 1 && hand.has_motion(c"anm_shot_l") && hand.has_sound(c"sndShootL") {
        return hand.sound(c"sndShootL", At::Barrel);
    }
    let usual = unsafe { CStr::from_ptr(usual) };
    for ending in shot_endings(now.is_players, now.jammed, first) {
        let mut name = [0; 128];
        let text = usual.to_bytes().iter().chain(ending.to_bytes());
        for (to, from) in name[..127].iter_mut().zip(text) {
            *to = *from;
        }
        let name = CStr::from_bytes_until_nul(&name).unwrap_or(NONE);
        if hand.has_sound(name) {
            return hand.sound(name, At::Barrel);
        }
    }
    hand.sound(usual, At::Barrel);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gun(rounds: i32, hold: Hold) -> Gun {
        Gun { rounds, hold, aims: false, jammed: false, hurries: false, step: Step::Stands }
    }

    #[test]
    fn fits() {
        let named = |kind, gun: &Gun, has: bool| motion(kind, gun, |_| has).map(|m| (name(m.number), m.speed));
        assert_eq!(named(Kind::Show, &gun(0, Hold::Plain), true), Some((c"anm_show_empty", 1.0)));
        assert_eq!(named(Kind::Show, &gun(0, Hold::Plain), false), Some((c"anm_show", 1.0)));
        assert_eq!(named(Kind::Move, &gun(3, Hold::Plain), true), None);
        assert_eq!(named(Kind::Move, &gun(0, Hold::Plain), true), Some((c"anm_idle_moving_empty", 0.75)));
        let jammed = |rounds, hold| Gun { jammed: true, ..gun(rounds, hold) };
        assert_eq!(named(Kind::Reload, &jammed(0, Hold::WithLauncher), true), Some((c"anm_reload_misfire_w_gl", 1.0)));
        assert_eq!(named(Kind::Reload, &jammed(0, Hold::Plain), true), Some((c"anm_reload_empty", 1.0)));
        let aims = Gun { aims: true, ..gun(1, Hold::Launcher) };
        assert_eq!(named(Kind::Shoot, &aims, true), Some((c"anm_shot_g_l_aim", 1.0)));
        assert_eq!(named(Kind::Shoot, &aims, false), Some((c"anm_shots_g", 1.0)));
    }

    #[test]
    fn sounds() {
        assert_eq!(sound(Noise::Reload, true, true, false, |s| s == c"sndReloadMisfire"), c"sndReloadMisfire");
        assert_eq!(sound(Noise::Reload, true, true, false, |_| true), c"sndReloadMisfireActor");
        assert_eq!(sound(Noise::Click, true, true, false, |_| false), c"sndEmptyClick");
        assert_eq!(shot_endings(true, true, true).count(), 4);
    }

    #[test]
    fn layers() {
        let weapon = Holding { kind: kind::WEAPON, state: state::IDLE, ..Holding::NOTHING };
        assert!(!weapon.needs_layers());
        assert!(Holding { blends: true, ..weapon }.needs_layers());
        assert!(!Holding { blends: true, steady: true, state: state::RELOAD, ..weapon }.needs_layers());
        assert!(Holding { state: state::RELOAD, ..weapon }.needs_layers());
        assert_eq!(&*Name::new(c"anm_shot_", 2), c"anm_shot_2");
    }
}
