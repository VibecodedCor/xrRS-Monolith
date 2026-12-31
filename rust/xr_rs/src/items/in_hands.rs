//! What Rust holds of an item that can be in the hands: its state, the clock of its motion, how far it is from a wall, how
//! it sways, and where a weapon is on its way between hip and eye. From `CHUDState`, `CHudItem` (`src/xrGame/HudItem.h`)
//! and the end of `CWeapon` that places it (`UpdateHudAdditional`, `AddHUDShootingEffect`).

use super::held::Measures;
use super::numbers::Numbers;
use crate::gear::hands::{settle, Sway};
use crate::math::{crt, scalar, Matrix, Quat, Vec3, EPS, EPS_S, PI};
use crate::mutants::settings::{if_there, needed};
use crate::player_hud::{self, Clock};
use crate::weather_config::Section;

/// `CHUDState::eHidden`
const HIDDEN: u32 = 3;

/// `CHudItem::m_huditem_flags`
mod flag {
    pub const PENDING: u16 = 1;
    pub const SHOWN: u16 = 1 << 1;
    pub const SWAYS: u16 = 1 << 2;
    pub const MAY_SWAY: u16 = 1 << 3;
}

/// Which of the places that an item has for the hands (`GetCurrentHudOffsetIdx`)
pub mod place {
    pub const HIP: usize = 0;
    pub const AIM: usize = 1;
    pub const AIM_ALT: usize = 3;
    pub const LOWERED: usize = 4;
    /// What the hip has instead of its own
    pub const BASE: usize = 5;
    pub const ATTACH_BASE: usize = 6;
    pub const ATTACH_MOUNT: usize = 7;
    /// Of a script
    pub const CUSTOM: usize = 8;
    /// Those of the tuning tool for what is attached
    pub const ATTACHED_AIM: usize = 8;
    pub const ATTACHED_AIM_ALT: usize = 9;
}

/// `XrRsInHands`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InHands {
    pub state: u32,
    pub next_state: u32,
    pub last_state: u32,
    /// Milliseconds of the game's clock
    pub since: u32,
    pub step_since: u32,
    /// That the motion was begun for
    pub motion_state: u32,
    pub clock: Clock,

    /// How the hands lean and stay behind, -1 to 1
    pub turning: f32,
    pub walking: f32,
    pub side: f32,
    pub up: f32,

    pub fov_more: f32,
    /// How close a wall has to be, and how close it gets
    pub wall_farthest: f32,
    pub wall_nearest: f32,
    pub wall: f32,
    pub wall_fov: f32,
    pub wall_speed: f32,
    /// 0 for the player's own
    pub base_fov: f32,
    pub fov: f32,
    pub wall_offset: f32,

    /// `m_hud_offset`: a weapon on its way between hip and eye. Of the second one only the roll counts.
    pub at: [Vec3; 2],
    pub rotation: Quat,
    pub aim_rotation: Quat,
    /// What shots do to it
    pub shake: Matrix,
    pub shot_side: f32,
    pub shot_up: f32,
    pub shot_back: f32,

    /// Of the window that a script draws on the item
    pub screen_at: [Vec3; 2],
    pub screen: Matrix,

    pub animation_slot: u32,
    pub flags: u16,
    /// Which one of the motions of the line
    pub variant: u8,
    pub stops: bool,
    /// Where the weapon was before
    pub last_place: u8,
}

/// `XrRsGunSway`: what a weapon's place depends on in a frame
#[repr(C)]
pub struct GunSway<'a> {
    pub item: &'a Measures,
    /// What is attached to it to aim through
    pub scope: Option<&'a Measures>,
    /// `m_adjust_offset` of the tuning tool, while it is on
    pub tool: Option<&'a [[Vec3; 10]; 2]>,
    pub tool_scale: f32,
    /// `GetCurrentHudOffsetIdx`
    pub place: u32,
    pub dt: f32,
    /// The same, smoothed
    pub time: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// 1 to the left, 2 to the right
    pub walks: u32,
    pub aims: bool,
    /// Whether it sways at all now
    pub sways: bool,
    /// An option of the player: slower at the end
    pub eased: bool,
}

/// Turned about x, y and z in this order
fn turned(turn: Vec3) -> Matrix {
    Matrix::rotate_z(turn.z).mul_43(&Matrix::rotate_y(turn.y).mul_43(&Matrix::rotate_x(turn.x)))
}

impl InHands {
    /// `MotionTimeLeft`, in seconds
    pub fn time_left(&self) -> f32 {
        if self.clock.speed > 0.0 { (self.clock.end - self.clock.now).max(0.0) / self.clock.speed } else { 0.0 }
    }

    /// Something is being done that must come to its end first.
    pub fn is_pending(&self) -> bool {
        self.flags & flag::PENDING != 0
    }

    /// `HudInertionEnabled` and `HudInertionAllowed`
    pub fn sways(&self) -> bool {
        self.flags & flag::SWAYS != 0 && self.flags & flag::MAY_SWAY != 0
    }

