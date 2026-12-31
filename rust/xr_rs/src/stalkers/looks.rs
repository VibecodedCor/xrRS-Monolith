//! Where a stalker looks and how he turns there: `CSightManager` with its actions. The rules for one look or turn are in
//! [`rules::sight`](crate::rules::sight), what is here keeps what a stalker looks at and turns his bones.
//!
//! His body and head belong to his movement, so they come with every call that needs them ([`CHost`]).
//!
//! Nothing is borrowed while the game is asked.

use super::fighter::{Fighter, Setting};
use super::smart_covers::Name;
use crate::game_settings;
use crate::math::scalar::{is_zero, similar};
use crate::math::{angle, crt, Matrix, Vec3, EPS, EPS_L, EPS_S, PI, PI_DIV_2, PI_DIV_4, PI_DIV_8};
use crate::navigation::ffi::{with, CLevel};
use crate::navigation::journey::Journey;
use crate::navigation::level_graph::LevelGraph;
use crate::npc_memory::{Fields, Moments, Object};
use crate::rules::sight::{self, Ask as SightAsk, Bend, FireLook, Gaze, LookOver, Speeds, Turn};
use crate::rules::Game;
use crate::stop::if_thrown;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;

/// What the game is asked, or has to do. "Object" is the address of one, 0 is the stalker himself. A place to write
/// the answer to is an address too, and floats are answered as their bits.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    // ---- himself ----
    /// Does an animation move him?
    IsMoved,
    /// Is there one that could?
    HasMover,
    /// Does that one go over into another one now?
    IsMoverBlending,
    /// Does what he sits in turn him?
    IsHeld,
    /// How wide his view is, in degrees.
    FieldOfView,
    HasWeapon,
    IsArmed,
    CanKillEnemy,
    CanKillMember,

    // ---- somebody or something ----
    /// (object) What it is, see [`kind`].
    Kind,
    /// (object, `Vec3`)
    Center,
    /// (object) Finds out again how large it is.
    Measure,
    /// (object, `Vec3`) Where its head is.
    Head,
    /// (object, `Vec3`) Where the eyes of the player are.
    FirstEye,
    /// (object, `Vec3`) From where the player sees now.
    ActiveEye,
    /// (object, `Vec3`) The bone that a script wants him to aim at, if there is one.
    AimBone,
    /// (object) Is it in view now?
    IsInView,
    /// (object, `Vec3`) A point of it that is visible.
    VisiblePoint,

    // ---- bones and chance ----
    /// Bones are where the animation has them from now on. Answers whether [`Ask::Aim`] is to turn them at once.
    LetBonesGo,
    /// ([`Aim`]) How the bones have to turn to aim at something. After that they do.
    Aim,
    /// (from, to) A random number.
    Random,
}

/// What [`Ask::Kind`] answers.
pub mod kind {
    pub const ACTOR: u32 = 1;
    pub const STALKER: u32 = 2;
    pub const ENTITY: u32 = 4;
    pub const ALIVE: u32 = 8;
    /// The player sees with the eyes of his body.
    pub const FIRST_EYE: u32 = 16;
    /// It wants others to aim at its center.
    pub const AIMED_AT_CENTER: u32 = 32;
}

#[repr(C)]
pub struct Aim {
    pub target: Vec3,
    /// With the head, not the weapon.
    pub with_head: u32,
    pub at_start: u32,
    /// Spine, shoulders, head.
    pub turned: [Matrix; 3],
}

/// The game and the stalker, for one call.
#[repr(C)]
pub struct CHost {
    pub(super) ctx: *mut c_void,
    pub(super) ask: unsafe extern "C" fn(ctx: *mut c_void, what: Ask, a: u64, b: u64) -> u64,
    /// `Device.dwTimeGlobal`
    pub(super) now: u32,
    /// Something was thrown, and nothing more is to be asked.
    pub(super) thrown: Cell<i32>,
    pub(super) body: *const Cell<Turn>,
    pub(super) head: *const Cell<Turn>,
    pub(super) form: *const Cell<Matrix>,
    pub(super) eye: *const Cell<Vec3>,
    pub(super) own: Object,
    pub(super) fields: *const Fields,
    pub(super) fighter: *const Fighter,
    pub(super) journey: *const Journey,
    pub(super) level: *const CLevel,
    /// The place in the level where he is
    pub(super) cell: u32,
    /// How far the clock of the server is ahead of the one that objects note their places with
    pub(super) server_ahead: u32,
}

