//! What the player holds: how the hands sway (`UpdateHudAdditional`, `apply_hud_sway`), the PDA
//! (`CPda`), and devices such as detectors and flashlights (`CCustomDevice`).

use crate::items::held::Measures;
use crate::player_hud::SwayParams;
use crate::math::{scalar, Matrix, Vec3, Vec4, EPS, PI};

/// Stays in the state it is in.
pub const NONE: u32 = u32::MAX;

// ---- sway ----------------------------------------------------------------------------------

/// The hands lean when the player walks sideways or turns, and stay behind in a turn.
///
/// Values in pairs: at the hip, and while aiming. `zoom` is how far it is from one to the other.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sway {
    /// Seconds, smoothed
    pub time: f32,
    /// How fast the camera turns.
    pub yaw: f32,
    pub pitch: f32,
    /// 1 if the player walks to the left, 2 to the right.
    pub walks: u32,
    /// The head does not look around on its own.
    pub leans: u32,
    /// Never aims: the second values do not count.
    pub hip_only: u32,
    pub zoomed: u32,
    pub zoom: f32,
    pub lean_place: [Vec3; 2],
    /// Degrees
    pub lean_turn: [Vec3; 2],
    pub has_lean: [u32; 2],
    pub lean_time: [f32; 2],
    pub turn_limit: [f32; 2],
    pub turn_least: [f32; 2],
    pub lag_least: [f32; 2],
    pub lag_speed: [f32; 2],
    pub lag_return: [f32; 2],
    /// How far at most: left, right, up, down.
    pub lag_limit: [Vec4; 2],
    /// Lean by turning. Also an answer, as is what follows.
    pub turning: f32,
    /// Lean by walking
    pub walking: f32,
    /// Lag to the side
    pub side: f32,
    /// Lag up and down
    pub up: f32,
    pub hand: Matrix,
}

/// Goes back to 0 by `step`, but not across it.
pub(crate) fn settle(value: f32, step: f32, limit: f32) -> f32 {
    if value < 0.0 {
        scalar::clamp(value + step, -limit, 0.0)
    } else {
        scalar::clamp(value - step, 0.0, limit)
    }
}

/// `mulB_43` with a turn about x, y and z in this order, and a shift.
fn shift(hand: &Matrix, place: Vec3, turn: Vec3) -> Matrix {
    let turned = Matrix::rotate_y(turn.y).mul_43(&Matrix::rotate_x(turn.x));
    let mut turned = Matrix::rotate_z(turn.z).mul_43(&turned);
    turned.c = place;
    hand.mul_43(&turned)
}

impl Sway {
    fn at(&self, pair: [f32; 2]) -> f32 {
        if self.hip_only != 0 {
            pair[0]
        } else {
            scalar::lerp(pair[0], pair[1], self.zoom)
        }
    }

    /// `eased`: slower as it comes to an end
    fn lean(&mut self, eased: bool) {
        let zoomed = self.zoomed != 0 && self.hip_only == 0;
        let mut time = self.lean_time[zoomed as usize];
        if time <= EPS {
            time = 0.01;
        }
        let step = self.time / time;

        let least = self.at(self.turn_least);
        let limit = self.at(self.turn_limit);
        if self.yaw.abs() > (if self.turning == 0.0 { least } else { 0.0 }) {
            self.turning = scalar::clamp(self.turning - self.yaw * self.time * 0.75, -limit, limit);
        } else {
            self.turning = settle(self.turning, step * if zoomed { 1.0 } else { 1.5 }, limit);
        }

        // Three times as fast as long as it leans to the other side
        self.walking = match self.walks {
            1 => self.walking - if self.walking > 0.0 { step * 3.0 } else { step },
            2 => self.walking + if self.walking < 0.0 { step * 3.0 } else { step },
            _ if eased => settle(self.walking, step * (0.1 + 2.0 * self.walking.abs()), 1.0),
            _ => settle(self.walking, step, 1.0),
        };
        self.walking = scalar::clamp(self.walking, -1.0, 1.0);

        let mut lean = self.walking;
        if self.leans != 0 {
            lean += self.turning;
        }
        lean = scalar::clamp(lean, -1.0, 1.0);

        for i in 0..if self.hip_only != 0 { 1 } else { 2 } {
            if self.has_lean[i] == 0 {
                continue;
            }
            let mut place = self.lean_place[i].mul(lean);
            let mut turn = self.lean_turn[i].mul(-PI / 180.0).mul(lean);
            if self.hip_only == 0 {
                let part = if i == 0 { 1.0 - self.zoom } else { self.zoom };
                (place, turn) = (place.mul(part), turn.mul(part));
            }
            self.hand = shift(&self.hand, place, turn);
        }
    }