    /// The hands are drawn with it.
    pub fn set_shown(&mut self, shown: bool) {
        self.flags = if shown { self.flags | flag::SHOWN } else { self.flags & !flag::SHOWN };
    }
    pub fn set_pending(&mut self, pending: bool) {
        self.flags = if pending { self.flags | flag::PENDING } else { self.flags & !flag::PENDING };
    }

    pub fn new(now: u32) -> InHands {
        InHands {
            state: HIDDEN,
            next_state: 0,
            last_state: HIDDEN,
            since: now,
            step_since: now,
            motion_state: 0,
            clock: Clock::STOPPED,
            turning: 0.0,
            walking: 0.0,
            side: 0.0,
            up: 0.0,
            fov_more: 0.0,
            wall_farthest: 0.0,
            wall_nearest: 0.0,
            wall: 0.0,
            wall_fov: 0.0,
            wall_speed: 0.0,
            base_fov: 0.0,
            fov: 0.0,
            wall_offset: 0.0,
            at: [Vec3::ZERO; 2],
            rotation: Quat::IDENTITY,
            aim_rotation: Quat::IDENTITY,
            shake: Matrix::IDENTITY,
            shot_side: 0.0,
            shot_up: 0.0,
            shot_back: 0.0,
            screen_at: [Vec3::ZERO; 2],
            screen: Matrix::IDENTITY,
            animation_slot: 0,
            flags: flag::SHOWN | flag::SWAYS | flag::MAY_SWAY,
            variant: u8::MAX,
            stops: false,
            last_place: 0,
        }
    }

    /// `CHudItem::Load`
    pub fn read(&mut self, from: &Section) {
        self.animation_slot = needed(from, c"animation_slot");
        let number = |key, usual| if_there(from, key).unwrap_or(usual);
        self.fov_more = number(c"hud_fov_addition_modifier", 0.0);
        self.wall_nearest = number(c"nearwall_dist_min", 0.2);
        self.wall_farthest = number(c"nearwall_dist_max", 1.0);
        self.wall_fov = number(c"nearwall_target_hud_fov", 0.27);
        self.wall_speed = number(c"nearwall_speed_mod", 10.0);
        self.base_fov = number(c"hud_fov", 0.0);
        if from.ask_text(c"custom_ui_func", false).is_some_and(|name| !name.is_empty()) {
            let vector = |key| if_there(from, key).map_or(Vec3::ZERO, |[x, y, z]: [f32; 3]| Vec3::new(x, y, z));
            let (at, turn) = (vector(c"custom_ui_pos"), vector(c"custom_ui_rot").mul(PI / 180.0));
            self.screen_at = [at, turn];
            self.screen = Matrix { c: at, ..Matrix::from_hpb(turn.x, turn.y, turn.z) };
        }
    }

    // ---- its motion ----

    /// The end of `PlayHUDMotion`: how long it lasts in milliseconds
    pub fn begin(&mut self, state: u32, millis: u32, ends: [f32; 3]) -> u32 {
        self.motion_state = state;
        self.clock.begin(millis, self.stops, ends)
    }

    /// Whether the motion is over
    pub fn tick(&mut self, dt: f32) -> bool {
        self.clock.tick(dt, self.stops)
    }

    /// `StopCurrentAnimWithoutCallback`
    pub fn stop(&mut self) {
        self.clock = Clock::STOPPED;
        self.stops = false;
    }

    // ---- walls ----

    /// The end of `OnFrame`
    pub fn approach(&mut self, fov: f32, offset: f32, dt: f32) {
        let t = self.wall_speed * dt;
        self.fov = player_hud::approach(self.fov, fov, t);
        self.wall_offset = player_hud::approach(self.wall_offset, offset, t);
    }

    // ---- a weapon ----

    /// `CWeapon::UpdateHudAdditional`
    pub fn place_gun(&mut self, numbers: &mut Numbers, q: &GunSway, hand: &mut Matrix) {
        self.raise(numbers, q, hand);
        let zoom = numbers.zoom.raised;
        if q.item.shaking.shakes {
            self.calm(q, zoom);
            *hand = hand.mul_43(&self.shake);
        }
        if !q.sways {
            return;
        }
        let mut sway = Sway {
            time: q.time,
            yaw: q.yaw,
            pitch: q.pitch,
            walks: q.walks,
            leans: 1,
            hip_only: 0,
            zoomed: (q.place != 0) as u32,
            zoom,
            turning: self.turning,
            walking: self.walking,
            side: self.side,
            up: self.up,
            hand: *hand,
            ..Sway::of(q.item)
        };
        sway.decide_for_gun(q.eased, self.at[1].z);
        (self.turning, self.walking, self.side, self.up) = (sway.turning, sway.walking, sway.side, sway.up);
        *hand = sway.hand;
    }

