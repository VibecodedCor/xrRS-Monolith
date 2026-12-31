//! The gun on a car, `CCarWeapon`: where it is, where it looks and where it shall look, and whether it fires. How it turns is in
//! [`super::mounts`], and how a shot is made in [`super::trigger::Trigger`].
//!
//! X-Ray Engine source code by GSC Game World, for non-commercial use only.

use super::joints;
use super::mounts::{self, Aim, Muzzle, FIRE, NOTHING, STOP, TURNS};
use super::trigger::Trigger;
use crate::graphics::hands::{self as models, Bones};
use crate::math::{Matrix, Vec2, Vec3};
use crate::weather_config::Section;
use crate::whole::Me;

/// Of all pairs the first one is up and down, the second one left and right.
pub struct Gun {
    /// The muzzle's bone in the world,
    place: Matrix,
    /// and from where, to where and with what side up it fires
    pub at: Vec3,
    pub dir: Vec3,
    pub up: Vec3,
    /// How its joints are turned, and how they shall be
    now: Vec2,
    target: Vec2,
    /// Of its lower joint over the car
    pub height: f32,
    pub is_on: bool,
    /// It fires by itself as soon as it looks where it shall look.
    by_itself: bool,
    /// It does.
    pub ready: bool,
    pub trigger: Trigger,

    wish: Vec3,
    to_joints: [Matrix; 2],
    straight: Vec2,
    limits: [Vec2; 2],
    slowest: f32,
    fastest: f32,
    muzzle: u16,
}

/// `CCarWeapon::eWpn...`: what somebody does with it. Another two are where it shall look.
pub const IS_ON: u16 = 3;
pub const FIRES: u16 = 4;
const BY_ITSELF: u16 = 5;
const LOOKS_AHEAD: u16 = 6;

impl Gun {
    /// From what the model of the car says about it. It stays where it is, because its bones turn with it as long as the model is there.
    pub unsafe fn new(of: Me, from: &Section) -> Box<Gun> {
        let (model, car) = (of.model(), of.object.place());
        let bones = joints::named(model, from);
        let muzzle = models::find(model, from.ask_text(c"fire_bone", true).unwrap_or_default().as_ptr());
        let [x, y] = joints::binds(model, bones);
        let straight = Vec2::new(x.k.p(), y.k.h());
        let mut gun = Box::new(Gun {
            place: Matrix::IDENTITY,
            at: Vec3::ZERO,
            dir: Vec3::new(0.0, 0.0, 1.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            now: straight,
            target: straight,
            height: y.c.y,
            is_on: false,
            by_itself: false,
            ready: false,
            trigger: Trigger::new(of, true),
            wish: car.transform_dir(Vec3::from_hp(straight.y, straight.x)),
            to_joints: [x.invert(), y.invert()],
            straight,
            limits: joints::limits(model, bones),
            slowest: from.float(c"min_gun_speed"),
            fastest: from.float(c"max_gun_speed"),
            muzzle,
        });
        joints::take(model, bones, &raw const gun.now);
        gun.trigger.have_light(true);
        let (at, place) = (&raw const gun.at, &raw const gun.place);
        gun.trigger.load(from.ask_text(c"wpn_section", true).unwrap_or_default(), at, place);
        gun
    }

    /// `UpdateBarrelDir`. `bone`: the muzzle's in the model
    pub unsafe fn turn(gun: *mut Gun, model: Bones, car: &Matrix, time: f32) {
        let muzzle = *models::bone(model, (*gun).muzzle);
        (*gun).turn_to_wish(car, &muzzle, time);
        models::calculate_anew(model);
    }

    fn turn_to_wish(&mut self, car: &Matrix, bone: &Matrix, time: f32) {
        let mut muzzle = Muzzle { place: *car, bone: *bone, at: Vec3::ZERO, dir: Vec3::ZERO, up: Vec3::ZERO };
        muzzle.decide();
        (self.place, self.at, self.dir, self.up) = (muzzle.bone, muzzle.at, muzzle.dir, muzzle.up);
        let mut aim = Aim {
            place: *car,
            to_joints: self.to_joints,
            dir: self.wish,
            angles: Vec2::default(),
            by_angles: 0,
            on_car: 1,
            how: TURNS,
            straight: self.straight,
            limits: self.limits,
            slowest: Vec2::new(self.slowest, self.slowest),
            fastest: Vec2::new(self.fastest, self.fastest),
            time,
            now: self.now,
            target: self.target,
            ready: 0,
        };
        aim.decide();
        (self.now, self.target, self.ready) = (aim.now, aim.target, aim.ready != 0);
    }

    /// `Action`: what happens with its trigger
    pub fn act(&mut self, what: u16, on: bool) -> u32 {
        match what {
            FIRES => return if on { FIRE } else { STOP },
            IS_ON => {
                self.is_on = on;
                if !on {
                    return STOP;
                }
            }
            BY_ITSELF => self.by_itself = on,
            // Not turned with the car. Kept.
            LOOKS_AHEAD => self.wish = Vec3::from_hp(self.straight.y, self.straight.x),
            _ => (),
        }
        NOTHING
    }

    /// `UpdateFire`: whether it pulls its trigger by itself
    pub fn trigger_by_itself(&self) -> u32 {
        mounts::pulls_trigger(self.by_itself, self.ready)
    }

    /// It shall look at a place in the world,
    pub fn look_at(&mut self, place: Vec3) {
        self.wish = mounts::look_at(place, self.at);
    }

    /// or left and right, up and down.
    pub fn look(&mut self, angles: Vec2) {
        self.wish = Vec3::from_hp(angles.x, angles.y);
    }

    /// `FireDirDiff`: degrees to where it shall look
    pub fn away(&self) -> f32 {
        mounts::away(self.now, self.target)
    }
}
