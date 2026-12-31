//! A car that flies: `CCarDrone`. Its rotors only turn; what lifts and moves it are forces on some of its parts.
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

#![allow(clippy::missing_safety_doc)] // All of it works on an object of the game, and the game keeps it as long as it is used.

use crate::cars::keys::action;
use crate::cars::{names, vec3};
use crate::game_sound::{item, item_by, item_count, item_count_by};
use crate::graphics::hands as models;
use crate::math::{scalar, Vec3, EPS_L, PI_MUL_2};
use crate::physics::hands::{self, Joint, Part};
use crate::solids::lines;
use crate::weather_config::Section;
use crate::whole::Me;
use core::ffi::{c_char, CStr};
use core::ptr::null_mut;

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;

/// How heavy it is, how strongly it falls, how fast it moves and how fast it turns
#[derive(Clone, Copy, Default)]
struct Motion {
    mass: f32,
    gravity: f32,
    speed: Vec3,
    turning: Vec3,
}

/// The ways it can be flown: up and down, forward and back, right and left, and turning right and left
const WAYS: usize = 4;

/// `CCarDrone`
pub struct Drone {
    /// How well it obeys; less when it carries something
    pub power: f32,
    car: Me,

    /// The two keys of each way
    keys: [[bool; 2]; WAYS],
    /// Where they send it: 0 is neither.
    control: [u32; WAYS],
    /// How strong each of them is
    strength: [f32; WAYS],
    /// How strongly it stops by itself, moving and turning
    damping: f32,
    turn_damping: Vec3,

    rotor_force: f32,
    /// Rounds in a second
    rotor_speed: f32,
    rotors_turn: bool,
    rotors: Vec<Rotor>,
    /// The parts that lift and move it
    lifts: Vec<Part>,
}

struct Rotor {
    joint: Joint,
    is_clockwise: bool,
}

/// Where a pair of keys sends it. Both together do nothing.
fn way([first, second]: [bool; 2]) -> u32 {
    match (first, second) {
        (true, false) => FIRST,
        (false, true) => SECOND,
        _ => 0,
    }
}

/// Which of the ways a key belongs to, and which of its two keys it is
fn key_of(action: u32) -> Option<(usize, usize)> {
    Some(match action {
        action::ACCEL | action::SPRINT => (0, 0),
        action::CROUCH => (0, 1),
        action::FORWARD => (1, 0),
        action::BACK => (1, 1),
        action::RIGHT => (2, 0),
        action::LEFT => (2, 1),
        action::RIGHT_LOOKOUT => (3, 0),
        action::LEFT_LOOKOUT => (3, 1),
        _ => return None,
    })
}

/// `RotorUpdate`: how fast a rotor turns, from rounds in a second.
fn rotor(rounds: f32, clockwise: bool) -> f32 {
    rounds * PI_MUL_2 * if clockwise { 1.0 } else { -1.0 }
}

/// 0 is neither.
const FIRST: u32 = 1;
const SECOND: u32 = 2;

/// `PhDataUpdate`
#[derive(Clone, Copy, Default)]
struct Flight {
    /// The force on each part that holds it in the air,
    hover: Vec3,
    /// what stops the whole,
    brake: Option<Vec3>,
    /// what stops it from turning,
    steady: Option<Vec3>,
    /// and what the keys do to each part, and to the whole at last.
    push: [Option<Vec3>; WAYS],
}

/// Slower than that it does not brake: meters, and radians, in a second.
const SLOW: f32 = 0.01;