    /// Between hip and eye, or up and down
    fn raise(&mut self, numbers: &mut Numbers, q: &GunSway, hand: &mut Matrix) {
        let place = q.place as usize;
        let table = |i: usize, which: usize| q.tool.map_or_else(|| q.item.hands_offset[i][which], |tool| tool[i][which]);
        let of_item = |which| [table(0, which), table(1, which)];
        let mut aim_turn = Vec3::ZERO;
        let [to, turn] = if numbers.modular && matches!(place, place::AIM | place::AIM_ALT) {
            let [at, turn] = of_item(place::ATTACH_BASE);
            match q.scope {
                Some(scope) => {
                    let [mount, mount_turn] = of_item(place::ATTACH_MOUNT);
                    let of_scope = |i: usize| match q.tool {
                        Some(tool) => tool[i][if place == place::AIM { place::ATTACHED_AIM } else { place::ATTACHED_AIM_ALT }],
                        None => scope.hands_offset[i][place],
                    };
                    let scale = if q.tool.is_some() { q.tool_scale } else { q.item.attach_scale };
                    aim_turn = of_scope(1);
                    [at.sub(mount).add(of_scope(0).mul(scale)), turn.sub(mount_turn)]
                }
                None => {
                    let [aim, more] = of_item(place::AIM);
                    [at.add(aim), turn.add(more)]
                }
            }
        } else {
            of_item(if place == place::HIP { place::BASE } else { place })
        };

        let last = self.last_place as usize;
        let slow = |which| place == which || last == which;
        let time = if slow(place::LOWERED) || slow(place::CUSTOM) { numbers.lower_time } else { numbers.time_to_aim() };
        let factor = q.dt / time;
        let part = scalar::clamp(factor * 2.5, 0.0, 1.0);

        let at = self.at[0];
        self.at[0] = if to.similar(at, EPS) { to } else { at.add(to.sub(at).mul(part)) };
        let there = self.turn_to(turn, aim_turn, part);
        if to.similar(self.at[0], 0.02) && there {
            if slow(place::LOWERED) {
                self.flags &= !flag::PENDING;
            }
            self.last_place = q.place as u8;
        }
        *hand = hand.mul_43(&Matrix::from_quat(self.aim_rotation)).mul_43(&Matrix::from_quat_pos(self.rotation, self.at[0]));

        let raised = &mut numbers.zoom.raised;
        *raised = scalar::clamp(if q.aims { *raised + factor } else { *raised - factor }, 0.0, 1.0);
    }

    /// `InterpolateHudRotation`: between rotations, not between angles. Whether it is nearly there
    fn turn_to(&mut self, turn: Vec3, aim_turn: Vec3, part: f32) -> bool {
        let of = |m: &Matrix| Quat::from_matrix(m).unwrap_or_default().normalize();
        let target = of(&turned(turn));
        let aim_target = of(&Matrix::from_hpb(aim_turn.x, aim_turn.y, aim_turn.z));
        for (now, target) in [(&mut self.rotation, target), (&mut self.aim_rotation, aim_target)] {
            let next = now.slerp(target, part).normalize();
            *now = if next.similar(target, EPS) { target } else { next };
        }
        let now = self.rotation;
        let same = (now.x * target.x + now.y * target.y + now.z * target.z + now.w * target.w).abs();
        // The lag only needs the roll in the plane of the screen.
        let i = Matrix::from_quat(now).i;
        if i.x * i.x + i.y * i.y > EPS_S * EPS_S {
            self.at[1].z = crt::atan2f(i.y, i.x);
        }
        same >= crt::cosf(0.02 * 0.5)
    }

    /// What shots have done to the weapon fades.
    fn calm(&mut self, q: &GunSway, zoom: f32) {
        let s = &q.item.shaking;
        let between = |hip, aim| scalar::lerp(hip, aim, zoom);
        let back = between(s.return_speed, s.return_speed_aim);
        let backward = between(s.backward.x, s.backward.y);
        let (hip, aim) = (s.limit, s.limit_aim);
        let (left, right) = (between(hip.x, aim.x), between(hip.y, aim.y));
        let (up, down) = (between(hip.z, aim.z), between(hip.w, aim.w));

        let part = scalar::clamp(1.0 - q.time * back, 0.0, 1.0);
        let step = q.time * (back * 0.125);
        self.shot_side = settle(self.shot_side * part, step, 1.0);
        self.shot_up = settle(self.shot_up * part, step, 1.0);
        self.shot_back = scalar::clamp(self.shot_back * part - step, 0.0, 1.0);
        self.shake.c = Vec3::new(
            (if self.shot_side < 0.0 { left } else { right }) * self.shot_side,
            (if self.shot_up < 0.0 { up } else { down }) * -1.0 * self.shot_up,
            -1.0 * backward * self.shot_back,
        );
    }

    /// `AddHUDShootingEffect`. `draw` gives a random number between minus and plus what it gets.
    pub fn kick(&mut self, item: Option<&Measures>, mut draw: impl FnMut(f32) -> f32) {
        self.shot_back = 1.0;
        let least = match item {
            Some(item) if !item.shaking.shakes => return,
            Some(item) => scalar::clamp(item.shaking.least_power, 0.0, 0.99),
            None => 0.0,
        };
        for to in [&mut self.shot_side, &mut self.shot_up] {
            let by = draw(1.0 - least);
            *to = by + if by >= 0.0 { least } else { -least };
        }
    }
}