#[derive(Clone, Copy)]
pub struct World<'a>(&'a CHost);

impl<'a> World<'a> {
    /// # Safety
    /// All that the host points to is there.
    pub unsafe fn new(host: *const CHost) -> Self {
        World(&*host)
    }

    fn ask(self, what: Ask, a: u64, b: u64) -> u64 {
        // SAFETY: as promised to new()
        let answer = unsafe { (self.0.ask)(self.0.ctx, what, a, b) };
        if_thrown(self.0.thrown.get() != 0);
        answer
    }

    fn is(self, what: Ask) -> bool {
        self.ask(what, 0, 0) != 0
    }

    fn float(self, what: Ask) -> f32 {
        f32::from_bits(self.ask(what, 0, 0) as u32)
    }

    fn kind(self, object: Object) -> u32 {
        self.ask(Ask::Kind, object as u64, 0) as u32
    }

    /// Something about an object, if there is an answer.
    fn find<T: Default>(self, what: Ask, object: Object) -> Option<T> {
        let mut out = T::default();
        (self.ask(what, object as u64, &raw mut out as u64) != 0).then_some(out)
    }

    fn place(self, what: Ask, object: Object) -> Vec3 {
        self.find(what, object).unwrap_or_default()
    }

    fn fields(self) -> &'a Fields {
        // SAFETY: as promised to new()
        unsafe { &*self.0.fields }
    }

    fn position(self, object: Object) -> Vec3 {
        self.fields().place(if object == 0 { self.0.own } else { object })
    }

    /// Where it was the last few times, the newest being the last
    fn moments(self, object: Object) -> Moments {
        self.fields().moments(object)
    }

    fn journey(self) -> &'a Journey {
        // SAFETY: as promised to new()
        unsafe { &*self.0.journey }
    }

    /// What a script or the console says
    fn setting(self, which: Setting, otherwise: f32) -> f32 {
        // SAFETY: as promised to new()
        let value = f32::from_bits(unsafe { &*self.0.fighter }.get(which));
        if value < 0.0 { otherwise } else { value }
    }

    /// The piece of the path that he is on, if there is one
    fn way(self) -> Option<[Vec3; 2]> {
        let way = self.journey().smooth();
        let at = way.at() as usize;
        Some([way.points().get(at)?.position, way.points().get(at + 1)?.position])
    }

    fn level<T>(self, f: impl FnOnce(&LevelGraph) -> T) -> T {
        // SAFETY: as promised to new()
        unsafe { with(self.0.level, f) }
    }

    /// The place next to him that the path leads to
    fn next_cell(self) -> Option<u32> {
        let [_, to] = self.way()?;
        self.level(|level| {
            let here = level.vertex(self.0.cell);
            (0..4).map(|i| here.link(i)).find(|&next| level.valid(next) && level.inside(next, to))
        })
    }

    fn head(self) -> &'a Cell<Turn> {
        // SAFETY: as promised to new()
        unsafe { &*self.0.head }
    }

    fn body(self) -> &'a Cell<Turn> {
        // SAFETY: as promised to new()
        unsafe { &*self.0.body }
    }

    fn form(self) -> &'a Cell<Matrix> {
        // SAFETY: as promised to new()
        unsafe { &*self.0.form }
    }

    fn eye(self) -> Vec3 {
        // SAFETY: as promised to new()
        unsafe { &*self.0.eye }.get()
    }

    fn gaze(self) -> Gaze {
        Gaze { body: self.body().get(), head: self.head().get() }
    }

    fn set_gaze(self, gaze: Gaze) {
        self.body().set(gaze.body);
        self.head().set(gaze.head);
    }

    /// Where the head is to turn.
    fn turn_head(self, yaw: f32, pitch: f32) {
        let mut head = self.head().get();
        (head.target.yaw, head.target.pitch) = (yaw, pitch);
        self.head().set(head);
    }

    fn is_reached(self) -> bool {
        is_reached(&self.head().get())
    }
}

/// `CSightAction::target_reached`
pub(super) fn is_reached(head: &Turn) -> bool {
    similar(angle::normalize_signed(head.target.yaw), angle::normalize_signed(head.current.yaw), EPS)
}

