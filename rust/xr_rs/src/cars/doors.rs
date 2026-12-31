//! The doors of a car: `CCar::SDoor`. A door hangs on a joint of the physics, or is only painted on;
//! then everybody can get in and out where it is.

use crate::math::{Matrix, Obb, Vec2, Vec3, PI};

/// `DoorHit`: a hard blow opens all doors.
pub fn springs_open(power: f32, is_strike: bool) -> bool {
    is_strike && power > 20.0
}

// ---- how a door is made --------------------------------------------------------------------

/// Where most of something is that reaches from `low` to `high`
fn sign(reach: Vec2) -> f32 {
    if reach.y > -reach.x {
        1.0
    } else {
        -1.0
    }
}

/// `Init`: which way a door stretches from its joint
pub struct Shape {
    /// Away from the axis, in the door
    pub dir: Vec3,
    /// Out of the plane of the door, in the world, and where the door is along that
    pub across: Vec3,
    pub across_at: f32,
}

impl Shape {
    /// `axis`: of the joint, in the world. `reach`: how far the door reaches from the joint along its own three directions, down and up
    pub fn new(door: &Matrix, axis: Vec3, reach: [Vec2; 3]) -> Shape {
        let own = door.invert().transform_dir(axis);
        // An axis that points down counts as short. That is wrong, and kept.
        let sides = if own.x > own.y {
            if own.x > own.z {
                [1, 2]
            } else {
                [1, 0]
            }
        } else if own.y > own.z {
            [0, 2]
        } else {
            [1, 0]
        };
        let size = |side: usize| reach[side].y - reach[side].x;
        let side = if size(sides[1]) > size(sides[0]) { sides[1] } else { sides[0] };
        let mut dir = [0.0; 3];
        dir[side] = sign(reach[side]);
        let dir = Vec3::new(dir[0], dir[1], dir[2]);
        let across = door.transform_dir(dir).cross(axis).normalize();
        Shape { dir, across, across_at: door.c.dot(across) }
    }
}

// ---- opening and closing -------------------------------------------------------------------

/// `eState`, as it is in saves
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Opening,
    Closing,
    Opened,
    Closed,
    Broken,
}

impl State {
    pub fn from_save(state: u8) -> State {
        match state {
            0 => State::Opening,
            1 => State::Closing,
            2 => State::Opened,
            3 => State::Closed,
            _ => State::Broken,
        }
    }
}

/// What is done to a door. `XrRsCar::Deed`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Open,
    Close,
    /// The other way, also while it moves
    Use,
    /// The other way, but not while it moves
    Switch,
    /// Time passes.
    Wait,
    Break,
}

/// How its joint moves then
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Follows {
    Nothing,
    /// It only holds.
    Hold,
    /// It also wakes up.
    Push,
}

/// What follows, in this order
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    pub state: State,
    /// It is open from now on.
    pub settles: bool,
    /// It comes loose from the car,
    pub comes_loose: bool,
    /// is watched from now on,
    pub is_watched: bool,
    /// becomes one with the car,
    pub locks: bool,
    /// is moved,
    pub follows: Follows,
    pub force: f32,
    pub speed: f32,
    /// and is not watched any more.
    pub is_left: bool,
}

/// How far a door opens and what it takes to move it
#[derive(Clone, Copy, Debug, Default)]
pub struct Swing {
    /// 1 if the angle gets larger when it opens, or -1
    pub opens: f32,
    pub opened: f32,
    pub closed: f32,
    pub torque: f32,
}

/// Milliseconds until a door that has opened swings freely
const SETTLES: u32 = 1000;
/// `a_vel`: how fast it is moved
const SPEED: f32 = PI;