impl Drone {
    fn decide(&self, now: &Motion) -> Flight {
        let slow_turn = scalar::deg2rad(1.0);
        let parts = self.lifts.len() as f32;
        let hover = Vec3::new(0.0, 1.0, 0.0).mul(now.mass * now.gravity / parts);

        let speed = now.speed.magnitude();
        let brakes = self.damping > EPS_L && self.control[..3] == [0; 3] && speed > SLOW;
        let brake = brakes.then(|| now.speed.neg().normalize_safe().mul(now.mass * scalar::min(speed, self.damping)));

        let steady = |turning: f32, damping: f32, is_wanted: bool| {
            if damping > EPS_L && turning.abs() > slow_turn && !is_wanted {
                let against = if turning < 0.0 { 1.0 } else { -1.0 };
                Some(now.mass * scalar::min(turning.abs(), damping) * against)
            } else {
                None
            }
        };
        let (turning, damping) = (now.turning, self.turn_damping);
        let x = steady(turning.x, damping.x, false);
        let y = steady(turning.y, damping.y, self.control[3] != 0);
        let z = steady(turning.z, damping.z, false);
        let steadies = x.is_some() || y.is_some() || z.is_some();
        let steady = steadies.then(|| Vec3::new(x.unwrap_or(0.0), y.unwrap_or(0.0), z.unwrap_or(0.0)));

        let ways = [Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let push = std::array::from_fn(|i| {
            let mut force = now.mass * self.power * self.strength[i];
            if i < 3 {
                force /= parts;
            }
            match self.control[i] {
                FIRST => Some(ways[i].mul(force)),
                SECOND => Some(ways[i].mul(-force)),
                _ => None,
            }
        });
        Flight { hover, brake, steady, push }
    }

    /// The part and the joint of a bone, null if there is none
    unsafe fn part_of(&self, bone: *const c_char) -> Part {
        match models::find(self.car.model(), bone) {
            NO_BONE => null_mut(),
            bone => hands::part_of_bone(self.car.shell(), bone),
        }
    }

    unsafe fn joint_of(&self, bone: *const c_char) -> Joint {
        match models::find(self.car.model(), bone) {
            NO_BONE => null_mut(),
            bone => hands::joint_of_bone(self.car.shell(), bone),
        }
    }

    unsafe fn load(&mut self) {
        let car = self.car;
        car.with_section(|from| self.read(from));
        let ini = models::settings(car.model());
        let config = car.config_at(ini);
        let from = Section::new(&config, c"drone_definition");
        for line in lines(ini, c"rotors") {
            let bone = line.first.c_text();
            let (part, joint) = (self.part_of(bone), self.joint_of(bone));
            if !part.is_null() && !joint.is_null() {
                self.rotors.push(Rotor { joint, is_clockwise: is_clockwise(line.second.text()) });
                hands::spin_freely(part, 1000.0); // nothing slows its turning
            }
        }
        let bones = names(from.ask_text(c"drive_bones", false)).map(|bone| self.part_of(bone.as_ptr()));
        self.lifts = bones.filter(|part| !part.is_null()).collect();
        self.rotor_force = or_zero(&from, c"rotor_force");
        self.rotor_speed = or_zero(&from, c"rotor_speed");
    }

    /// What its section says
    fn read(&mut self, from: &Section) {
        self.strength = [c"control_ele_force", c"control_pit_force", c"control_rol_force", c"control_yaw_force"].map(|key| or_zero(from, key));
        self.strength[3] = scalar::deg2rad(self.strength[3]);
        self.damping = or_zero(from, c"damping_velocity");
        if from.ask_text(c"damping_rotation", false).is_some() {
            let v = vec3(from, c"damping_rotation");
            self.turn_damping = Vec3::new(scalar::deg2rad(v.x), scalar::deg2rad(v.y), scalar::deg2rad(v.z));
        }
    }

    /// `RotorUpdate`
    unsafe fn turn_rotors(&mut self, on: bool) {
        if self.rotors_turn == on {
            return;
        }
        self.rotors_turn = on;
        for one in &self.rotors {
            let (force, speed) = if on { (self.rotor_force, rotor(self.rotor_speed, one.is_clockwise)) } else { (0.0, 0.0) };
            hands::drive(one.joint, 1, force, speed);
        }
    }

    /// `PhDataUpdate`: a step of the physics. `is_on`: its engine works.
    pub unsafe fn fly(&mut self, is_on: bool) {
        let shell = self.car.shell();
        if shell.is_null() {
            return;
        }
        self.turn_rotors(is_on);
        if !is_on || self.lifts.is_empty() {
            return;
        }
        let mut now = Motion { mass: hands::shell_mass(shell), gravity: hands::gravity(), ..Default::default() };
        hands::speed(shell, &mut now.speed);
        hands::spin(shell, &mut now.turning);
        let flight = self.decide(&now);
        for &part in &self.lifts {
            hands::part_force(part, &flight.hover);
        }
        if let Some(force) = flight.brake {
            hands::force(shell, &force);
        }
        if let Some(torque) = flight.steady {
            hands::torque(shell, &torque);
        }
        let [moves @ .., turns] = flight.push;
        for force in moves.iter().flatten() {
            for &part in &self.lifts {
                hands::part_own_force(part, force);
            }
        }
        if let Some(torque) = turns {
            hands::own_torque(shell, &torque);
        }
    }
}

/// 0 if there is no such line
fn or_zero(from: &Section, key: &CStr) -> f32 {
    from.float_if(key).unwrap_or(0.0)
}

/// From `clock:true` in a list of such pairs. The last one counts.
fn is_clockwise(text: &[u8]) -> bool {
    let pairs = (0..item_count(text)).map(|i| item(text, i, 64)).filter(|pair| item_count_by(pair, b':') == 2);
    let clock = pairs.filter(|pair| item_by(pair, 0, 64, b':') == b"clock").last();
    clock.is_some_and(|pair| item_by(pair, 1, 64, b':') == b"true")
}

/// What the car itself has to do when a key was pressed
pub enum Then {
    Nothing,
    SwitchEngine,
    /// Another one of its three cameras
    Watch(u32),
}

impl Drone {
    /// The game stops if it can not fly.
    pub unsafe fn new(car: Me) -> Drone {
        let mut drone = Drone {
            power: 1.0,
            car,
            keys: [[false; 2]; WAYS],
            control: [0; WAYS],
            strength: [0.0; WAYS],
            damping: 0.0,
            turn_damping: Vec3::ZERO,
            rotor_force: 0.0,
            rotor_speed: 0.0,
            rotors_turn: false,
            rotors: vec![],
            lifts: vec![],
        };
        drone.load();
        assert!(!drone.rotors.is_empty(), "CCarDrone: no bones in [rotors] {:?}", car.object.section().c_str());
        assert!(!drone.lifts.is_empty(), "CCarDrone: no drive_bones {:?}", car.object.section().c_str());
        drone
    }