/// `SightManager::ESightType`
#[allow(dead_code)]
pub(super) mod sort {
    pub const CURRENT_DIRECTION: u32 = 0;
    pub const PATH_DIRECTION: u32 = 1;
    pub const DIRECTION: u32 = 2;
    pub const POSITION: u32 = 3;
    pub const OBJECT: u32 = 4;
    pub const COVER: u32 = 5;
    pub const SEARCH: u32 = 6;
    pub const COVER_LOOK_OVER: u32 = 8;
    pub const FIRE_OBJECT: u32 = 9;
    pub const FIRE_POSITION: u32 = 10;
    pub const ANIMATION_DIRECTION: u32 = 11;
}

/// `CSightAction`, as C++ describes it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Look {
    sort: u32,
    /// The direction or place.
    vector: Vec3,
    /// The body aims there too.
    uses_torso: bool,
    /// Minds the cover at the next place of the path.
    minds_path: bool,
    stays_level: bool,
    object: Object,
}

impl Look {
    pub(crate) fn new(sort: u32, vector: Vec3, object: Object, uses_torso: bool, minds_path: bool) -> Self {
        Look { sort, vector, uses_torso, minds_path, stays_level: false, object }
    }

    /// `no_pitch`
    pub(crate) fn level(self, stays_level: bool) -> Self {
        Look { stays_level, ..self }
    }

    pub(crate) fn sort(&self) -> u32 {
        self.sort
    }
    pub(crate) fn vector(&self) -> Vec3 {
        self.vector
    }
    pub(crate) fn object(&self) -> Object {
        self.object
    }

    /// `CSightAction::operator==`
    fn is_same(&self, other: &Look) -> bool {
        let same_torso = self.uses_torso == other.uses_torso;
        self.sort == other.sort
            && match self.sort {
                sort::CURRENT_DIRECTION | sort::PATH_DIRECTION => same_torso,
                sort::DIRECTION | sort::POSITION => same_torso && self.vector.similar(other.vector, EPS_L),
                sort::OBJECT | sort::FIRE_OBJECT => same_torso && self.object == other.object,
                sort::COVER | sort::SEARCH => same_torso && self.minds_path == other.minds_path,
                // It compared a number there that nothing ever set.
                sort::COVER_LOOK_OVER => false,
                _ => true,
            }
    }
}

/// `CSightControlAction`: one of the looks that he changes between.
#[derive(Clone, Copy)]
struct Chance {
    id: u32,
    look: Look,
    weight: f32,
    /// For how long he keeps to it. It counts from the start of the game, because the original never set when it began.
    lasts: u32,
    over: LookOver,
    fire: FireLook,
}

/// `CSightManager::aiming_type`
const AIM_WITH_WEAPON: u32 = 1;
const AIM_WITH_HEAD: u32 = 2;
/// `CSightManager::animation_frame_type`
const FRAME_START: u32 = 1;

const NO_ID: u32 = u32::MAX;
/// `CSightAction::head_speed` while he looks out of cover
const LOOK_OVER_SPEED: f32 = PI_DIV_8 * 0.5;
/// Head, shoulders, spine of somebody who is not aiming.
const FREE: [f32; 3] = [0.25, 0.25, 0.5];

/// `CSightManager`
#[repr(C)]
pub struct Looks {
    // ---- C++ reads these ----
    /// How his spine, shoulders and head are turned. 
    turned: [Cell<Matrix>; 3],
    enabled: Cell<bool>,
    turning_in_place: Cell<bool>,

    // ---- and not these ----
    max_left: Cell<f32>,
    max_right: Cell<f32>,
    /// Head, shoulders, spine.
    factors: Cell<[f32; 3]>,
    aims_with: Cell<u32>,
    aims_at_start: Cell<bool>,
    chances: RefCell<Vec<Chance>>,
    current: Cell<u32>,
    previous: Cell<u32>,
    is_settled: Cell<bool>,
    /// The animation that aims for him
    pub(super) motion: Cell<Name>,
    /// The bone of others that a script wants him to aim at
    pub(super) aim_bone: Cell<Name>,
}

impl Default for Looks {
    fn default() -> Self {
        Looks {
            turned: [const { Cell::new(Matrix::IDENTITY) }; 3],
            enabled: Cell::new(true),
            turning_in_place: Cell::new(false),
            max_left: Cell::new(PI_DIV_2),
            max_right: Cell::new(PI / 3.0),
            factors: Cell::new(FREE),
            aims_with: Cell::new(0),
            aims_at_start: Cell::new(false),
            chances: RefCell::default(),
            current: Cell::new(NO_ID),
            previous: Cell::new(NO_ID),
            is_settled: Cell::new(false),
            motion: Cell::new(Name::NONE),
            aim_bone: Cell::new(Name::NONE),
        }
    }
}

