//! The car (`CCar`): engine, gears, steering, brakes, fuel and damage. Speeds of the engine and of
//! wheels are in radians per second.

use crate::math::{crt, scalar, Vec2, Vec3, EPS, EPS_S, PI};

pub(crate) fn is_zero(x: f32) -> bool {
    scalar::is_zero(x, EPS_S)
}

// ---- engine --------------------------------------------------------------------------------

/// Rounds in a minute, as they are in the config.
pub fn rounds(per_minute: f32) -> f32 {
    per_minute * (1.0 / 60.0 * 2.0 * PI)
}

/// `ParseDefinitions`: all but `curve` comes from the config and is changed in place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Setup {
    pub max_power: f32,
    pub max_rpm: f32,
    /// While it idles
    pub min_rpm: f32,
    /// Where it has the most power, and the most torque.
    pub power_rpm: f32,
    pub torque_rpm: f32,
    pub consumption: f32,
    /// How much power it has, for [`Engine`]
    pub curve: Vec3,
}

impl Setup {
    pub fn decide(&mut self) {
        self.max_power *= 0.8 * 1000.0;
        for rpm in [&mut self.max_rpm, &mut self.min_rpm, &mut self.power_rpm, &mut self.torque_rpm] {
            *rpm = rounds(*rpm);
        }
        self.consumption /= 100_000.0;

        let (power, torque) = (self.power_rpm, self.torque_rpm);
        self.curve = Vec3::new(crt::expf((power - torque) / (2.0 * power)) * self.max_power / power, torque, (2.0 * power * (power - torque)).sqrt());
    }
}

/// A line of the gears in the config: the ratio, and when it changes down and up.
pub fn gear(line: Vec3, main_ratio: f32, is_reverse: bool) -> Vec3 {
    if is_reverse {
        Vec3::new(-line.x * main_ratio, line.y, line.z)
    } else {
        Vec3::new(line.x * main_ratio, rounds(line.y), rounds(line.z))
    }
}

/// `EngineDriveSpeed` and `EnginePower`: how fast the engine turns now, and with how much power.
#[derive(Clone, Copy, Debug, Default)]
pub struct Engine {
    pub curve: Vec3,
    pub max_rpm: f32,
    pub min_rpm: f32,
    pub power_rpm: f32,
    /// Part of the power that is left in neutral.
    pub neutral_part: f32,
    /// How much of a change happens at once.
    pub rpm_up: f32,
    pub rpm_down: f32,
    pub power_up: f32,
    pub power_down: f32,
    /// The mean speed of the wheels that drive.
    pub wheels: f32,
    pub ratio: f32,
    pub is_neutral: bool,
    /// The engine turns with the wheels.
    pub clutch: bool,
    /// Milliseconds
    pub now: u32,
    pub start: u32,
    /// Also an answer, as is what follows.
    pub rpm: f32,
    pub power: f32,
    pub changes_gear: bool,
    pub starts: bool,
}

fn go_on(from: f32, to: f32, up: f32, down: f32) -> f32 {
    let part = if to > from { up } else { down };
    to * part + from * (1.0 - part)
}

impl Engine {
    /// `Parabola`, which is not one.
    pub fn power_at(&self, rpm: f32) -> f32 {
        let x = (rpm - self.curve.y) / self.curve.z;
        let power = self.curve.x * crt::expf(-x * x) * rpm;
        if power < 0.0 {
            0.0
        } else if self.is_neutral {
            power * self.neutral_part
        } else {
            power
        }
    }

    pub fn decide(&mut self) {
        let rpm = if self.changes_gear {
            if self.rpm > self.power_rpm {
                self.changes_gear = false;
            }
            self.max_rpm
        } else {
            let mut rpm = (self.wheels * self.ratio).abs();
            if !self.clutch && rpm < self.min_rpm {
                rpm = self.min_rpm;
            }
            if rpm > self.max_rpm {
                self.max_rpm
            } else {
                rpm
            }
        };
        self.rpm = go_on(self.rpm, rpm, self.rpm_up, self.rpm_down);

        let mut power = self.power_at(self.rpm);
        if self.starts {
            if self.rpm < self.min_rpm {
                power = self.power_at(self.min_rpm);
            } else if self.now.wrapping_sub(self.start) > 1000 {
                self.starts = false;
            }
        }
        self.power = go_on(self.power, power, self.power_up, self.power_down);
    }
}