impl Swing {
    /// `Init`. `car`: how far the car reaches from the door, along [`Shape::across`]. `limits`: of the joint. `arm`: how far most of it
    /// is from its place
    pub fn new(car: Vec2, limits: Vec2, arm: f32, mass: f32, torque_factor: f32) -> Swing {
        let opens = -sign(car);
        let (opened, closed) =
            if opens > 0.0 { (limits.y - limits.y / 4.0, limits.x) } else { (limits.x + 2.0 * PI / 180.0, limits.y - 2.0 * PI / 180.0) };
        Swing { opens, opened, closed, torque: arm * mass * torque_factor * 10.0 }
    }

    /// `Open`, `Close`, `Use`, `Switch`, `Update` and `Break`. `hangs`: it is on a joint. `open_for`: milliseconds
    pub fn turn(&self, what: What, state: State, hangs: bool, angle: f32, open_for: u32) -> Turn {
        let mut turn = Turn {
            state,
            settles: false,
            comes_loose: false,
            is_watched: false,
            locks: false,
            follows: Follows::Nothing,
            force: 0.0,
            speed: 0.0,
            is_left: false,
        };
        match (what, state) {
            (What::Open, _) | (What::Use, State::Closed | State::Closing) | (What::Switch, State::Closed) => self.open(&mut turn, hangs),
            (What::Close, _) | (What::Use, State::Opened | State::Opening) | (What::Switch, State::Opened) => self.close(&mut turn, hangs),
            (What::Wait, _) => self.wait(&mut turn, angle, open_for),
            (What::Break, _) => {
                match state {
                    State::Closed => turn.comes_loose = true,
                    State::Opened | State::Closing | State::Opening => {
                        turn.push(Follows::Push, self.torque / 10.0, 0.0 * self.opens);
                        turn.is_left = state != State::Opening;
                    }
                    State::Broken => {}
                }
                turn.state = State::Broken;
            }
            _ => {}
        }
        turn
    }

    fn open(&self, turn: &mut Turn, hangs: bool) {
        if !hangs {
            turn.state = State::Opened;
            return;
        }
        if turn.state == State::Closed {
            (turn.comes_loose, turn.is_watched) = (true, true);
        }
        if matches!(turn.state, State::Closed | State::Closing) {
            turn.state = State::Opening;
            turn.push(Follows::Push, self.torque, SPEED * self.opens);
        }
    }

    fn close(&self, turn: &mut Turn, hangs: bool) {
        if !hangs {
            turn.state = State::Closed;
            return;
        }
        turn.is_watched = turn.state == State::Opened;
        if matches!(turn.state, State::Opened | State::Opening) {
            turn.state = State::Closing;
            turn.push(Follows::Push, self.torque, -SPEED * self.opens);
        }
    }

    fn wait(&self, turn: &mut Turn, angle: f32, open_for: u32) {
        let angle = self.opens * angle;
        match turn.state {
            State::Closing if self.opens * self.closed > angle => {
                turn.state = State::Closed;
                turn.locks = true;
            }
            State::Opening if self.opens * self.opened < angle => {
                turn.push(Follows::Hold, self.torque, 0.0);
                turn.settles = true;
                turn.state = State::Opened;
            }
            State::Opened if open_for > SETTLES => {
                turn.push(Follows::Push, self.torque / 5.0, SPEED * self.opens);
                turn.is_left = true;
            }
            _ => {}
        }
    }
}

impl Turn {
    fn push(&mut self, how: Follows, force: f32, speed: f32) {
        (self.follows, self.force, self.speed) = (how, force, speed);
    }
}

/// `Break`: the joint of a broken door is bent, weak, and does not shut any more.
pub struct Bent {
    pub axis: Vec3,
    /// Spring and damping, of the joint and of its axis
    pub joint: Vec2,
    pub hinge: Vec2,
    pub limits: Vec2,
}

impl Bent {
    /// `opens`: as in [`Swing`]
    pub fn bend(&mut self, opens: f32) {
        self.axis = self.axis.add_s(0.1).normalize();
        self.joint = Vec2::new(self.joint.x / 30.0, self.joint.y * 8.0);
        self.hinge = Vec2::new(self.hinge.x / 20.0, self.hinge.y * 8.0);
        if opens > 0.0 {
            self.limits.x += PI / 4.0;
        } else {
            self.limits.y -= PI / 4.0;
        }
    }
}