impl Looks {
    /// `reinit`. What the bones aim with stays.
    pub fn reset(&self) {
        self.clear();
        self.enabled.set(true);
        self.turning_in_place.set(false);
        self.factors.set(FREE);
    }

    pub(super) fn is_turning_in_place(&self) -> bool {
        self.turning_in_place.get()
    }

    /// `reload`: how far he turns his head before his body follows, when he stands.
    pub fn set_limits(&self, left: f32, right: f32) {
        self.max_left.set(left);
        self.max_right.set(right);
    }

    // ---- what to look at ----

    pub fn clear(&self) {
        self.is_settled.set(false);
        self.current.set(NO_ID);
        self.previous.set(NO_ID);
        self.chances.borrow_mut().clear();
    }

    /// `add_action`
    pub fn add(&self, id: u32, weight: f32, lasts: u32, look: Look) {
        self.is_settled.set(false);
        let mut chances = self.chances.borrow_mut();
        if chances.is_empty() {
            self.current.set(id);
        }
        chances.push(Chance { id, look, weight, lasts, over: LookOver::default(), fire: FireLook::default() });
    }

    /// `setup`: looks only there. Nothing changes if he does that already.
    pub fn set(&self, look: Look) {
        let is_same = matches!(self.chances.borrow()[..], [ref only] if only.look.is_same(&look));
        if !is_same {
            self.clear();
            self.add(0, 1.0, u32::MAX, look);
        }
    }

    pub fn set_vector(&self, id: u32, vector: Vec3) {
        self.change(id, |chance| chance.look.vector = vector);
    }

    fn change<R>(&self, id: u32, change: impl FnOnce(&mut Chance) -> R) -> Option<R> {
        self.chances.borrow_mut().iter_mut().find(|chance| chance.id == id).map(change)
    }

    fn get(&self, id: u32) -> Option<Chance> {
        self.change(id, |chance| *chance)
    }

    pub fn current(&self) -> Option<Look> {
        self.get(self.current.get()).map(|chance| chance.look)
    }

    /// `remove_links`: he goes on looking where that object was.
    pub fn forget(&self, id: u16, head: Turn, fields: &Fields) {
        let vector = Vec3::from_hp(-head.target.yaw, head.target.pitch);
        let count = self.chances.borrow().len();
        for i in 0..count {
            let look = self.chances.borrow()[i].look;
            if look.object != 0 && fields.id(look.object) == id {
                self.chances.borrow_mut()[i].look = Look { sort: sort::DIRECTION, object: 0, vector, ..look };
            }
        }
    }

    /// `aim`: with what he aims, if with anything, and whether from the start or the end of the animation.
    pub fn aim_with(&self, what: u32, frame: u32) {
        self.aims_with.set(what);
        self.aims_at_start.set(frame == FRAME_START);
    }

    /// `select_action`: goes on to another one if it is time to.
    fn choose(&self, w: World) {
        let current = self.current.get();
        let is_over = self.get(current).is_none_or(|chance| w.0.now >= chance.lasts);
        if self.is_settled.replace(true) && !is_over {
            return;
        }
        if self.chances.borrow().len() == 1 {
            return;
        }
        let others: Vec<_> = self.chances.borrow().iter().filter(|c| c.id != current).map(|c| (c.id, c.weight)).collect();
        let total = others.iter().fold(0.0, |sum: f32, (_, weight)| sum + weight);
        let chosen = f32::from_bits(w.ask(Ask::Random, 0, total.to_bits() as u64) as u32);
        let mut sum = 0.0;
        for (id, weight) in others {
            sum += weight;
            if sum > chosen {
                self.current.set(id);
                self.begin(id, w);
                return;
            }
        }
    }

    // ---- looking there ----