/// `PhDataUpdate`: the engine dies.
pub fn stalls(works: bool, starts: bool, keeps_speed: bool, rpm: f32, min_rpm: f32) -> bool {
    works && !starts && rpm < min_rpm && !keeps_speed
}

/// `UpdateFuel`: what is left after some seconds, and whether that is nothing.
pub fn burn(fuel: f32, time: f32, rpm: f32, min_rpm: f32, consumption: f32) -> (f32, bool) {
    let rpm = if rpm > min_rpm { rpm - min_rpm } else { min_rpm };
    let fuel = fuel - time * rpm * consumption;
    (fuel, fuel < EPS)
}

/// `ChangefFuel`, `ChangefHealth`: between 0 and `full`.
pub fn refill(now: f32, change: f32, full: f32) -> f32 {
    if now + change < 0.0 {
        0.0
    } else if change < full - now {
        now + change
    } else {
        full
    }
}

/// `SCarSound::UpdateDrive`
pub fn pitch(rpm: f32, torque_rpm: f32) -> f32 {
    scalar::clamp(0.5 + 0.5 * rpm / torque_rpm, 0.5, 1.25)
}

// ---- gears ---------------------------------------------------------------------------------

/// Ways to change the gear
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Down,
    Up,
}

/// `TransmissionUp`, `TransmissionDown`: the next of `count` gears. 0 is the one for driving back, which stays in.
pub fn next_gear(way: Way, now: u32, count: u32) -> u32 {
    match way {
        _ if now == 0 => 0,
        Way::Down => (now - 1).max(1),
        Way::Up => (now + 1).min(count - 1),
    }
}

// ---- wheels --------------------------------------------------------------------------------

/// `DriveRefSpeed`: how fast a wheel of the usual size has to turn. `target` is the speed a script
/// wants, in m/s.
pub fn drive_speed(max_rpm: f32, ratio: f32, target: Option<f32>, radius: f32) -> f32 {
    let speed = max_rpm / ratio;
    let Some(target) = target else {
        return speed;
    };
    let (max, wanted) = (speed.abs(), target / radius);
    if wanted > max {
        max
    } else if wanted < -max {
        -max
    } else {
        wanted
    }
}

/// `RefWheelCurTorque`
pub fn drive_torque(power: f32, rpm: f32, ratio: f32, changes_gear: bool) -> f32 {
    if changes_gear {
        0.0
    } else {
        power / rpm * if ratio < 0.0 { -ratio } else { ratio }
    }
}

/// `SWheelDrive`: the same for a wheel that is `size` times as large and looks to `side` (1 or -1).
pub fn wheel_speed(speed: f32, size: f32, side: f32) -> f32 {
    side * speed / size
}

pub fn wheel_torque(torque: f32, size: f32, throttle: f32) -> f32 {
    torque / size * throttle
}

/// `SWheelSteer`: a wheel turns until its joint stops it.
#[derive(Clone, Copy, Debug)]
pub struct Steer {
    /// Sets the higher limit of the joint, or the lower one
    pub is_high: bool,
    pub limit: f32,
    pub speed: f32,
}

impl Steer {
    /// `to`: 1 is all the way to the right, -1 to the left, and 0 is back to the middle. `was_right`: it was turned to the right
    /// before. `side`: 1 if the joint turns to the right with a positive speed, or -1.
    pub fn new(to: f32, was_right: bool, side: f32, limits: Vec2, speed: f32) -> Steer {
        let is_right = if to == 0.0 { !was_right } else { to > 0.0 };
        let is_high = if is_right { side > 0.0 } else { side < 0.0 };
        let end = if is_high { limits.y } else { limits.x };
        Steer { is_high, limit: if to == 0.0 { 0.0 } else { end * to.abs() }, speed: if is_high { speed } else { -speed } }
    }
}

/// `SetSteer`: 0 if it is too little to count.
pub fn steer_to(to: f32) -> f32 {
    let to = if to < -1.0 {
        -1.0
    } else if to > 1.0 {
        1.0
    } else {
        to
    };
    if to.abs() < 0.01 {
        0.0
    } else {
        to
    }
}

/// `SWheelSteer::Limit`: a wheel that comes back is held here.
pub fn is_straight(angle: f32) -> bool {
    angle.abs() < PI / 180.0
}