// ---- getting in and out --------------------------------------------------------------------

/// A door on a joint, and somebody at `pos` who looks to `dir`. First [`Hanging::new`] says how far the door has to be measured.
pub struct Hanging {
    car: Matrix,
    /// Of the car's body, in the car
    root: Matrix,
    /// The closed door in the car
    closed: Matrix,
    /// The joint, in the world
    pub axis: Vec3,
    anchor: Vec3,
    /// Where the door points to, now and when it is closed, and from where to measure it
    pub open_dir: Vec3,
    closed_dir: Vec3,
    pub open_at: f32,
    pub axis_at: f32,
    /// How far it reaches along `open_dir` and along `axis`
    pub reach: Vec2,
    pub height: Vec2,
}

/// Whether `at` is inside of something that is at `center` and reaches so far
fn is_within(at: f32, center: f32, reach: Vec2) -> bool {
    center + reach.y > at && center + reach.x < at
}

impl Hanging {
    /// `dir_in_door`: [`Shape::dir`]. `is_area`: only for [`Hanging::is_in_area`], which measures in another way
    #[allow(clippy::too_many_arguments)]
    pub fn new(car: &Matrix, root: &Matrix, door: &Matrix, closed: &Matrix, dir_in_door: Vec3, axis: Vec3, anchor: Vec3, is_area: bool) -> Self {
        let open_dir = door.transform_dir(dir_in_door).normalize();
        let (closed_dir, open_at, axis) = if is_area {
            (car.mul(closed).transform_dir(dir_in_door).normalize(), open_dir.dot(door.c), axis)
        } else {
            (car.transform_dir(closed.transform_dir(dir_in_door)).normalize(), anchor.dot(open_dir), axis.normalize())
        };
        let none = Vec2::new(0.0, 0.0);
        let axis_at = axis.dot(anchor);
        Self { car: *car, root: *root, closed: *closed, axis, anchor, open_dir, closed_dir, open_at, axis_at, reach: none, height: none }
    }

    /// `IsInArea`: whether they stand in the angle between the open and the closed door
    pub fn is_in_area(&self, pos: Vec3) -> bool {
        let sign = sign(self.reach);
        let from_door = pos.sub(self.car.mul(&self.closed).c);
        let length = if sign > 0.0 { self.reach.y } else { -self.reach.x };
        let along = |dir: Vec3| {
            let at = from_door.dot(dir) * sign;
            at < length && at > 0.0
        };
        let side = |dir: Vec3| from_door.dot(self.axis.cross(dir));
        along(self.closed_dir) && along(self.open_dir) && side(self.closed_dir) * side(self.open_dir) < 0.0
    }

    /// `TestPass`: whether they look through the door
    pub fn goes_through(&self, pos: Vec3, dir: Vec3) -> bool {
        let across = self.axis.cross(self.closed_dir);
        let way = dir.mul(-pos.sub(self.anchor).dot(across) / dir.dot(across));
        // The door is behind them
        if way.dot(dir) < 0.0 {
            return false;
        }
        let point = pos.add(way);
        is_within(point.dot(self.closed_dir), self.anchor.dot(self.closed_dir), self.reach)
            && is_within(point.dot(self.axis), self.axis_at, self.height)
    }

    /// `GetExitPosition`: below the door and as far from the joint as the door is long, half way between open and closed
    pub fn way_out(&self) -> Vec3 {
        let down = if self.axis.dot(self.root.mul(&self.car).j) > 0.0 { self.height.x } else { self.height.y };
        let out = if sign(self.reach) > 0.0 { self.reach.y } else { self.reach.x };
        let between = self.closed_dir.add(self.open_dir).normalize();
        self.anchor.add(self.axis.mul(down)).add(between.mul(out))
    }
}