    /// `roll` of the item, which does not turn the way it lags
    fn lag(&mut self, eased: bool, roll: Option<f32>) {
        let speed = self.at(self.lag_speed);
        let back = self.at(self.lag_return);
        let least = self.at(self.lag_least);
        let limits = self.lag_limit;
        let [left, right, up, down] =
            [|v: Vec4| v.x, |v: Vec4| v.y, |v: Vec4| v.z, |v: Vec4| v.w].map(|of| self.at(limits.map(of)));

        let is_there = self.side != 0.0 || self.up != 0.0;
        let time = self.time;
        let follow = |value: f32, turn: f32| {
            let mut value = value;
            if turn.abs() > least || is_there {
                let other_way = turn > 0.0 && value > 0.0 || turn < 0.0 && value < 0.0;
                value -= turn * time * if other_way { speed * 2.0 } else { speed };
            }
            value = scalar::clamp(value, -1.0, 1.0);
            value *= scalar::clamp(1.0 - time * back, 0.0, 1.0);
            if turn == 0.0 {
                let back = back * 0.075;
                value = settle(value, if eased { (0.3 + value.abs()) * time * back } else { time * back }, 1.0);
            }
            value
        };
        self.side = follow(self.side, self.yaw);
        self.up = follow(self.up, self.pitch);

        let side_limit = if self.side < 0.0 { left } else { right };
        let up_limit = if self.up < 0.0 { up } else { down };
        let place = Vec3::new(side_limit * -1.0 * self.side, up_limit * self.up, 0.0);
        let place = roll.map_or(place, |roll| Matrix::rotate_z(-roll).transform_dir(place));
        self.hand = self.hand.mul_43(&Matrix::translate(place));
    }

    pub fn decide(&mut self) {
        self.lean(false);
        self.lag(false, None);
    }

    pub(crate) fn decide_for_gun(&mut self, eased: bool, roll: f32) {
        self.lean(eased);
        self.lag(eased, Some(roll));
    }

    /// How a hand sways that a script holds. It never aims. The rest is that of a player who stands.
    pub(crate) fn of_hand(p: &SwayParams) -> Sway {
        Sway {
            time: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            walks: 0,
            leans: 0,
            hip_only: 1,
            zoomed: 0,
            zoom: 0.0,
            lean_place: [p.lean_at, Vec3::ZERO],
            lean_turn: [p.lean_turn, Vec3::ZERO],
            has_lean: [(p.leans > 0.0) as u32, 0],
            lean_time: [p.lean_time, 0.0],
            turn_limit: [p.camera_limit, 0.0],
            turn_least: [p.camera_least, 0.0],
            lag_least: [p.least, 0.0],
            lag_speed: [p.speed, 0.0],
            lag_return: [p.return_speed, 0.0],
            lag_limit: [p.limit, Vec4::new(0.0, 0.0, 0.0, 0.0)],
            turning: 0.0,
            walking: 0.0,
            side: 0.0,
            up: 0.0,
            hand: Matrix::IDENTITY,
        }
    }

    /// How an item sways, as its config has it. The rest is that of a player who stands.
    pub(crate) fn of(m: &Measures) -> Sway {
        let i = &m.inertion;
        Sway {
            time: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            walks: 0,
            leans: 0,
            hip_only: 0,
            zoomed: 0,
            zoom: 0.0,
            lean_place: m.strafe[0],
            lean_turn: m.strafe[1],
            has_lean: m.strafe[2].map(|v| (v.x != 0.0) as u32),
            lean_time: m.strafe[2].map(|v| v.y),
            turn_limit: m.strafe[3].map(|v| v.x),
            turn_least: m.strafe[3].map(|v| v.y),
            lag_least: [i.least, i.least_aim],
            lag_speed: [i.speed, i.speed_aim],
            lag_return: [i.return_speed, i.return_speed_aim],
            lag_limit: [i.limit, i.limit_aim],
            turning: 0.0,
            walking: 0.0,
            side: 0.0,
            up: 0.0,
            hand: Matrix::IDENTITY,
        }
    }
}

/// Where the hand goes when a device is raised to the eyes or lowered.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Raise {
    /// Where it is to go, and how it is to be turned.
    pub place: Vec3,
    pub turn: Vec3,
    pub time: f32,
    /// How much of the way it does in this frame.
    pub step: f32,
    pub zoomed: u32,
    /// Where it is now. Also an answer, as is what follows.
    pub at: [Vec3; 2],
    pub zoom: f32,
    pub hand: Matrix,
    /// Answer
    pub arrived: u32,
}