/// `PhDataUpdate`: the steering wheel follows a wheel of the car.
pub fn steering_wheel(now: f32, wheel: f32, side: f32) -> f32 {
    -side * wheel * 0.1 + now * 0.9
}

/// `UpdateBack`: how much of the brakes works, some seconds after the key went down.
pub fn brake(time: f32, full_after: f32) -> f32 {
    if time < full_after {
        time / full_after
    } else {
        1.0
    }
}

/// `SWheelBreak`
pub fn brake_torque(torque: f32, part: f32) -> f32 {
    100_000.0 * torque * part
}

/// `UpdateBack`: does not roll forward any more.
pub fn is_stopped(speed: Vec3, forward: Vec3) -> bool {
    speed.dot(forward) < EPS
}

// ---- keys ----------------------------------------------------------------------------------

/// The keys to drive with
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Forward,
    Back,
    Right,
    Left,
    /// The hand brake
    Space,
}

/// What a key does
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Doing {
    Nothing,
    Forward,
    Back,
    /// Lets the car roll.
    Roll,
    /// Rolls and brakes. Drives back once it stands.
    Brake,
    Right,
    Left,
    Straight,
}

impl Key {
    /// `PressForward`, `ReleaseForward` and the others. `is_other` tells if the key for the opposite way is down, `is_forward` if the
    /// one for forward is.
    pub fn doing(self, is_pressed: bool, is_other: bool, is_forward: bool) -> Doing {
        match (self, is_pressed, is_other) {
            (Key::Space, ..) => Doing::Nothing,
            (Key::Forward, true, false) | (Key::Back, false, true) => Doing::Forward,
            (Key::Forward, false, true) => Doing::Back,
            (Key::Back, true, false) => Doing::Brake,
            (Key::Forward | Key::Back, ..) => Doing::Roll,
            // Both keys at once: a turn goes on while the car is driven
            (_, true, true) if is_forward => Doing::Nothing,
            (_, true, true) | (_, false, false) => Doing::Straight,
            (Key::Right, true, false) | (Key::Left, false, true) => Doing::Right,
            _ => Doing::Left,
        }
    }
}

// ---- damage --------------------------------------------------------------------------------

/// `CDamagableItem::DamageLevel`: 0 for no damage up to `levels`.
pub fn damage_level(health: f32, max_health: f32, levels: u32) -> u32 {
    let level = scalar::trunc((1.0 - health / max_health) * levels as f32) as u16 as u32;
    level.min(levels)
}

/// `CDamagableItem::DamageLevelToHealth`
pub fn health_at(level: u32, max_health: f32, levels: u32) -> f32 {
    max_health * ((levels as i32 - level as i32) as f32 / levels as f32)
}

/// `CDamagableHealthItem::Hit`: a wheel or a door.
pub fn part_health(health: f32, damage: f32) -> f32 {
    let health = health - damage;
    if health < 0.0 {
        0.0
    } else {
        health
    }
}

/// `CCar::Hit`
pub fn hit_power(power: f32, immunity: f32, bone: f32) -> f32 {
    power * (immunity * bone)
}

/// `SWheel::ApplyDamage`: a wheel gets loose. `joint` has the factors of its spring and damping.
pub fn loosen(level: u32, joint: Vec2) -> Vec2 {
    if level == 1 {
        Vec2::new(joint.x / 20.0, joint.y * 4.0)
    } else {
        Vec2::new(joint.x / 30.0, joint.y * 8.0)
    }
}

/// `SWheel::ApplyDamage`: its axis is bent.
pub fn bend(axis: Vec3) -> Vec3 {
    axis.add_s(0.1).normalize()
}

/// `PHHit`: which way a car is pushed and how hard. `own_gravity`: what the car feels of it. None if that is too little.
pub fn push(dir: Vec3, impulse: f32, gravity: f32, own_gravity: f32) -> Option<(Vec3, f32)> {
    let mut to = dir.mul(impulse);
    to.y *= (own_gravity / gravity).sqrt();
    let strength = to.magnitude();
    (!is_zero(strength)).then(|| (to.mul(1.0 / strength), strength))
}

