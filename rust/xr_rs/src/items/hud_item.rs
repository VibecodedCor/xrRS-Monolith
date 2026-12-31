//! An item in the player's hands in a frame: where its barrel points and what is before it, how it gives way to walls, how the
//! hands sway with it, and the motion that it begins. From `CHudItem` (`src/xrGame/HudItem.cpp`) and what `CWeapon`,
//! `CWeaponBinoculars`, `CMissile`, `CPda` and `CCustomDevice` have of their own for that.
//!
//! As in [`super::on_screen`] nothing that is borrowed lives while the game is asked.

use super::hand_calls::Hand;
use crate::things::viewer;
use super::both_hands::{LEFT, RIGHT};
use super::devices::{DeviceKept, DeviceSway};
use super::pda::PdaKept;
use super::hand_calls::Item;
use super::hands_game::{Now, Player};
use super::held::Measures;
use super::held_item::{HeldItem, SCOPE};
use super::in_hands::{GunSway, InHands};
use super::numbers::Numbers;
use super::on_screen::Hands;
use super::thrown::Thrown;
use crate::gear::hands::Sway;
use crate::gear::throws;
use crate::area::{Found, RayDefs};
use crate::object::Object;
use crate::gunplay;
use crate::math::{scalar, Matrix, Vec3, PI};
use crate::player_hud::{self as rules, Aim, NO_PART};
use core::ffi::{c_void, CStr};
use core::ptr::null_mut;

/// `ENearWallMode`: a wall narrows the view of the hands. The other one moves them.
const NARROWS: i32 = 1;
/// `ENearWallTrace`: how far a wall is, as the camera sees it, or as the item does
const BY_CAMERA: i32 = 0;
const BY_ITEM: i32 = 1;
/// The view of the hands is a part of this one, in degrees.
const WHOLE_VIEW: f32 = 83.0;
/// `CDB::OPT_CULL | CDB::OPT_ONLYFIRST`
const FIRST: u32 = 3;
/// Milliseconds of a motion that is none
const NO_LENGTH: u32 = 100;

/// `SPickParam`: a ray and what it has hit
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pick {
    pub start: Vec3,
    pub dir: Vec3,
    pub range: f32,
    flags: u32,
    /// What it can hit
    target: u32,
    object: *mut c_void,
    /// How far it got
    pub hit: f32,
    element: i32,
    /// From the eye
    pub barrel_dist: f32,
    pub barrel: Matrix,
    power: f32,
    pass: u32,
    pub barrel_blocked: bool,
}

impl Pick {
    pub(crate) fn thing(&self) -> Option<Object> {
        Object::new(self.object)
    }
    pub(crate) fn element(&self) -> i32 {
        self.element
    }
    /// `OPT_CULL` and `OPT_ONLYFIRST`
    pub const CULLS: u32 = 1;
    pub const ONLY_FIRST: u32 = 2;

    pub const fn new(flags: u32) -> Pick {
        Pick {
            start: Vec3::ZERO,
            dir: Vec3::ZERO,
            range: 0.0,
            flags,
            target: crate::area::target::OBJECT | crate::area::target::STATIC,
            object: null_mut(),
            hit: 0.0,
            element: 0,
            barrel_dist: 0.0,
            barrel: Matrix::IDENTITY,
            power: 1.0,
            pass: 0,
            barrel_blocked: false,
        }
    }
    /// `CameraPick`: it goes along the camera.
    pub fn along(&mut self, start: Vec3, dir: Vec3, range: f32, camera: Matrix) {
        (self.start, self.dir, self.range, self.barrel) = (start, dir, range, camera);
        (self.barrel_blocked, self.barrel_dist) = (false, 0.0);
    }
    pub fn ray(&self) -> RayDefs {
        RayDefs { start: self.start, dir: self.dir, range: self.range, flags: self.flags, target: self.target }
    }
    pub fn found(&mut self) -> &mut Found {
        // SAFETY: the object, the range and the element lie as in `rq_result`, see below.
        unsafe { &mut *(&raw mut self.object).cast() }
    }
    pub fn object(&self) -> *mut c_void {
        self.object
    }
    /// How much of the view is left, and how much was in its way
    pub fn end(&mut self, clear: f32, pass: u32) {
        (self.power, self.pass) = (clear, pass);
    }
}

/// `XrRsItemKind`
#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Thing,
    Device,
    Pda,
    Missile,
    Gun,
    Binoculars,
}