impl Raise {
    pub fn decide(&mut self) {
        let part = self.time / 0.2 * 2.5;
        for (at, target) in self.at.iter_mut().zip([self.place, self.turn]) {
            *at = if target.similar(*at, EPS) { target } else { at.add(target.sub(*at).mul(part)) };
        }
        self.arrived = (self.place.similar(self.at[0], 0.02) && self.turn.similar(self.at[1], 0.02)) as u32;
        self.hand = shift(&self.hand, self.at[0], self.at[1]);
        let zoom = if self.zoomed != 0 { self.zoom + self.step } else { self.zoom - self.step };
        self.zoom = scalar::clamp(zoom, 0.0, 1.0);
    }
}

// ---- PDA -----------------------------------------------------------------------------------

/// `CHUDState::EHudStates`, `CPda::ePDAState` and `CCustomDevice::EDeviceStates`
pub mod state {
    pub const IDLE: u32 = 0;
    pub const SHOWING: u32 = 1;
    pub const HIDING: u32 = 2;
    pub const HIDDEN: u32 = 3;
    pub const BORE: u32 = 4;
    /// PDA
    pub const EMPTY_BATTERY: u32 = 7;
    /// Devices
    pub const IDLE_ZOOM: u32 = 5;
    pub const ZOOM_IN: u32 = 6;
    pub const ZOOM_OUT: u32 = 7;
    pub const THROW_START: u32 = 8;
    pub const THROW: u32 = 9;
    pub const THROW_END: u32 = 10;
}
use state::*;

/// What becomes of the PDA's window.
pub mod window {
    pub const AS_IT_IS: u32 = 0;
    pub const ON: u32 = 1;
    pub const OFF: u32 = 2;
}

/// `CPda::OnAnimationEnd`: the state that comes next.
pub fn pda_after(state: u32, powered: bool, noticed_empty: bool) -> u32 {
    match state {
        SHOWING if !powered && !noticed_empty => EMPTY_BATTERY,
        SHOWING | EMPTY_BATTERY => IDLE,
        HIDING => HIDDEN,
        _ => NONE,
    }
}

/// `CPda::UpdateCL`, about the light of the screen.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub time: f32,
    pub now: f32,
    pub switches_at: f32,
    pub goes_off: u32,
    pub saves: u32,
    /// Set by a script
    pub is_fixed: u32,
    pub fixed: f32,
    pub dim: f32,
    /// Also an answer.
    pub brightness: f32,
    /// How much of it is to be seen. Also an answer.
    pub visible: f32,
}

impl Screen {
    pub fn decide(&mut self) {
        if self.is_fixed != 0 {
            self.brightness = self.fixed;
        } else {
            if self.saves == 0 {
                self.brightness = 1.0;
            } else if self.brightness > self.dim {
                self.brightness -= self.time / 0.25;
            }
            self.brightness = scalar::clamp(self.brightness, self.dim, 1.0);
        }
        if self.switches_at < self.now {
            if self.goes_off != 0 {
                self.visible -= self.time / 0.25;
            } else {
                self.visible += self.time / 0.75;
            }
        }
        self.visible = scalar::clamp(self.visible, 0.0, 1.0);
    }
}

/// `CPda::JoystickCallback`: the stick and the button under the thumb.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Joystick {
    pub time: f32,
    pub target: Vec3,
    pub target_press: f32,
    /// Also an answer, as is what follows.
    pub turn: Vec3,
    pub press: f32,
    /// Answer: 1 for the sound of pressing, 2 for that of letting go.
    pub clicks: u32,
    /// Answer
    pub moved: Matrix,
}

impl Joystick {
    pub fn decide(&mut self) {
        const NEAR: f32 = 0.0001;
        let part = self.time / 0.1;
        self.clicks = 0;
        self.turn = if self.target.similar(self.turn, NEAR) {
            self.target
        } else {
            self.turn.add(self.target.sub(self.turn).mul(part))
        };
        if scalar::similar(self.target_press, self.press, NEAR) {
            self.press = self.target_press;
        } else {
            let before = self.press;
            self.press += (self.target_press - self.press) * part;
            if before == 0.0 && self.press < 0.0 {
                self.clicks = 1;
            } else if before < -0.001 && self.press >= -0.001 {
                self.clicks = 2;
            }
        }
        let turned = Matrix::rotate_y(self.turn.y).mul_43(&Matrix::rotate_x(self.turn.x));
        self.moved = Matrix::rotate_z(self.turn.z).mul_43(&turned);
        self.moved.c = Vec3::new(0.0, self.press, 0.0);
    }
}