    /// `CSightAction::initialize`
    fn begin(&self, id: u32, w: World) {
        let Some(Chance { look, .. }) = self.get(id) else { return };
        let now = w.0.now;
        self.change(id, |chance| {
            chance.over.state = u32::MAX;
            (chance.fire.switched, chance.fire.has_switched_back) = (now, 0);
        });
        match look.sort {
            sort::COVER_LOOK_OVER => {
                look_for_cover(&look, w);
                let cover_yaw = w.head().get().target.yaw;
                self.change(id, |chance| chance.over = LookOver { state: 2, since: now, time: 3500, cover_yaw });
            }
            sort::FIRE_OBJECT => {
                let (holder, enemy) = (w.form().get().c, w.position(look.object));
                self.change(id, |chance| chance.fire = FireLook { state: 0, holder, enemy, ..chance.fire });
            }
            _ => (),
        }
    }

    /// `CSightAction::execute`
    fn go_on(&self, id: u32, w: World) {
        let Some(Chance { look, .. }) = self.get(id) else { return };
        match look.sort {
            sort::CURRENT_DIRECTION => {
                let head = w.head().get();
                w.head().set(Turn { target: head.current, ..head });
            }
            sort::PATH_DIRECTION => look_ahead(w),
            sort::DIRECTION => {
                let (h, p) = look.vector.hp();
                w.turn_head(-h, -p);
            }
            sort::POSITION => look_at(look.vector, w.eye(), look.uses_torso, w),
            sort::OBJECT => look_at_object(&look, w),
            sort::COVER => look_for_cover(&look, w),
            sort::SEARCH => {
                self.change(id, |chance| chance.look.uses_torso = false);
                look_for_cover(&Look { uses_torso: false, ..look }, w);
                w.turn_head(w.head().get().target.yaw, PI_DIV_4);
            }
            sort::ANIMATION_DIRECTION => {
                let mut gaze = w.gaze();
                if w.is(Ask::IsMoved) {
                    let (h, p, b) = w.form().get().hpb();
                    (gaze.body.current.yaw, gaze.body.current.pitch, gaze.body.current.roll) = (-h, p, b);
                    gaze.body.target = gaze.body.current;
                }
                gaze.head.target = gaze.body.current;
                w.set_gaze(gaze);
            }
            _ => self.on_frame(id, w),
        }
    }

    /// `CSightAction::on_frame`: what goes on with every frame.
    fn on_frame(&self, id: u32, w: World) {
        match self.get(id) {
            Some(chance) if chance.look.sort == sort::COVER_LOOK_OVER => self.look_out_of_cover(chance, w),
            Some(chance) if chance.look.sort == sort::FIRE_OBJECT => self.look_to_fire(chance, w),
            _ => (),
        }
    }

    fn look_out_of_cover(&self, chance: Chance, w: World) {
        let Chance { id, look, mut over, .. } = chance;
        let answer = |what: SightAsk, a: u32, b: u32| -> u32 {
            match what {
                SightAsk::IsReached => return w.is_reached().into(),
                SightAsk::Random => return w.ask(Ask::Random, a as u64, b as u64) as u32,
                SightAsk::TurnHead => w.turn_head(f32::from_bits(a), w.head().get().target.pitch),
                SightAsk::LookOut => look_for_cover(&look, w),
                _ => (),
            }
            0
        };
        sight::look_over(&mut over, w.0.now, Game(&answer));
        self.change(id, |chance| chance.over = over);
    }

    fn look_to_fire(&self, chance: Chance, w: World) {
        let Chance { id, look, mut fire, .. } = chance;
        let answer = |what: SightAsk, a: u32, _: u32| -> u32 {
            match what {
                SightAsk::Predict => self.follow(id, &look, a != 0, w),
                SightAsk::LookAtEnemy => self.set_vector(id, object_position(look.object, w)),
                SightAsk::IsReached => return w.is_reached().into(),
                SightAsk::IsArmed => return w.is(Ask::IsArmed).into(),
                SightAsk::CanKillEnemy => return w.is(Ask::CanKillEnemy).into(),
                SightAsk::CanKillMember => return w.is(Ask::CanKillMember).into(),
                _ => (),
            }
            0
        };
        let (holder, enemy) = (w.form().get().c, w.position(look.object));
        sight::look_to_fire(&mut fire, w.0.now, holder, enemy, Game(&answer));
        self.change(id, |chance| chance.fire = fire);
    }