/// What an item in the hands is like in this frame
pub struct ItemNow {
    kind: Kind,
    /// Which of the places for the hands a gun goes to: [`super::in_hands`]
    place: u32,
    /// [`Numbers`], [`DeviceKept`], [`PdaKept`] or [`Thrown`]
    own: *mut c_void,
    object: Object,
    pub pick: *mut Pick,
    /// Where it is for others
    in_world: *const Matrix,
    /// In the hands on the screen
    is_seen: bool,
    is_players: bool,
    /// The game sees with the eyes of who has it.
    is_viewed: bool,
}

impl ItemNow {
    pub fn of(hand: Hand) -> ItemNow {
        let (kind, place, own) = hand.ways().own(hand);
        let object = hand.object().expect("only a scope is no thing, and that goes with its weapon");
        let is_players = hand.is_players();
        ItemNow {
            kind,
            place,
            own,
            object,
            pick: &raw mut hand.it().pick,
            in_world: object.place_pointer(),
            is_seen: hand.is_in_view(),
            is_players,
            is_viewed: is_players && object.parent() == viewer(),
        }
    }

    pub fn numbers<'a>(&self) -> Option<&'a Numbers> {
        // SAFETY: it is a base of the weapon.
        matches!(self.kind, Kind::Gun | Kind::Binoculars).then(|| unsafe { &*self.own.cast() })
    }
}

/// `XrRsHandsView`: how the player and the camera look
#[repr(C)]
pub struct View {
    pub(super) camera: *const Pick,
    pub(super) view: *const Matrix,
    pub(super) view_inverse: *const Matrix,
    pub(super) project_inverse: *const Matrix,
    pub(super) eye: Vec3,
    pub(super) top: Vec3,
    pub(super) right: Vec3,
    pub(super) dir: Vec3,
    pub(super) body: Vec3,
    pub(super) torso_yaw: f32,
    /// The player's own for items without one
    pub(super) fov: f32,
    /// `hud_fov_aim_factor`
    pub(super) aimed_fov: f32,
    pub(super) aspect: f32,
    pub(super) near: f32,
    pub(super) far: f32,
    /// `g_nearwall_trace`
    pub(super) trace: i32,
    pub(super) has_player: bool,
    /// Shots come from the barrel, and go where it points
    pub(super) from_barrel: bool,
    pub(super) along_barrel: bool,
    pub(super) first_person: bool,
    pub(super) free_look: bool,
    /// What others see of the item turns as in the hands.
    pub(super) turns_others: bool,
}

/// `XrRsItemMotion`
#[repr(C)]
pub struct Motion {
    pub state: u32,
    pub speed: f32,
    /// Seconds to cut off its end: what the caller and the console want
    pub ends: [f32; 2],
    pub mix: bool,
    pub mix_item: bool,
    /// From its beginning. Otherwise only the models play it.
    pub whole: bool,
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Pick>() == 136 && offset_of!(Pick, object) == 40 && offset_of!(Pick, barrel) == 60);
    assert!(size_of::<ItemNow>() == 48 && size_of::<View>() == 128 && size_of::<Motion>() == 20);
};

impl View {
    /// `hud_to_world`: things in the hands are drawn as if by another camera.
    fn in_world(&self, m: &Matrix, project: &Matrix) -> Matrix {
        // SAFETY: they are the camera's.
        let (view, project_inverse, view_inverse) = unsafe { (&*self.view, &*self.project_inverse, &*self.view_inverse) };
        let mut at = project.transform_tiny(view.transform_tiny(m.c));
        at.z -= self.near;
        let turned = |v| view_inverse.transform_dir(project_inverse.transform_dir(project.transform_dir(view.transform_dir(v)))).normalize();
        Matrix { i: turned(m.i), j: turned(m.j), k: turned(m.k), c: view_inverse.transform_tiny(project_inverse.transform_tiny(at)), ..*m }
    }
}

// ---- how wide the hands are seen, and walls ----

impl InHands {
    /// `GetBaseHudFov`
    fn own_fov(&self, usual: f32) -> f32 {
        (if self.base_fov != 0.0 { self.base_fov } else { usual }) + self.fov_more
    }