/// `feel_touch_contact`: whom the PDA notices at all.
pub fn notices(monster: bool, person: bool, own: bool) -> bool {
    monster || person && !own
}

/// `UpdateActiveContacts`: who is in the list of contacts.
pub fn is_contact(alive: bool, monster: bool) -> bool {
    alive && !monster
}

// ---- detectors and flashlights -------------------------------------------------------------

/// `CMissile::EMissileStates`, for what a device does while the other hand throws
mod missile {
    pub const THROW_START: u32 = 5;
    pub const READY: u32 = 6;
    pub const THROW: u32 = 7;
}
/// `CWeapon::EWeaponStates`
mod weapon {
    pub const RELOAD: u32 = 7;
    pub const SWITCH: u32 = 9;
}

/// What an item in the other hand is for a device
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Thing,
    Weapon,
    /// A grenade or a bolt
    Missile,
}

/// What is in the other hand
#[derive(Clone, Copy, Debug, Default)]
pub struct Other {
    pub kind: Kind,
    pub state: u32,
    pub busy: bool,
    /// A weapon at the eyes
    pub zoomed: bool,
}

impl Other {
    /// A weapon that is loaded or switched to something else
    fn is_worked_on(&self) -> bool {
        self.kind == Kind::Weapon && matches!(self.state, weapon::RELOAD | weapon::SWITCH)
    }

    /// `CheckCompatibilityInt`: whether a device fits to it now, if one hand is enough for it.
    pub fn leaves_a_hand(&self, can_be_zoomed: bool) -> bool {
        (self.state == SHOWING || !self.busy)
            && (self.kind != Kind::Weapon || self.state != BORE && !self.is_worked_on() && (can_be_zoomed || !self.zoomed))
    }
}

/// `UpdateVisibility`: what a device does about the item in the other hand.
#[derive(Clone, Copy, Debug, Default)]
pub struct Device {
    pub state: u32,
    pub climbs: bool,
    /// Has a movement for throwing something with the other hand.
    pub throws: bool,
    pub can_be_zoomed: bool,
    /// Is taken out in the way for a weapon at the eyes.
    pub shown_zoomed: bool,
    /// Fits to the other hand. Only asked if it waits.
    pub fits: bool,
}

/// What it does, in this order
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceStep {
    /// Goes back to idle first.
    pub stops_throw: bool,
    pub hides: bool,
    pub shows: bool,
    /// Comes back as soon as it can.
    pub waits: bool,
    /// The next state, or [`NONE`].
    pub next: u32,
}

impl Device {
    /// `other` is `None` if there is nothing in the other hand.
    pub fn step(&self, in_hand: bool, other: Option<Other>, waits: bool) -> DeviceStep {
        let mut step = DeviceStep { stops_throw: false, hides: false, shows: false, waits, next: NONE };
        let state = self.state;
        let Some(other) = other.filter(|_| in_hand && !self.climbs) else {
            if !self.climbs {
                step.shows = waits && (other.is_none() || self.fits);
            } else if in_hand {
                step.hides = other.is_some() || state != HIDING;
                step.waits = true;
            }
            // Nothing to look through any more
            if (other.is_none() || !in_hand) && !step.hides {
                step.next = match state {
                    IDLE_ZOOM => ZOOM_OUT,
                    ZOOM_IN => IDLE,
                    _ => NONE,
                };
            }
            return step;
        };
        if other.kind == Kind::Missile && self.throws {
            step.next = match (other.state, state) {
                (missile::THROW_START | missile::READY, IDLE) => THROW_START,
                (missile::THROW, THROW) => THROW_END,
                (HIDING, THROW_START | THROW) => IDLE,
                _ => NONE,
            };
            return step;
        }
        step.stops_throw = matches!(state, THROW_START | THROW);
        let state = if step.stops_throw { IDLE } else { state };
        if other.kind != Kind::Weapon {
            return step;
        }
        if other.zoomed && !self.can_be_zoomed || other.is_worked_on() {
            step.hides = state != HIDING;
            step.waits = true;
        } else if other.zoomed {
            if matches!(state, IDLE | ZOOM_OUT | SHOWING) && !self.shown_zoomed {
                step.next = ZOOM_IN;
            }
        } else if matches!(state, IDLE_ZOOM | ZOOM_IN) {
            step.next = ZOOM_OUT;
        } else {
            step.shows = waits && self.fits;
        }
        step
    }
}