/// The same for a door that is only painted on, or has fallen off: there is only its bone.
pub struct Painted {
    pub car: Matrix,
    /// The middle of the car.
    pub center: Vec3,
    /// The bone in the car, and the box around what belongs to it.
    pub bone: Matrix,
    pub shape: Obb,
}

impl Painted {
    fn door(&self) -> Matrix {
        self.car.mul(&self.bone)
    }

    /// `IsFront`: whether the door is on their side of the car
    pub fn is_in_front(&self, pos: Vec3, dir: Vec3) -> bool {
        let door = self.door().c;
        let side = if self.car.i.dot(dir) < 0.0 { self.car.i.neg() } else { self.car.i };
        let (to_door, to_center) = (door.sub(pos), self.center.sub(pos));
        to_center.dot(side) > to_door.dot(side) && door.sub(self.center).dot(side).abs() < to_center.dot(side)
    }

    /// Also not too far from the side of the car
    pub fn is_in_area(&self, pos: Vec3, dir: Vec3) -> bool {
        let across = |v: Vec3| v.dot(self.car.i).abs();
        self.is_in_front(pos, dir) && 2.0 * across(self.door().c.sub(self.center)) > across(self.center.sub(pos))
    }

    pub fn goes_through(&self, pos: Vec3, dir: Vec3) -> bool {
        self.door().c.sub(pos).dot(dir) > 0.0
    }

    pub fn way_out(&self) -> Vec3 {
        let at = self.door().mul_43(&self.shape.xform());
        let half = self.shape.halfsize;
        let sides = [(at.i, half.x), (at.j, half.y), (at.k, half.z)];
        // Down by the side that is most upright
        let up = sides.map(|(side, _)| side.y.abs());
        let (side, length) = sides[if up[0] > up[1] {
            if up[0] > up[2] {
                0
            } else {
                2
            }
        } else if up[1] > up[2] {
            1
        } else {
            2
        }];
        let down = side.mul(length * if side.y < 0.0 { -1.0 } else { 1.0 });
        // And out through the thinnest one
        let (side, length) = sides[if half.x < half.y {
            if half.x < half.z {
                0
            } else {
                2
            }
        } else if half.y < half.z {
            1
        } else {
            2
        }];
        let mut out = side.mul(length);
        let from_car = at.c.sub(self.car.c);
        if out.dot(Vec3::new(from_car.x, 0.0, from_car.z)) < 0.0 {
            out = out.neg();
        }
        at.c.sub(down).add(out.mul(3.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(state: State, what: What) -> Turn {
        Swing { opens: 1.0, opened: 1.0, closed: 0.0, torque: 10.0 }.turn(what, state, true, 1.2, 500)
    }

    #[test]
    fn opens_and_closes() {
        let t = turn(State::Closed, What::Open);
        assert_eq!((t.state, t.follows, t.speed), (State::Opening, Follows::Push, PI));
        assert!(t.comes_loose && t.is_watched && !t.is_left);
        let t = turn(State::Opening, What::Wait);
        assert_eq!((t.state, t.follows, t.settles), (State::Opened, Follows::Hold, true));
        assert_eq!(turn(State::Opened, What::Wait).follows, Follows::Nothing);
        assert_eq!((turn(State::Opening, What::Use).state, turn(State::Opening, What::Switch).state), (State::Closing, State::Opening));
        for (state, what) in [(State::Closed, What::Break), (State::Broken, What::Use), (State::Broken, What::Close)] {
            assert_eq!(turn(state, what).state, State::Broken);
        }
    }

    #[test]
    fn stretches_from_its_joint() {
        let reach = [Vec2::new(-0.05, 0.05), Vec2::new(-0.5, 0.5), Vec2::new(-1.0, 0.1)];
        let s = Shape::new(&Matrix::IDENTITY, Vec3::new(0.0, 1.0, 0.0), reach);
        assert_eq!((s.dir, s.across), (Vec3::new(0.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0)));
    }
}