    /// `GetTargetHudFov`
    fn wanted_fov(&self, wall: i32, v: &View, gun: Option<&Numbers>) -> f32 {
        let own = self.own_fov(v.fov);
        let fov = if wall == NARROWS { own - self.wall_fov * self.wall } else { own };
        gun.map_or(fov, |gun| {
            let factor = if v.aimed_fov > 0.0 { v.aimed_fov * gun.aimed_hud_fov } else { 1.0 };
            gunplay::view(fov, gun.zoom.on, gun.zoom.raised, factor)
        })
    }

    /// `GetTargetNearWallOffset`
    fn wanted_offset(&self, v: &View, gun: Option<&Numbers>) -> f32 {
        let fov = self.own_fov(v.fov);
        let offset = match v.trace {
            BY_ITEM => self.wall * fov,
            BY_CAMERA => self.wall * (self.wall_farthest - self.wall_nearest) * fov,
            _ => 0.0,
        };
        gun.map_or(offset, |gun| gunplay::wall(offset, gun.wall_range, gun.zoom.raised))
    }
}

/// Of the smoothed times of a frame: guns have one, other things another.
#[derive(Clone, Copy, Default)]
pub struct Smooth(Option<f32>);

impl Smooth {
    fn next(&mut self, dt: f32) -> f32 {
        *self.0.insert(scalar::inertion(self.0.unwrap_or(dt), dt, 0.8))
    }
}

// SAFETY of all of these: as in `on_screen`. An item in the hands and its owner are there as long as anything here runs.
impl Hands {
    /// Of a hand. Its state is a base of its owner, which uses it, too, but not in these moments.
    fn in_hand(self, hand: usize) -> Option<(*mut HeldItem, *mut InHands, Item)> {
        let item = self.seen().items[hand];
        (!item.is_null()).then(|| unsafe { (item, (*item).state, (*item).owner) })
    }

    /// `CHudItem::OnFrame`
    pub fn item_frame(self, hand: usize) {
        let Some((_, state, owner)) = self.in_hand(hand) else { return };
        let game = self.game();
        self.look_along(hand);
        let (now, view, wall) = (game.item(owner), game.view(), game.now());
        unsafe {
            if wall.wall != 0 && now.is_players && now.is_viewed {
                let s = &mut *state;
                let span = s.wall_farthest - s.wall_nearest;
                s.wall = match view.trace {
                    BY_CAMERA => rules::near_wall(false, (*view.camera).hit, s.wall_nearest, s.wall_farthest, span),
                    BY_ITEM => rules::near_wall(true, (*now.pick).hit, 0.0, 0.0, 0.0),
                    _ => s.wall,
                };
            }
            let gun = now.numbers();
            let (fov, offset) = ((*state).wanted_fov(wall.wall, &view, gun), (*state).wanted_offset(&view, gun));
            (*state).approach(fov, offset, wall.dt);
        }
    }

    // ---- where it points ----

    /// `UpdatePick`
    pub fn look_along(self, hand: usize) {
        let Some((item, state, owner)) = self.in_hand(hand) else { return };
        let game = self.game();
        let (now, view) = (game.item(owner), game.view());
        unsafe {
            if view.has_player {
                let own_fov = (*state).own_fov(view.fov);
                self.ray(&*item, &now, &view, own_fov);
            }
            game.pick(now.pick);
            let pick = &mut *now.pick;
            if pick.barrel_blocked {
                pick.hit -= pick.barrel_dist;
            }
        }
    }

    /// `Ray`
    unsafe fn ray(self, item: &HeldItem, now: &ItemNow, v: &View, fov: f32) {
        let game = self.game();
        let mut barrel = unsafe { self.barrel(item, now, v) };
        let shown = barrel;
        if now.is_seen {
            // Without what walls do to the view, so that it is steady
            let project = Matrix::projection(fov * WHOLE_VIEW * PI / 180.0, v.aspect, v.near, v.far);
            barrel = v.in_world(&barrel, &project);
        }
        let eye = if !now.is_seen && v.from_barrel { game.head() } else { v.eye };
        let target = unsafe { (*now.pick).target };
        let sight = rules::sight(&barrel, eye, v.eye, now.is_seen, |start, dir, range| {
            let mut pick = Pick { start, dir, range, flags: FIRST, target, ..Pick::NONE };
            let hits = game.pick(&mut pick);
            (pick.hit, hits)
        });
        let to = unsafe { &mut *now.pick };
        to.barrel = shown;
        (to.start, to.dir) = (sight.start, sight.dir);
        (to.barrel_dist, to.barrel_blocked) = (sight.barrel_dist, sight.barrel_blocked);
        to.range = if sight.barrel_blocked { sight.range } else { v.far };
    }