/// The end of `UpdateVisibility`, for devices with one movement for up and down: 1 if it follows
/// `zoom`, 2 if it has ended.
pub fn zoom_movement(state: u32, two_movements: bool, zoom: f32) -> u32 {
    if two_movements || !matches!(state, ZOOM_IN | ZOOM_OUT) {
        0
    } else if zoom > 0.0 && zoom < 1.0 {
        1
    } else {
        (zoom == 0.0) as u32 * 2
    }
}

/// `CCustomDevice::OnAnimationEnd`: the state that comes next.
pub fn device_after(state: u32, weapon_zoomed: bool) -> u32 {
    match state {
        SHOWING if weapon_zoomed => IDLE_ZOOM,
        SHOWING | ZOOM_OUT | THROW_END => IDLE,
        HIDING => HIDDEN,
        ZOOM_IN => IDLE_ZOOM,
        THROW_START => THROW,
        _ => NONE,
    }
}

/// `CCustomDevice::UpdateCL`: whether the battery turns it on or off.
pub fn turns(works: bool, enabled: bool, state: u32, charge: f32, least: f32) -> u32 {
    if works {
        if !enabled || charge < least {
            return window::OFF;
        }
    } else if enabled && matches!(state, IDLE | IDLE_ZOOM) && charge >= least {
        return window::ON;
    }
    window::AS_IT_IS
}

/// Whether a device works as soon as it is taken out.
pub fn starts(needs_battery: bool, enabled: bool, charge: f32, least: f32) -> bool {
    !needs_battery || enabled && charge >= least
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sway() -> Sway {
        Sway {
            time: 0.02,
            yaw: 0.0,
            pitch: 0.0,
            walks: 0,
            leans: 1,
            hip_only: 0,
            zoomed: 0,
            zoom: 0.0,
            lean_place: [Vec3::new(0.1, 0.0, 0.0); 2],
            lean_turn: [Vec3::new(0.0, 0.0, 10.0); 2],
            has_lean: [1; 2],
            lean_time: [0.5; 2],
            turn_limit: [0.5; 2],
            turn_least: [0.1; 2],
            lag_least: [0.0; 2],
            lag_speed: [5.0; 2],
            lag_return: [5.0; 2],
            lag_limit: [Vec4 { x: 0.1, y: 0.1, z: 0.1, w: 0.1 }; 2],
            turning: 0.0,
            walking: 0.0,
            side: 0.0,
            up: 0.0,
            hand: Matrix::translate(Vec3::ZERO),
        }
    }

    #[test]
    fn hands_lean_and_come_back() {
        let mut s = sway();
        s.walks = 1;
        for _ in 0..100 {
            s.decide();
        }
        assert_eq!(s.walking, -1.0);
        s.hand = Matrix::translate(Vec3::ZERO);
        s.decide();
        assert!((s.hand.c.x + 0.1).abs() < 0.001);
        s.walks = 0;
        for _ in 0..100 {
            s.decide();
        }
        assert_eq!(s.walking, 0.0);
    }

    #[test]
    fn a_turn_leaves_the_hands_behind() {
        let mut s = sway();
        s.yaw = 1.0;
        s.decide();
        assert!(s.side < 0.0 && s.turning < 0.0 && s.up == 0.0);
        s.yaw = 0.0;
        for _ in 0..500 {
            s.decide();
        }
        assert_eq!((s.side, s.turning), (0.0, 0.0));
    }

    #[test]
    fn a_pda_with_an_empty_battery_goes_dark() {
        let mut screen = Screen { time: 0.1, now: 1.0, goes_off: 1, brightness: 1.0, visible: 1.0, ..Default::default() };
        for _ in 0..3 {
            screen.decide();
        }
        assert_eq!(screen.visible, 0.0);
    }

    #[test]
    fn a_device_gives_way_to_a_reload_and_comes_back() {
        let reloads = Other { kind: Kind::Weapon, state: weapon::RELOAD, ..Other::default() };
        let device = Device { state: IDLE, ..Device::default() };
        let step = device.step(true, Some(reloads), false);
        assert_eq!((step.hides, step.waits, step.next), (true, true, NONE));
        assert!(!reloads.leaves_a_hand(true));
        let ready = Other { state: IDLE, ..reloads };
        assert!(ready.leaves_a_hand(false));
        assert!(Device { state: HIDDEN, fits: true, ..device }.step(false, Some(ready), true).shows);
    }
}