    /// `CSightAction::predict_object_position`: looks where the enemy will be, if it is in view.
    fn follow(&self, id: u32, look: &Look, at_visible_point: bool, w: World) {
        let object = look.object;
        if w.ask(Ask::IsInView, object as u64, 0) == 0 {
            return self.set_vector(id, object_position(object, w));
        }
        let now = if at_visible_point { w.place(Ask::VisiblePoint, object) } else { object_position(object, w) };
        let moments = w.moments(object);
        let answer = |what: SightAsk, a: u32, b: u32| -> u32 {
            match what {
                SightAsk::MomentCount => moments.all().len() as u32,
                SightAsk::MomentTime => moments.back(a).time.wrapping_add(w.0.server_ahead),
                SightAsk::MomentPlace => {
                    let place = moments.back(a).place;
                    [place.x, place.y, place.z][b as usize].to_bits()
                }
                SightAsk::PredictTime => w.setting(Setting::AimPredictTime, game_settings::g_aim_predict_time.get()).to_bits(),
                _ => 0,
            }
        };
        let then = sight::predict(now, w.0.now, Game(&answer));
        self.set_vector(id, then);
        look_at(then, w.eye(), look.uses_torso, w);
    }

    // ---- turning ----

    /// `update`: chooses what to look at.
    pub fn update(&self, w: World) {
        if !self.enabled.get() {
            return;
        }
        if !is_zero(w.journey().speed(), EPS_S) {
            self.turning_in_place.set(false);
        } else {
            let mut gaze = w.gaze();
            let turning = self.turning_in_place.get();
            self.turning_in_place.set(sight::turn_in_place(&mut gaze, turning, self.max_left.get(), self.max_right.get()));
            w.body().set(gaze.body);
        }

        if self.chances.borrow().is_empty() {
            return;
        }
        self.choose(w);
        let current = self.current.get();
        if self.previous.get() != current {
            self.begin(current, w);
        }
        self.previous.set(current);
        self.go_on(current, w);
    }

    /// `Exec_Look`: turns body, head and bones for one frame.
    pub fn turn(&self, time_delta: f32, w: World) {
        let mut gaze = w.gaze();
        let is_looking_over = |c: Chance| c.look.sort == sort::COVER_LOOK_OVER && c.over.state != 2;
        let head_speed = if self.get(self.current.get()).is_some_and(is_looking_over) { LOOK_OVER_SPEED } else { gaze.head.speed };
        let min = w.setting(Setting::AimMinSpeed, game_settings::g_ai_aim_min_speed.get());
        let min_angle = w.setting(Setting::AimMinAngle, game_settings::g_ai_aim_min_angle.get());
        let max_angle = w.setting(Setting::AimMaxAngle, game_settings::g_ai_aim_max_angle.get());
        let is_moved = w.is(Ask::IsMoved);
        let speeds = Speeds { body: gaze.body.speed, head: head_speed, min, min_angle, max_angle, time_delta, is_body_held: is_moved.into() };
        sight::turn(&mut gaze, &speeds);
        w.set_gaze(gaze);

        if self.enabled.get() {
            self.turn_bones(time_delta, head_speed, w);
            self.on_frame(self.current.get(), w);
        }
        if is_moved || w.is(Ask::IsHeld) {
            return;
        }
        let h = -w.body().get().current.yaw;
        let (sin, cos) = (crt::sinf(h), crt::cosf(h));
        w.form().set(Matrix {
            i: Vec3::new(cos, 0.0, sin),
            iw: 0.0,
            j: Vec3::new(0.0, 1.0, 0.0),
            jw: 0.0,
            k: Vec3::new(-sin, 0.0, cos),
            kw: 0.0,
            ..w.form().get()
        });
    }