    /// `RayTransform`
    unsafe fn barrel(self, item: &HeldItem, now: &ItemNow, v: &View) -> Matrix {
        let bone = |bone: u16| unsafe { *(self.models().place)(item.model, bone) };
        let camera = unsafe { &*v.camera };
        let aim = Aim {
            start: camera.start,
            dir: camera.dir,
            range: camera.range,
            body: v.body,
            view: unsafe { *v.view },
            view_inverse: unsafe { *v.view_inverse },
            torso_yaw: v.torso_yaw,
            from_barrel: v.from_barrel,
            along_barrel: v.along_barrel,
            first_person: v.from_barrel || v.first_person,
            free_look: !v.along_barrel && v.free_look,
        };
        let mut m = match now.kind {
            Kind::Missile => {
                let thrown = unsafe { &*now.own.cast::<Thrown>() };
                return throws::aim(&aim.view_inverse, thrown.point, thrown.aim);
            }
            Kind::Gun => unsafe { self.muzzle(item, now, v, bone) },
            _ => item.place.mul_43(&bone(0)),
        };
        aim.turn(&mut m);
        match now.kind {
            Kind::Binoculars => (m.i, m.j, m.k) = (v.top, v.right, v.dir),
            Kind::Pda => (m.i, m.j, m.k) = (v.right, v.top, v.dir),
            _ => {}
        }
        m
    }

    /// Where shots come from, in the hands or for others
    unsafe fn muzzle(self, item: &HeldItem, now: &ItemNow, v: &View, bone: impl Fn(u16) -> Matrix) -> Matrix {
        if now.is_seen {
            let m = &item.measures;
            return item.place.mul_43(&bone(m.fire_bone)).mul_43(&Matrix::translate(m.fire_point));
        }
        let place = unsafe { *now.in_world };
        let turned = if v.turns_others {
            let ((h, p, _), (_, _, b)) = (item.place.hpb(), place.hpb());
            Matrix { c: place.c, ..Matrix::from_hpb(h, p, b) }
        } else {
            // As the hands are turned: scripts aim that way.
            let hands = unsafe { *v.view }.mul_43(&self.seen().place[RIGHT]);
            place.mul_43(&Matrix { c: Vec3::ZERO, ..hands })
        };
        let point = now.numbers().map_or([0.0; 3], |gun| gun.fire_point);
        turned.mul_43(&Matrix::translate(unsafe { crate::solids::scaled_point(now.object, point.into()) }))
    }

    // ---- how the hands sway with it ----

    /// `UpdateHudAdditional`
    pub(super) fn item_sways(self, hand: usize, p: &Player, frame: &Now) {
        let Some((item, state, owner)) = self.in_hand(hand) else { return };
        let game = self.game();
        let mut now = game.item(owner);
        if !now.is_players {
            return;
        }
        match now.kind {
            Kind::Gun | Kind::Binoculars if p.safe && now.numbers().is_some_and(|gun| gun.zoom.on) => {
                game.looks_away(owner);
                now = game.item(owner);
            }
            Kind::Pda if matches!(p.free_look, 1 | 2) || u32::from(self.seen().script_part) != NO_PART => game.looks_away(owner),
            _ => {}
        }
        let sways = self.may_sway();
        let scope = self.seen().items[SCOPE];
        let hands = self.seen();
        // SAFETY: from here on nobody is asked.
        let (measures, state) = unsafe { (&(*item).measures, &mut *state) };
        let tool = hands.tool.on.then_some(&hands.tool.offsets);
        let device = DeviceSway { item: measures, tool, dt: frame.dt, yaw: p.yaw_speed, pitch: p.pitch_speed, walks: p.walks, leans: p.free_look == 0, sways };
        let to = &mut hands.base[hand];
        let is_free = match now.kind {
            Kind::Gun | Kind::Binoculars => {
                let sway = GunSway {
                    item: measures,
                    scope: unsafe { scope.as_ref() }.map(|scope| &scope.measures),
                    tool,
                    tool_scale: hands.tool.scale,
                    place: now.place,
                    dt: frame.dt,
                    time: self.all().smooth[1].next(frame.dt),
                    yaw: p.yaw_speed,
                    pitch: p.pitch_speed,
                    walks: p.walks,
                    aims: p.aims,
                    sways,
                    eased: frame.eased,
                };
                state.place_gun(unsafe { &mut *now.own.cast() }, &sway, to);
                false
            }
            Kind::Device => unsafe { &mut *now.own.cast::<DeviceKept>() }.place(state, &device, to),
            Kind::Pda => unsafe { &mut *now.own.cast::<PdaKept>() }.place(state, &device, to),
            Kind::Thing | Kind::Missile => {
                if sways {
                    let time = self.all().smooth[0].next(frame.dt);
                    state.place_thing(measures, p, time, to);
                }
                false
            }
        };
        // Not before it is there, so that nobody waits for longer
        if is_free && state.is_pending() {
            state.set_pending(false);
        }
    }