    /// `ControlReset`: nobody holds a key.
    pub fn let_go(&mut self) {
        (self.keys, self.control) = ([[false; 2]; WAYS], [0; WAYS]);
    }

    /// `CCarDrone_OnKeyboardPress` and `CCarDrone_OnKeyboardRelease`: a key goes down or up.
    pub fn press(&mut self, action: u32, is_down: bool) -> Then {
        if let Some((i, key)) = key_of(action) {
            self.keys[i][key] = is_down;
            self.control[i] = way(self.keys[i]);
        }
        match action {
            action::DETECTOR if !is_down => Then::SwitchEngine,
            action::CAMERA_1..=action::CAMERA_3 if !is_down => Then::Watch(action - action::CAMERA_1),
            _ => Then::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!([way([true, false]), way([true, true]), way([false, true]), way([false; 2])], [FIRST, 0, SECOND, 0]);
        assert_eq!(rotor(1.0, false), -PI_MUL_2);
    }

    #[test]
    fn rotors_say_which_way_they_turn() {
        assert!(is_clockwise(b"clock:true") && is_clockwise(b"a, clock : true ,") && is_clockwise(b"clock:false,clock:true"));
        assert!(!is_clockwise(b"") && !is_clockwise(b"clock:false") && !is_clockwise(b"other:true"));
    }
}