    /// `compute_aiming`
    fn turn_bones(&self, time_delta: f32, speed: f32, w: World) {
        let Some(look) = self.current() else { return };
        let with = self.aims_with.get();
        if with != AIM_WITH_WEAPON && with != AIM_WITH_HEAD {
            // process_action
            let [spine, shoulders, head] = self.turned.each_ref().map(Cell::get);
            let mut bend = Bend { factors: self.factors.get(), rotations: [head, shoulders, spine] };
            sight::bend(&mut bend, &w.gaze(), look.uses_torso, time_delta);
            self.factors.set(bend.factors);
            let [head, shoulders, spine] = bend.rotations;
            self.set_bones([spine, shoulders, head]);
            return;
        }
        // The bones stay as they are then.
        if look.sort == sort::ANIMATION_DIRECTION || (with == AIM_WITH_WEAPON && !w.is(Ask::HasWeapon)) {
            return;
        }

        let at_once = w.is(Ask::LetBonesGo);
        let mut aim = Aim {
            target: self.aiming_position(w),
            with_head: (with == AIM_WITH_HEAD).into(),
            at_start: self.aims_at_start.get().into(),
            turned: [Matrix::IDENTITY; 3],
        };
        w.ask(Ask::Aim, &raw mut aim as u64, 0);
        if at_once {
            return self.set_bones(aim.turned);
        }
        if is_zero(time_delta, EPS_S) {
            return;
        }
        let speed = if with == AIM_WITH_WEAPON {
            speed
        } else if !w.is(Ask::HasMover) {
            return;
        } else if w.is(Ask::IsMoverBlending) {
            0.1
        } else {
            speed
        };
        for (now, then) in self.turned.iter().zip(&aim.turned) {
            let mut turned = now.get();
            sight::turn_bone(&mut turned, then, time_delta, speed);
            now.set(turned);
        }
    }

    /// How his spine, shoulders or head are turned. Any thread may ask this and the next.
    pub(crate) fn turned(&self, which: usize) -> Matrix {
        self.turned[which].get()
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled.get()
    }

    fn set_bones(&self, turned: [Matrix; 3]) {
        self.turned.iter().zip(turned).for_each(|(now, then)| now.set(then));
    }

    /// Where he aims now.
    pub fn aiming_position(&self, w: World) -> Vec3 {
        let Some(look) = self.current() else { return Vec3::ZERO };
        if look.sort == sort::OBJECT {
            return object_position(look.object, w);
        }
        sight::aiming_position(look.sort, &w.gaze(), w.form().get().c, look.vector)
    }

    /// Where what he looks at has to be aimed at.
    pub fn object_position(&self, w: World) -> Vec3 {
        object_position(self.current().map_or(0, |look| look.object), w)
    }

    pub fn enable(&self, enabled: bool, w: World) {
        if self.enabled.replace(enabled) == enabled || !enabled || !w.is(Ask::HasMover) {
            return;
        }
        // adjust_orientation: starts where the animation has left him
        self.set_bones([Matrix::IDENTITY; 3]);
        let angles = w.form().get().xyz();
        let mut gaze = w.gaze();
        let body = &mut gaze.body;
        (body.current.pitch, body.current.yaw, body.current.roll) = (-angles.x, -angles.y, 0.0);
        body.target = body.current;
        (gaze.head.current, gaze.head.target) = (gaze.body.current, gaze.body.current);
        w.set_gaze(gaze);
    }
}

/// Turns the head towards `target`.
fn look_at(target: Vec3, eye: Vec3, uses_torso: bool, w: World) {
    let [yaw, pitch] = sight::angles_to(target, eye, uses_torso);
    w.turn_head(yaw, pitch);
}

/// `execute_object`
fn look_at_object(look: &Look, w: World) {
    let object = look.object;
    let kind = w.kind(object);
    let mut target;
    if kind & kind::ACTOR != 0 {
        target = w.place(if kind & kind::FIRST_EYE != 0 { Ask::FirstEye } else { Ask::Head }, object);
        target.y -= 0.9;
        w.ask(Ask::Measure, 0, 0);
    } else {
        target = w.place(Ask::Center, object);
    }
    let mut eye = w.eye();
    if stands_up(kind) {
        let position = w.position(object);
        (target.x, target.z) = (position.x, position.z);
        eye.y = w.place(Ask::Center, 0).y;
    }
    look_at(target, eye, look.uses_torso, w);
    if look.stays_level {
        w.turn_head(w.head().get().target.yaw, 0.0);
    }
}

/// Is its middle above its position? Not if it is somebody dead.
fn stands_up(kind: u32) -> bool {
    kind & kind::ENTITY == 0 || kind & kind::ALIVE != 0
}

/// `CSightManager::object_position`, with `aim_target`
fn object_position(object: Object, w: World) -> Vec3 {
    let kind = w.kind(object);
    let is = |what| kind & what != 0;
    if is(kind::ACTOR) {
        w.ask(Ask::Measure, object as u64, 0);
    }
    let mut center = w.place(Ask::Center, object);
    if stands_up(kind) {
        let position = w.position(object);
        (center.x, center.z) = (position.x, position.z);
    }
    if let Some(bone) = w.find(Ask::AimBone, object) {
        return bone;
    }
    if is(kind::ALIVE) && is(kind::ACTOR | kind::STALKER) {
        return w.place(if is(kind::ACTOR) && is(kind::FIRST_EYE) { Ask::ActiveEye } else { Ask::Head }, object);
    }
    if is(kind::ACTOR) && is(kind::AIMED_AT_CENTER) {
        w.ask(Ask::Measure, 0, 0);
    }
    center
}