    // ---- motions ----

    /// `PlayHUDMotion`: how many milliseconds it takes. If it is not the whole of it, whether it stops at its end.
    /// `definition` stays as it is if there is no such motion. `item` is null for one that is not on the screen.
    pub unsafe fn item_plays(self, state: *mut InHands, item: *const HeldItem, section: &CStr, name: &CStr, how: &Motion, definition: &mut *const c_void) -> u32 {
        let mut speed = how.speed;
        let mut variant = 0;
        // SAFETY: the caller has the state, and what is played here may come back to it.
        unsafe {
            if let Some(item) = item.as_ref() {
                let begun = item.play(self, name, how.mix, how.mix_item, speed);
                if !begun.definition.is_null() {
                    *definition = begun.definition;
                }
                (variant, speed) = (begun.variant, begun.speed);
            }
            (*state).variant = variant;
            (*state).clock.speed = speed;
            let stops = self.stops(section, name);
            if !how.whole {
                return stops.into();
            }
            (*state).stops = stops;
            let (millis, found) = self.length_of(section, name, variant, true);
            if !found.is_null() {
                *definition = found;
            }
            // The last one that is given counts.
            let mut ends = [how.ends[0], 0.0, how.ends[1]];
            if let (true, Some(item)) = (stops && speed > 0.0, item.as_ref()) {
                ends[1] = item.motion(self, name).end();
            }
            (*state).begin(how.state, millis, ends)
        }
    }

    /// `HudAnimationExist`. `definition` is that of the motion for one that is not on the screen.
    pub fn item_has(self, item: Option<&HeldItem>, section: &CStr, name: &CStr, definition: &mut *const c_void) -> bool {
        if let Some(item) = item {
            return item.has_motion(self, name);
        }
        let (millis, found) = self.length_of(section, name, 0, false);
        if !found.is_null() {
            *definition = found;
        }
        millis > NO_LENGTH
    }

    /// `render_item_3d_ui`: where the screen of an item is
    pub fn screen_of(self, item: &HeldItem, bone: &CStr) -> Matrix {
        let m = self.models();
        let bone = unsafe { *(m.place)(item.model, (m.bone)(item.model, bone.as_ptr())) };
        let tool = &self.seen().tool;
        let [at, turn] = tool.screen;
        let own = if tool.on { Matrix { c: at, ..Matrix::from_hpb(turn.x, turn.y, turn.z) } } else { item.state().screen };
        item.place.mul(&bone).mul_43(&own)
    }
}

impl InHands {
    /// `CHudItem::UpdateHudAdditional`: it is never raised to the eyes.
    fn place_thing(&mut self, item: &Measures, p: &Player, time: f32, hand: &mut Matrix) {
        let mut sway = Sway {
            time,
            yaw: p.yaw_speed,
            pitch: p.pitch_speed,
            walks: p.walks,
            leans: (p.free_look == 0) as u32,
            hip_only: 1,
            turning: self.turning,
            walking: self.walking,
            side: self.side,
            up: self.up,
            hand: *hand,
            ..Sway::of(item)
        };
        sway.decide();
        (self.turning, self.walking, self.side, self.up) = (sway.turning, sway.walking, sway.side, sway.up);
        *hand = sway.hand;
    }
}

impl Pick {
    const NONE: Pick = Pick {
        start: Vec3::ZERO,
        dir: Vec3::ZERO,
        range: 0.0,
        flags: 0,
        target: 0,
        object: null_mut(),
        hit: 0.0,
        element: 0,
        barrel_dist: 0.0,
        barrel: Matrix::IDENTITY,
        power: 1.0,
        pass: 0,
        barrel_blocked: false,
    };
}

const _: () = assert!(RIGHT == 0 && LEFT == 1);