/// `CDelayedActionFuse`: health goes down to nothing until the car, or a thing that explodes, does.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Fuse {
    pub now: f32,
    pub health: f32,
    /// Only the time counts.
    pub is_plain: u32,
    /// It is lit right now: `speed` is a health and `end` a number of seconds.
    pub begins: u32,
    /// Health in a second. Also an answer, as is what follows.
    pub speed: f32,
    pub end: f32,
    /// Answer: the change of the health.
    pub change: f32,
    /// Answer
    pub ends: u32,
}

impl Fuse {
    pub fn decide(&mut self) {
        (self.change, self.ends) = (0.0, 0);
        if self.begins != 0 {
            self.change = self.speed - self.health;
            if self.is_plain == 0 {
                self.speed /= self.end;
            }
            self.end += self.now;
            return;
        }
        let left = self.end - self.now;
        self.ends = if self.is_plain != 0 {
            left <= 0.0
        } else {
            let change = self.speed * left - self.health;
            self.change = if change > 0.0 { 0.0 } else { change };
            self.health + self.change <= 0.0
        } as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let mut setup =
            Setup { max_power: 60.0, max_rpm: 5000.0, min_rpm: 800.0, power_rpm: 4500.0, torque_rpm: 3000.0, consumption: 8.0, ..Default::default() };
        setup.decide();
        Engine {
            curve: setup.curve,
            max_rpm: setup.max_rpm,
            min_rpm: setup.min_rpm,
            power_rpm: setup.power_rpm,
            neutral_part: 0.25,
            rpm_up: 0.5,
            rpm_down: 0.5,
            power_up: 0.5,
            power_down: 0.5,
            ratio: 15.0,
            clutch: true,
            ..Default::default()
        }
    }

    #[test]
    fn has_most_power_where_the_config_says() {
        let engine = engine();
        let most = engine.power_at(engine.power_rpm);
        assert!((most - 48000.0).abs() < 100.0, "{most}");
        assert!(engine.power_at(engine.power_rpm * 0.9) < most);
        assert!(engine.power_at(engine.power_rpm * 1.1) < most);
        assert_eq!(engine.power_at(-1.0), 0.0);
    }

    #[test]
    fn follows_the_wheels() {
        let mut engine = Engine { wheels: -10.0, starts: true, now: 2000, ..engine() };
        for _ in 0..60 {
            engine.decide();
        }
        assert!((engine.rpm - 150.0).abs() < 0.01 && !engine.starts);
        engine.changes_gear = true;
        for _ in 0..60 {
            engine.decide();
        }
        assert!(!engine.changes_gear);
    }

    #[test]
    fn gears_stay_in_their_range() {
        assert_eq!([next_gear(Way::Down, 1, 5), next_gear(Way::Down, 4, 5), next_gear(Way::Down, 0, 5)], [1, 3, 0]);
        assert_eq!([next_gear(Way::Up, 4, 5), next_gear(Way::Up, 1, 5), next_gear(Way::Up, 0, 5)], [4, 2, 0]);
    }

    #[test]
    fn keys_for_opposite_ways() {
        assert_eq!(Key::Back.doing(true, false, false), Doing::Brake);
        assert_eq!(Key::Back.doing(true, true, true), Doing::Roll);
        assert_eq!(Key::Forward.doing(false, true, true), Doing::Back);
        assert_eq!(Key::Left.doing(false, true, true), Doing::Right);
        assert_eq!(Key::Left.doing(true, true, true), Doing::Nothing);
        assert_eq!(Key::Right.doing(false, false, false), Doing::Straight);
    }

    #[test]
    fn damage_has_levels() {
        assert_eq!([damage_level(1.0, 1.0, 3), damage_level(0.6, 1.0, 3), damage_level(0.0, 1.0, 3)], [0, 1, 3]);
        assert_eq!(damage_level(-5.0, 1.0, 3), 3);
        assert_eq!(health_at(2, 3.0, 3), 1.0);
    }

    #[test]
    fn a_fuse_burns_down() {
        let mut fuse = Fuse { now: 100.0, health: 0.3, begins: 1, speed: 0.3333, end: 10.0, ..Default::default() };
        fuse.decide();
        assert_eq!(fuse.end, 110.0);
        fuse.begins = 0;
        fuse.now = 105.0;
        fuse.decide();
        assert!(fuse.ends == 0 && (fuse.health + fuse.change - 0.16665).abs() < 0.001);
        fuse.now = 110.0;
        fuse.decide();
        assert_eq!(fuse.ends, 1);
    }
}