/// `GetDirectionAngles`: heading and pitch of the way that he goes.
pub fn way(w: World) -> Option<(f32, f32)> {
    if let Some([from, to]) = w.way() {
        return sight::direction(from, to, false);
    }
    let moments = w.moments(w.0.own);
    let [.., from, to] = moments.all() else { return None };
    sight::direction(from.place, to.place, true)
}

/// `SetDirectionLook`
fn look_ahead(w: World) {
    let way = way(w);
    let mut gaze = w.gaze();
    sight::look_along(&mut gaze, way);
    w.set_gaze(gaze);
}

/// `execute_cover`: looks where there is the least cover.
fn look_for_cover(look: &Look, w: World) {
    // MAX_HEAD_TURN_ANGLE
    let mut max_turn = PI_DIV_4;
    if look.uses_torso {
        max_turn = PI;
    } else {
        look_ahead(w);
        if w.journey().smooth().points().is_empty() {
            return;
        }
    }
    let to_both_sides = w.float(Ask::FieldOfView) / 180.0 * PI / 2.0;
    let next = if look.minds_path { w.next_cell() } else { None };
    let answer = |_: SightAsk, yaw: u32, place: u32| -> u32 {
        let cell = next.filter(|_| place != 0).unwrap_or(w.0.cell);
        w.level(|level| level.cover_square(-f32::from_bits(yaw), to_both_sides, cell, true)).to_bits()
    };
    let gaze = w.gaze();
    let yaw = sight::least_cover(gaze.body.target.yaw, gaze.head.target.yaw, max_turn, next.is_some(), Game(&answer));
    w.turn_head(yaw, 0.0);
}

/// Only for the rig `sight`, but for new, free and reset
mod ffi {
    use super::*;
    use crate::stop::until_thrown;

    /// The look with this id, its weight, and how long it lasts. False: there is none. Only the rigs ask.
    ///
    /// # Safety
    /// The pointers are good for writing.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_looks_get(looks: &Looks, id: u32, out: *mut Look, weight: *mut f32, lasts: *mut u32) -> bool {
        let Some(chance) = looks.get(id) else { return false };
        *out = chance.look;
        *weight = chance.weight;
        *lasts = chance.lasts;
        true
    }

    macro_rules! entries {
        ($($(#[$doc:meta])* fn $name:ident($looks:ident $(, $arg:ident: $type:ty)*) $body:block)*) => {
            $(
                $(#[$doc])*
                /// # Safety
                /// The looks must come from `xr_rs_looks_new` and not be freed yet. What is written to must be
                /// writable, and a host valid for the call.
                #[no_mangle]
                pub unsafe extern "C" fn $name(looks: *const Looks $(, $arg: $type)*) {
                    let $looks = &*looks;
                    $body
                }
            )*
        };
    }

    #[no_mangle]
    pub extern "C" fn xr_rs_looks_new() -> *mut Looks {
        Box::into_raw(Box::default())
    }

    /// With the game, until it throws.
    unsafe fn play(host: *const CHost, work: impl FnOnce(World)) {
        until_thrown(|| work(World::new(host)));
    }

    entries! {
        fn xr_rs_looks_clear(l) { l.clear() }
        fn xr_rs_looks_set(l, look: *const Look) { l.set(*look) }
        fn xr_rs_looks_set_vector(l, id: u32, vector: *const Vec3) { l.set_vector(id, *vector) }
        /// Leaves `out` alone if there is none.
        fn xr_rs_looks_current(l, out: *mut Look) { if let Some(look) = l.current() { *out = look } }

        fn xr_rs_looks_object_position(l, out: *mut Vec3, host: *const CHost) { play(host, |w| *out = l.object_position(w)) }
    }

    /// `CSightAction::target_reached`
    ///
    /// # Safety
    /// The pointer must be valid.
    #[no_mangle]
    pub unsafe extern "C" fn xr_rs_looks_is_reached(head: *const Turn) -> i32 {
        is_reached(&*head).into()
    }

}
