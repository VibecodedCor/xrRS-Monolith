//! How a stalker walks: around what stands in his way, through doors, into smart covers, from one loophole to the next and out.
//! It was `stalker_movement_manager_base`, `_obstacles` and `_smart_cover`. The rules are in [`moves`](super::moves),
//! [`detours`](super::detours), [`routes`](super::routes), [`cover_plans`](super::cover_plans) and
//! [`smart_covers`](crate::rules::smart_covers); here they get what they ask for.

use super::animations::{self, Led, Partly};
use super::cover_plans::{self, CoverPlans};
use super::detours::{self, Detours};
use super::fighter::Setting;
use super::himself::Himself;
use super::looks::{sort, Look};
use super::moves::{self, Moves, Orders, Trouble};
use super::parts::{Item, Parts};
use super::world::*;
use super::routes::{self, Next};
use super::smart_covers::{Cover, Description, Loophole, Name, Step};
use crate::area::{each_hit, target, touching, RayDefs};
use crate::cdb::OPT_CULL;
use crate::configs::{log, stop, SharedStr};
use crate::doors::Keeper;
use crate::graphics::hands as models;
use crate::graphics::motion_file::is_mark_between;
use crate::hit::Blow;
use crate::math::random::Random;
use crate::math::scalar::is_zero;
use crate::math::{Matrix, Vec3, EPS_L, EPS_S, PI_DIV_2, PI_MUL_2};
use crate::navigation::here;
use crate::navigation::habits::{Habits, Usual};
use crate::navigation::movement::{self, Movement};
use crate::navigation::steering::{self, Pace, Spot};
use crate::navigation::steering_ffi::xr_rs_steer_settle;
use crate::object::Object;
use crate::physics::mover::Mover;
use crate::rules::smart_covers::{self as rules, Ask};
use crate::rules::sight::Turn;
use crate::rules::{orders::object as act, Game};
use crate::scripts::bind::offer::Text;
use crate::scripts::calls::{Callback, Function};
use crate::scripts::names::Name as Kept;
use crate::whole::lines_of_config;
use core::cell::{Cell, UnsafeCell};
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};

/// `MovementManager::ePathTypeLevelPath`, `eDetailPathTypeSmooth`
const ALONG_LEVEL: u32 = 1;
const SMOOTH: u32 = 0;
/// `INV_SLOT_3`
const RIFLES: u32 = 3;
/// `CWeapon::eReload`
const RELOADS: u32 = 7;
/// `SAMPLE_SPF`: one step of an animation
const FRAME: f32 = 1.0 / 30.0;
/// `MotionID` without a motion
const NO_MOTION: u32 = u32::MAX;
/// How far over the ground he looks for something in the way to an entrance
const EYES: f32 = 2.0;

/// What his walk needs besides [`Moves`] and [`Movement`]
pub struct Walker {
    pub(crate) movement: &'static Movement,
    detours: Detours,
    pub(crate) plans: Box<CoverPlans>,
    /// The animation with which he goes into a cover, and which cover and loophole that is
    entrance: Cell<u32>,
    pub(crate) entered: Cell<(Name, Name)>,
    /// The script that chooses what he does in covers
    chooser: UnsafeCell<Callback>,
    /// While he is in a cover, a hit only tells his plans and scripts.
    hears_hits: Cell<bool>,
    /// How his head turns
    head: Cell<Turn>,
    /// The doors on his way, from when he is made
    doors: Cell<Option<Keeper>>,
    /// What stands around, for the time that the detours look at it
    around: UnsafeCell<Vec<detours::Thing>>,
}

impl Walker {
    /// # Safety
    /// The names of the game are there.
    pub(super) unsafe fn new(movement: &'static Movement, moves: &Moves) -> Self {
        let [idle, lookout, fire, fire_no_lookout, reload, shoot] =
            [c"idle", c"lookout", c"fire", c"fire_no_lookout", c"reload", c"shoot"].map(|text| entry(text));
        moves::ffi::xr_rs_stalker_orders_own(moves.wanted(), (&raw const *movement).cast());
        Walker {
            movement,
            detours: Detours::new(),
            plans: CoverPlans::new(cover_plans::Names { idle, lookout, fire, fire_no_lookout, reload, shoot }),
            entrance: Cell::new(NO_MOTION),
            entered: Cell::new((Name::NONE, Name::NONE)),
            chooser: Default::default(),
            hears_hits: Cell::new(false),
            head: Cell::default(),
            doors: Cell::new(None),
            around: Default::default(),
        }
    }

    /// How his head turns
    pub(super) fn head(&self) -> *mut Turn {
        self.head.as_ptr()
    }
}

impl Drop for Walker {
    fn drop(&mut self) {
        if let Some(keeper) = self.doors.get() {
            // SAFETY: it is his, and he goes.
            unsafe { keeper.leaves() }
        }
    }
}

/// Where he goes, for one step of his
struct Pass<'a> {
    him: &'a Parts,
    body: *mut Mover,
    to: *mut Vec3,
    time: f32,
}

/// The entry of a text that the game keeps for good
pub(super) unsafe fn entry(text: &CStr) -> Name {
    let kept = core::mem::ManuallyDrop::new(Kept::of(Text(text.as_ptr())));
    Name::of((*(&raw const *kept).cast::<SharedStr>()).value.cast())
}

fn text_of(name: Name) -> *const c_char {
    SharedStr::of_entry(name.entry()).c_text()
}

fn shown(name: Name) -> String {
    let text = SharedStr::of_entry(name.entry());
    text.c_str().map_or(String::new(), |text| text.to_string_lossy().into_owned())
}

fn direction_into(cover: &Cover, loophole: &Loophole) -> Vec3 {
    cover.form().transform_dir(loophole.enter_direction).normalize()
}

fn place_of(cover: &Cover, loophole: &Loophole) -> Vec3 {
    cover.form().transform_tiny(loophole.place)
}

impl Orders {
    /// `cover_id`
    pub(crate) fn go_into(&self, name: Name) {
        if self.set_cover_name(name) {
            let cover = super::level_covers::xr_rs_covers_smart(name);
            self.set_cover(cover.cast(), cover);
        }
    }

    /// `cover_loophole_id`
    pub(crate) fn go_to(&self, name: Name) {
        if self.set_loophole_name(name) {
            self.tell_loophole(self.cover().and_then(|cover| cover.description.loophole(name)).map_or(null(), |found| found));
        }
    }
}

/// `::Random`
unsafe fn dice() -> *mut Random {
    crate::whole::everybody().random_unlocked()
}

// ---- what the rules ask ----

unsafe extern "C" fn answer_moves(him: *mut c_void, what: moves::Ask, a: u32, thing: *mut c_void) -> u32 {
    use moves::Ask;
    let him = &*him.cast::<Parts>();
    match what {
        Ask::Cell => return him.cell(),
        Ask::Place => thing.cast::<Vec3>().write_unaligned(him.object.position()),
        Ask::IsScripted => {
            let speed = him.script_speed();
            if is_zero(speed, EPS_S) {
                return 0;
            }
            him.go_at(speed);
            return 1;
        }
        Ask::FollowPath => movement::xr_rs_movement_update(him.walker.movement),
        Ask::Pace => {
            let pace = &mut *thing.cast::<Pace>();
            let body = him.body.read_unaligned();
            pace.speed = him.speed().get();
            pace.yaw = body.current.yaw;
            pace.body_speed = body.speed;
            pace.head_speed = him.head.read_unaligned().speed;
            pace.target_yaw = body.target.yaw;
            pace.looks = him.looks.is_enabled().into();
            return him.fighter.get(Setting::IsHeld);
        }
        Ask::TakePace => {
            let pace = &*thing.cast::<Pace>();
            (&raw mut (*him.body).speed).write_unaligned(pace.body_speed);
            (&raw mut (*him.head).speed).write_unaligned(pace.head_speed);
            if pace.turns != 0 {
                (&raw mut (*him.head).target.yaw).write_unaligned(pace.target_yaw);
                (&raw mut (*him.body).target.yaw).write_unaligned(pace.target_yaw);
            }
            him.go_at(pace.speed);
            if him.looks.is_enabled() != (pace.looks != 0) {
                him.open_eyes(pace.looks != 0);
            }
        }
        Ask::Report => him.report(core::mem::transmute::<u32, Trouble>(a), *thing.cast::<u32>()),
    }
    0
}

unsafe extern "C" fn answer_detours(pass: *mut c_void, what: detours::Ask, a: u32, thing: *mut c_void) -> u32 {
    use detours::Ask;
    let Pass { him, body, to, time } = &*pass.cast::<Pass>();
    let radius = |of| size_of(of);
    let other = |thing: *mut c_void| {
        let thing = &mut *thing.cast::<detours::CThing>();
        (Object::new(thing.thing as *mut c_void).expect("things that go are forgotten first"), thing)
    };
    match what {
        Ask::Place => thing.cast::<Vec3>().write_unaligned(him.object.position()),
        Ask::NotedPlace => thing.cast::<Vec3>().write_unaligned(him.noted_place()),
        Ask::Predict => movement::xr_rs_movement_predict(him.walker.movement, f32::from_bits(a), &mut *thing.cast()),
        Ask::Room => {
            let cell = here::level(|level, _| level.header.cell_size).unwrap_or_default();
            return (radius(him.object) + cell * 0.5).to_bits();
        }
        Ask::PlaceOf => {
            let (object, thing) = other(thing);
            thing.place = object.position();
        }
        Ask::SizeOf => {
            let (object, thing) = other(thing);
            thing.radius = radius(object);
        }
        Ask::FindWay => him.walker.movement.build_level_way(),
        Ask::AreDoorsReady => return him.waits_for_no_door().into(),
        Ask::UpdateWay => movement::xr_rs_movement_update(him.walker.movement),
        Ask::Follow => {
            let speed = him.journey.wanted_speed();
            if a != 0 {
                him.journey.want_speed(0.0);
            }
            him.walker.movement.move_along(*body, &mut **to, *time);
            if a != 0 {
                him.journey.want_speed(speed);
            }
        }
    }
    0
}

/// The cells that a thing covers now
unsafe extern "C" fn footprint(pass: *mut c_void, thing: detours::Thing) -> *const detours::Footprint {
    let him = (*pass.cast::<Pass>()).him;
    let object = Object::new(thing as *mut c_void).expect("things that go are forgotten first");
    let footprint = footprint_of(object);
    let model = object.visual();
    let bones = if model.is_null() { null_mut() } else { models::bones(model.cast()) };
    detours::ffi::xr_rs_footprint_now(&*footprint, bones, &object.place(), him.level())
}

/// What stands around a place that he has to go around
unsafe extern "C" fn find(pass: *mut c_void, middle: *const Vec3, radius: f32, count: *mut u32) -> *const detours::Thing {
    let him = (*pass.cast::<Pass>()).him;
    let stands = |object: &Object| *object != him.object && is_obstacle(*object);
    let found = touching(*middle, radius).into_iter().filter(stands).map(|object| object.address() as detours::Thing).collect();
    let around = him.walker.around.get();
    *around = found;
    *count = (*around).len() as u32;
    (*around).as_ptr()
}

unsafe extern "C" fn answer_route(him: *mut c_void, what: routes::Ask, a: *const c_void, b: *const c_void) -> *const c_void {
    use routes::Ask;
    let him = &*him.cast::<Parts>();
    let if_so = |yes: bool| if yes { a } else { null() };
    match what {
        Ask::Allows => {
            let (function, about) = (SharedStr::of_entry(a), SharedStr::of_entry(b));
            let Some(allows) = Function::find_for::<bool>(function.text()) else {
                stop(&[b"failed to get [", function.text(), b"]"].concat());
                return null();
            };
            if_so(allows.ask::<bool>((Text(about.c_text()),)))
        }
        Ask::Sees => if_so(him.sees_entrance(*a.cast::<Vec3>())),
        Ask::Destination => {
            let cell = him.journey.level().dest();
            if let Some(place) = here::level(|level, _| level.position(cell)) {
                a.cast::<Vec3>().cast_mut().write_unaligned(place);
            }
            null()
        }
        Ask::NoWay => {
            stop(format!("cannot build path via loopholes (cover {})", shown((*a.cast::<Description>()).name())).as_bytes());
            null()
        }
    }
}

unsafe extern "C" fn answer_plans(him: *mut c_void, what: Ask, name: Name, a: u32, b: u32) -> u32 {
    let him = &*him.cast::<Parts>();
    let best = || him.look_at(him.best_weapon());
    let weapon = || if a != 0 { him.best_weapon() } else { him.fighter.view().weapon.get() as Item };
    let marks = |mark: u32| {
        let motions = him.motions();
        let mut count = 0;
        let first = models::marks(motions, models::motion(motions, text_of(name)), mark, &mut count);
        if first.is_null() { &[] } else { core::slice::from_raw_parts(first, count as usize) }
    };
    let turn_anew = |how| {
        him.untie();
        him.tie(how);
    };
    let hold = |what: u32, arm: Arm, least: u32, most: u32| {
        him.handle_shots(what, arm.object, &[least, most, 300, 300]);
    };
    match what {
        // ---- where he is ----
        Ask::NextLoophole => him.go_on_in_cover(),
        Ask::StartBetween => him.walk_to_loophole(),
        Ask::StopBetween => {
            him.moves.visit().is_between.set(false);
            him.be_led();
        }

        // ---- what is wanted ----
        Ask::HasScript => return (*him.walker.chooser.get()).is_set().into(),
        Ask::CallScript => {
            Callback::call(him.walker.chooser.get(), (him.face(),));
        }

        // ---- every action ----
        Ask::BeginAct => {
            him.animations.drop_scripts();
            him.brain.affects_cover.set(false);
            (*him.talker).fall_silent(1 << 29);
        }
        Ask::EndAct => {
            him.animations.drop_scripts();
            if him.does_live() {
                (*him.talker).set_mask(0);
            }
        }

        // ---- eyes ----
        Ask::OpenEyes => him.open_eyes(true),
        Ask::CloseEyes => him.open_eyes(false),
        Ask::FreeSight => {
            him.open_eyes(true);
            him.tie(Partly::No);
        }
        Ask::UpdateSight => {
            him.choose_look();
        }
        Ask::TurnNow => {
            him.turn_gaze(0.0);
        }

        // ---- bones ----
        Ask::AimBones => {
            him.looks.motion.set(name);
            him.looks.aim_with(b, a);
        }
        Ask::AimNoBones => {
            him.looks.motion.set(Name::NONE);
            him.looks.aim_with(0, 0);
        }
        Ask::BlendBones => turn_anew(if a != 0 { Partly::In } else { Partly::Out }),
        Ask::FreeBones => turn_anew(Partly::No),

        // ---- hands ----
        Ask::MakesFireSense => return him.does_fire_make_sense().into(),
        Ask::IsReadyToKill => return him.is_ready_to_kill().into(),
        Ask::HasWeapon => return him.look_at(weapon()).is_weapon.into(),
        Ask::AmmoLeft => return him.look_at(weapon()).ammo as u32,
        Ask::MagazineSize => return him.look_at(weapon()).magazine as u32,
        Ask::IsWeaponReloading => {
            let best = best();
            return (best.is_weapon && best.state == RELOADS).into();
        }
        Ask::ReloadTimeLeft => return gun(him.best_weapon()).expect("a weapon").motion_time_left().to_bits(),
        Ask::AimToReload => him.handle(act::AIM_FORCE_FULL, him.best_weapon()),
        Ask::Shoot => {
            let best = best();
            if best.is_weapon {
                hold(act::FIRE_NO_RELOAD, best, best.magazine as u32, best.magazine as u32);
            }
        }
        Ask::HoldFire => hold(act::IDLE, best(), 1, 3),
        Ask::ListenToHits => him.walker.hears_hits.set(a != 0),

        // ---- the animation that he plays. `name`: that one ----
        Ask::UpdateAnimations => him.is_animated(crate::rules::stanim::Event::Frame),
        Ask::IsPlaying => return (!him.animations.whole_blend().is_null()).into(),
        Ask::PlayingTime => return (*him.animations.whole_blend()).time_current.to_bits(),
        Ask::MarkCount => {
            let motions = him.motions();
            return models::marked_feet(motions, models::motion(motions, text_of(name)));
        }
        Ask::IsMarkBetween => return is_mark_between(marks(2), f32::from_bits(a), f32::from_bits(b)).into(),

        // ---- the log ----
        Ask::Tell => {
            const MISSING: u32 = 0;
            const NO_PLAN: u32 = 1;
            if b == MISSING {
                log(format!("! CProblemSolver [{:p}]: missing or null evaluator for property id {a}", him).as_bytes());
            } else if b == NO_PLAN && tells_acts() {
                him.say(b"!ERROR: there is no action sequence, which can transfer current world state to the target one. stalker[", b"] in smart cover");
            }
        }
        Ask::LogAct => {
            let does = if b != 0 { "executing" } else { "initializing" };
            log(format!("DEBUG: Action [{}] {does}", cover_plans::name_of_act(a)).as_bytes());
        }
        _ => {}
    }
    0
}

impl Parts {
    pub(super) unsafe fn cell(&self) -> u32 {
        (*self.object.stands_on()).cell
    }

    /// `setup_speed_from_animation`
    pub(super) unsafe fn go_at(&self, speed: f32) {
        self.speed().set(speed);
        self.journey.want_speed(speed);
    }

    /// The object is gone from the game.
    pub(super) unsafe fn way_forgets(&self, object: Object) {
        detours::ffi::xr_rs_stalker_detours_forget(&self.walker.detours, object.address() as detours::Thing);
        for orders in [self.moves.wanted(), self.moves.now()] {
            if orders.fire_object() == object.address() as usize {
                orders.set_fire_object(null());
            }
        }
    }

    /// He is complete: from now on he walks like a stalker.
    pub(super) unsafe fn walks(&'static self) {
        self.walker.movement.takes_habits(self);
        self.walker.doors.set(Some(Keeper::new(self.object)));
    }

    /// He has died, and no door waits for him.
    pub(super) unsafe fn lets_go_of_doors(&self) {
        if let Some(keeper) = self.walker.doors.replace(Some(Keeper::new(self.object))) {
            keeper.leaves();
        }
    }

    /// `prediction_speed`: how fast his animation means to move him
    fn target_speed(&self) -> f32 {
        self.animations.last_speed()
    }

    /// `set_goal`: what his hands shall do
    unsafe fn handle(&self, what: u32, item: Item) {
        let thing = self.look_at(item).object;
        self.handle_thing(what, thing);
    }

    unsafe fn say(&self, before: &[u8], after: &[u8]) {
        log(&[before, self.object.name().text(), after].concat());
    }

    unsafe fn report(&self, trouble: Trouble, cell: u32) {
        const SETS_UP: &str = "! [stalker_movement_manager_base::setup_movement_params]";
        const LOOKS_AROUND: &str = "! [stalker_movement_manager_base::set_nearest_accessible_position]";
        let name = String::from_utf8_lossy(self.object.name().text()).into_owned();
        let line = match trouble {
            Trouble::NoCellForPlace => format!("{SETS_UP} cannot find an accessible destination vertex for object [{name}], forcing standstill"),
            Trouble::BadCell => {
                let does = match (self.brain.is_running(), self.brain.current_action()) {
                    (false, _) => "<not initialized>".into(),
                    (true, None) => "<unnamed>".into(),
                    (true, Some(action)) => action.name.to_string_lossy().into_owned(),
                };
                let here = self.cell();
                format!("{SETS_UP} invalid destination vertex [{cell}], object [{name}], action [{does}], current vertex [{here}]")
            }
            Trouble::Lost => format!("{SETS_UP} cannot recover destination vertex for object [{name}], forcing standstill"),
            Trouble::NoCellForCell => {
                format!("{SETS_UP} cannot find an accessible vertex near destination [{cell}] for object [{name}], forcing standstill")
            }
            Trouble::NowhereNear => format!("{LOOKS_AROUND} invalid source vertex [{cell}] for object [{name}]"),
            Trouble::NoSuchCell => format!("! [CMovementManager::set_level_dest_vertex] ignoring invalid level vertex id [{cell}] for object [{name}]"),
            Trouble::NoNearest => format!("{LOOKS_AROUND} cannot find an accessible vertex for object [{name}]"),
            Trouble::NoOther => format!("{LOOKS_AROUND} cannot find an accessible replacement vertex for object [{name}]"),
        };
        log(line.as_bytes());
    }

    unsafe fn with_moves<T>(&self, work: impl FnOnce(&moves::CHost) -> T) -> T {
        work(&moves::CHost::new((&raw const *self).cast_mut().cast(), answer_moves, self.level(), self.walker.movement.npc(), self.journey))
    }

    /// `is_new`: with what is wanted of him now
    unsafe fn go_on(&self, is_new: bool) {
        self.with_moves(|host| moves::ffi::xr_rs_stalker_moves_go_on(self.moves, is_new.into(), host));
    }

    pub(super) unsafe fn go_to_cell(&self, cell: u32) {
        self.with_moves(|host| moves::ffi::xr_rs_stalker_moves_go_to_cell(self.moves, cell, host));
    }

    /// `set_nearest_accessible_position`
    pub(super) unsafe fn go_near(&self, place: Vec3, cell: u32) {
        self.with_moves(|host| moves::ffi::xr_rs_stalker_moves_go_near(self.moves, &place, cell, host));
    }

    pub(super) unsafe fn stay_near(&self) {
        self.with_moves(|host| moves::ffi::xr_rs_stalker_moves_stay(self.moves, host));
    }

    unsafe fn with_detours<T>(&self, body: *mut Mover, to: *mut Vec3, time: f32, work: impl FnOnce(&Detours, &detours::CHost) -> T) -> T {
        let pass = Pass { him: self, body, to, time };
        let movement = self.walker.movement;
        let own = (&raw const pass).cast_mut().cast();
        let host = detours::CHost::new(own, answer_detours, footprint, find, self.journey, movement.npc(), movement.level(), now(), self.cell());
        work(&self.walker.detours, &host)
    }

    /// He may go there: `accessible`
    unsafe fn may_be(&self, cell: u32, place: &Vec3) -> bool {
        let movement = self.walker.movement;
        movement::xr_rs_movement_may_enter(movement, cell, EPS_L) && movement::xr_rs_movement_may_stand(movement, place, EPS_L)
    }

    /// May he go on, or has he to wait for a door? Scripts open them.
    unsafe fn waits_for_no_door(&self) -> bool {
        self.walker.doors.get().is_none_or(|keeper| keeper.goes_on(self.journey.wanted_speed()))
    }

    /// `is_going_through`: how far it is on his way to a door
    pub(crate) fn way_through(&self, door: &Matrix, side: Vec3, most: f32) -> f32 {
        let way = self.journey.smooth();
        let (points, at) = (way.points(), way.at());
        if !self.journey.is_actual() || points.is_empty() || at as usize >= points.len() - 1 {
            return -1.0;
        }
        steering::distance_through(points, at, door, side, most)
    }

    /// `is_object_on_the_way`
    pub(super) unsafe fn is_in_the_way(&self, object: Object, distance: f32) -> bool {
        let way = self.journey.smooth();
        let points = if self.journey.is_actual() { way.points() } else { &[] };
        let place = object.position();
        moves::ffi::xr_rs_stalker_moves_is_blocked(self.moves, points.as_ptr(), points.len() as u32, way.at(), &place, distance) != 0
    }

    // ---- smart covers ----

    /// The rules of smart covers do something with him.
    unsafe fn follow_rules(&self, game: impl Fn(Ask) -> u32, rules: impl FnOnce(&Himself, Game<Ask>)) {
        let answer = |what, _, _| {
            if what == Ask::Follow {
                self.go_on(false);
                return 0;
            }
            game(what)
        };
        self.with_himself(|himself| himself.visit(Game(&answer), |game| rules(himself, game)));
    }

    /// The loophole of these orders. He may have to choose it first.
    unsafe fn loophole<'a>(&self, orders: &Orders) -> Option<&'a Loophole> {
        self.with_himself(|himself| himself.loophole(orders)).as_ref()
    }

    unsafe fn loophole_name(&self, orders: &Orders) -> Name {
        self.loophole(orders).map_or(Name::NONE, |loophole| loophole.name)
    }

    /// What he does in a cover, as far as he is where he shall be: `get_current_smart_cover`
    pub(crate) unsafe fn cover_here(&self) -> Option<&Cover> {
        let (now, wanted) = (self.moves.now(), self.moves.wanted());
        if now.cover_name() == wanted.cover_name() { now.cover() } else { None }
    }

    /// `get_current_loophole`
    pub(crate) unsafe fn loophole_here(&self) -> Option<&Loophole> {
        self.cover_here()?;
        let (now, wanted) = (self.moves.now(), self.moves.wanted());
        (self.loophole_name(now) == self.loophole_name(wanted)).then(|| self.loophole(now)).flatten()
    }

    /// The slot of what he holds, or would take
    pub(crate) unsafe fn slot_ready(&self) -> u32 {
        let held = self.active();
        self.look_at(if held.is_null() { self.best_weapon() } else { held }).slot
    }

    pub(crate) unsafe fn choose_with(&self, script: Callback) {
        *self.walker.chooser.get() = script;
    }

    /// `update`
    pub(super) unsafe fn walk(&self) {
        if self.object.goes() {
            return;
        }
        let game = |what| {
            match what {
                Ask::WalkOn => {
                    if self.journey.is_enabled() {
                        self.go_on(true);
                    }
                }
                Ask::EnterCover => {
                    if !self.moves.visit().is_entering.get() {
                        self.reach_entrance();
                    }
                }
                Ask::WalkBetween => self.walk_between(),
                Ask::ChooseAction => self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_choose(plans, host)),
                _ => {}
            }
            0
        };
        self.follow_rules(game, |_, game| rules::update(game));
    }

    unsafe fn with_route<T>(&self, work: impl FnOnce(&routes::CHost) -> T) -> T {
        let random = dice();
        let own = (&raw const *self).cast_mut().cast();
        self.with_himself(|himself| work(&routes::CHost::new(own, answer_route, himself, self.level(), random)))
    }

    unsafe fn with_plans<T>(&self, work: impl FnOnce(&CoverPlans, &cover_plans::CHost) -> T) -> T {
        let random = dice();
        let own = (&raw const *self).cast_mut().cast();
        let is_logged = tells_acts();
        self.with_himself(|himself| {
            let route = routes::CHost::new(own, answer_route, himself, self.level(), random);
            work(&self.walker.plans, &cover_plans::CHost::new(own, answer_plans, random, himself, &route, is_logged))
        })
    }

    fn route(&self) -> &routes::Route {
        &self.moves.visit().route
    }

    unsafe fn find_route(&self) {
        self.with_route(|host| routes::ffi::xr_rs_smart_route_refresh(self.route(), host));
    }

    /// `current_transition().animation()`: any animation that gets him to the next loophole
    unsafe fn next_step(&self) -> &Step {
        self.find_route();
        let random = dice();
        let passage = routes::ffi::xr_rs_smart_route_passage(self.route());
        (*passage).step(None, &mut *random).expect("a way between loopholes has animations")
    }

    /// `test_pick`: does nothing solid stand between him and the entrance?
    unsafe fn sees_entrance(&self, entrance: Vec3) -> bool {
        let raise = |place: Vec3| Vec3 { y: place.y + EYES, ..place };
        let start = raise(self.object.position());
        let way = raise(entrance).sub(start);
        let distance = way.magnitude();
        if distance <= EPS_L || distance.is_nan() {
            return true;
        }
        let ray = RayDefs { start, dir: way.normalize(), range: distance, flags: OPT_CULL, target: target::STATIC };
        let mut range = distance;
        each_hit(&ray, null_mut(), |hit| {
            let through = sees_through(hit.object, hit.element);
            if through < 1.0 {
                range = hit.range;
                return false;
            }
            true
        });
        range == distance
    }

    unsafe fn begin_animation_at(&self, place: Vec3, direction: Vec3) {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let right = up.cross(direction).normalize();
        let form = Matrix::from_axes(right, up, direction, place);
        animations::ffi::xr_rs_stalker_animations_set_place(self.animations, &form);
    }

    /// `bind_global_selector`: the plans of the cover choose his animations.
    unsafe fn be_led(&self) {
        self.animations.lead(Led::Inside);
        let now = self.moves.now();
        if let Some(cover) = now.cover() {
            let loophole = self.loophole(now).expect("he is at a loophole");
            self.begin_animation_at(place_of(cover, loophole), direction_into(cover, loophole));
        }
    }

    unsafe fn be_free(&self) {
        self.animations.lead(Led::Not);
        animations::ffi::xr_rs_stalker_animations_set_place(self.animations, null());
    }

    /// By which loophole he goes in to get to the one that is wanted
    unsafe fn entrance(&self) -> &Loophole {
        let wanted = self.moves.wanted();
        if let Some(loophole) = self.loophole(wanted).filter(|loophole| loophole.can_enter) {
            return loophole;
        }
        let mut next = null();
        self.with_route(|host| routes::ffi::xr_rs_smart_route_next(self.route(), host, &mut next));
        if next.is_null() {
            stop(format!("no way into cover [{}]", shown(wanted.cover_name())).as_bytes());
        }
        &*next
    }

    /// `enter_smart_cover`: he is inside.
    unsafe fn be_inside(&self) {
        let (now, wanted) = (self.moves.now(), self.moves.wanted());
        let loophole: *const Loophole = self.entrance();
        self.be_led();
        let (cover, entered) = self.walker.entered.get();
        if now.cover().is_none() && cover != Name::NONE && (wanted.cover_name() != cover || self.loophole_name(wanted) != entered) {
            now.go_into(cover);
            now.go_to(entered);
        } else {
            self.go_on_in_cover();
            if self.loophole(wanted).is_some_and(|wanted| core::ptr::eq(loophole, wanted)) {
                now.fire_as(wanted);
            }
        }
        self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_begin(plans, host));
    }

    /// `reach_enter_location`
    unsafe fn reach_entrance(&self) {
        let (now, wanted) = (self.moves.now(), self.moves.wanted());
        now.path.set(ALONG_LEVEL);
        now.smooth.set(SMOOTH);
        now.mental.set(wanted.mental.get());
        now.body.set(wanted.body.get());
        now.movement.set(wanted.movement.get());

        let cover = wanted.cover().expect("a cover is wanted");
        let loophole = self.entrance();
        let place = cover.form().transform_tiny(self.next_step().place);
        let cell = here::level(|level, _| level.find_vertex(u32::MAX, place)).unwrap_or(u32::MAX);
        let spot = Cell::new(Spot { cell, place });
        let direction = direction_into(cover, loophole);
        let near = self.moves.visit().near.get();
        let game = |what| {
            let Spot { cell, place } = spot.get();
            match what {
                Ask::IsFree => return self.may_be(cell, &place).into(),
                Ask::GoNear => {
                    xr_rs_steer_settle(self.level(), self.walker.movement.npc(), spot.as_ptr());
                }
                Ask::GoToEntrance => {
                    self.walker.movement.go_to_cell(cell);
                    now.set_place(Some(place));
                    now.set_direction(Some(direction));
                }
                Ask::LookAlongEntrance => self.looks.set(Look::new(sort::DIRECTION, direction, 0, true, false)),
                Ask::HasRifle => {
                    let held = self.look_at(self.active());
                    return (held.object.is_some() && held.slot == RIFLES).into();
                }
                Ask::AreHandsReady => return self.has_handled().into(),
                Ask::TakeWeapon => self.handle(act::IDLE, self.best_weapon()),
                Ask::FaceEntrance => self.begin_animation_at(place, direction),
                Ask::IsAnimated => return (self.next_step().is_animated != 0).into(),
                Ask::BeInside => self.be_inside(),
                Ask::PlayEntrance => self.play_entrance(),
                _ => {}
            }
            0
        };
        self.follow_rules(game, |_, game| rules::reach_entrance(near, game));
    }

    unsafe fn play_entrance(&self) {
        self.looks.set(Look::new(sort::ANIMATION_DIRECTION, Vec3::ZERO, 0, true, false));
        self.show_hits(false);
        self.moves.visit().is_entering.set(true);
        let wanted = self.moves.wanted();
        self.walker.entered.set((wanted.cover_name(), self.loophole_name(wanted)));
        self.walker.entrance.set(models::motion(self.motions(), text_of(self.next_step().animation)));
        self.animations.lead(Led::Entering);
    }

    /// `on_smart_cover_exit`
    unsafe fn leave_cover(&self) {
        self.show_hits(true);
        routes::ffi::xr_rs_smart_route_end(self.route());
        self.moves.visit().is_between.set(false);
        self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_end(plans, host));
        self.be_free();
        self.moves.now().leave_cover();
        self.go_on(false);
    }

    /// `go_next_loophole`
    unsafe fn go_on_in_cover(&self) {
        let (now, wanted) = (self.moves.now(), self.moves.wanted());
        let mut next = null();
        let step = self.with_route(|host| routes::ffi::xr_rs_smart_route_next(self.route(), host, &mut next));
        match step {
            Next::Stay => {}
            Next::Enter => {
                now.go_into(wanted.cover_name());
                now.go_to((*next).name);
            }
            Next::Leave => {
                now.leave_cover();
                self.leave_cover();
            }
            Next::Change => now.go_to((*next).name),
        }
    }

    fn next_loophole(&self) -> (&Cover, &Loophole) {
        let cover = self.moves.now().cover().expect("he is in a cover");
        // SAFETY: the loophole belongs to the cover.
        let loophole = unsafe { routes::ffi::xr_rs_smart_route_loophole(self.route(), cover).as_ref() };
        (cover, loophole.expect("the way goes on in this cover"))
    }

    /// `start_non_animated_loophole_change`
    unsafe fn walk_to_loophole(&self) {
        self.be_free();
        self.moves.visit().is_between.set(true);
        self.walk_between();
    }

    /// `non_animated_change_loophole`
    unsafe fn walk_between(&self) {
        let near = self.moves.visit().near.get();
        let game = |what| {
            match what {
                Ask::PrepareWalk => self.prepare_walk(),
                Ask::IsLeaving => {
                    self.find_route();
                    return self.route().leaves().into();
                }
                Ask::LookAtLoophole => {
                    let (cover, loophole) = self.next_loophole();
                    self.looks.set(Look::new(sort::DIRECTION, direction_into(cover, loophole), 0, true, false));
                }
                Ask::GoOn => self.go_on_in_cover(),
                Ask::FinishWalk => {
                    cover_plans::ffi::xr_rs_smart_plans_animation_ends(&self.walker.plans);
                    self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_update(plans, host));
                }
                _ => {}
            }
            0
        };
        self.follow_rules(game, |_, game| rules::walk_between(near, game));
    }

    /// `setup_movement_params`
    unsafe fn prepare_walk(&self) {
        self.find_route();
        let game = |what| {
            if what == Ask::SetNextPlace {
                let now = self.moves.now();
                now.body.set((*routes::ffi::xr_rs_smart_route_step(self.route())).body);
                let (cover, loophole) = self.next_loophole();
                self.walker.movement.go_to_cell(cover.cell(loophole));
                now.set_place(Some(place_of(cover, loophole)));
            }
            0
        };
        self.follow_rules(game, |_, game| rules::prepare_walk(game));
    }

    // ---- his animations in a cover ----

    /// The motion of his whole body. `moves`: does it move him?
    pub(super) unsafe fn motion_in_cover(&self, how: Led, moves: &mut bool) -> u32 {
        if how == Led::Entering {
            if !self.does_live() {
                return NO_MOTION;
            }
            *moves = true;
            return self.walker.entrance.get();
        }
        *moves = true;
        self.play_faster();
        let animation = self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_animation(plans, host));
        if animation == Name::NONE {
            return animations::ffi::xr_rs_stalker_animations_choose_whole(self, moves).0;
        }
        models::motion(self.motions(), text_of(animation))
    }

    /// `modify_cover_animation`: what he plays has to end when the plans want it.
    unsafe fn play_faster(&self) {
        let Some(blend) = self.animations.whole_blend().cast_mut().as_mut() else { return };
        let speed = models::usual_speed(self.motions(), blend.motion_id);
        let left = blend.time_total - blend.time_current - FRAME;
        blend.speed = self.with_plans(|plans, host| cover_plans::ffi::xr_rs_smart_plans_speed(plans, speed, left, host));
    }

    pub(super) unsafe fn cover_motion_ends(&self, how: Led) {
        if how != Led::Entering {
            return cover_plans::ffi::xr_rs_smart_plans_animation_ends(&self.walker.plans);
        }
        self.moves.visit().is_entering.set(false);
        if self.moves.wanted().cover().is_some() {
            self.be_inside();
        } else if self.moves.now().cover().is_none() {
            self.be_free();
        }
    }

    /// Does the hit do anything? One in a cover only tells his plans and scripts.
    pub(super) unsafe fn does_hit_count(&self, hit: &Blow) -> bool {
        if !self.walker.hears_hits.get() {
            return true;
        }
        cover_plans::ffi::xr_rs_smart_plans_hit(&self.walker.plans, now());
        if self.does_live() {
            self.tell_of_hit(hit);
        }
        false
    }
}

/// How he differs from others on their way
impl Habits for Parts {
    unsafe fn build_level_way(&self, _: &Movement) {
        self.with_detours(null_mut(), null_mut(), 0.0, |detours, host| detours::ffi::xr_rs_stalker_detours_find_way(detours, host));
    }

    unsafe fn is_built(&self) {
        moves::ffi::xr_rs_stalker_moves_new_path(self.moves);
    }

    unsafe fn avoids(&self) -> (*const u32, u32) {
        let mut count = 0;
        // Valid until he goes or looks for a way
        let cells = self.with_detours(null_mut(), null_mut(), 0.0, |detours, host| detours::ffi::xr_rs_stalker_detours_cells(detours, host, &mut count));
        (cells, count)
    }

    unsafe fn go_to_cell(&self, _: &Movement, cell: u32) {
        Parts::go_to_cell(self, cell);
    }

    unsafe fn moves(&self, _: &Movement, body: *mut Mover, to: &mut Vec3, time: f32) {
        self.with_detours(body, to, time, |detours, host| detours::ffi::xr_rs_stalker_detours_go(detours, host));
    }

    unsafe fn speed_ahead(&self, _: &Movement) -> f32 {
        self.target_speed()
    }

    unsafe fn begins_again(&self) {
        (&raw mut (*self.body).speed).write_unaligned(PI_MUL_2);
        (&raw mut (*self.head).speed).write_unaligned(3.0 * PI_DIV_2);
        moves::ffi::xr_rs_stalker_moves_reset(self.moves);
        cover_plans::ffi::xr_rs_smart_plans_reset(&self.walker.plans);
        moves::ffi::xr_rs_stalker_orders_own(self.moves.wanted(), self.it);
    }

    unsafe fn reads(&self, section: *const c_char) {
        moves::ffi::xr_rs_stalker_moves_read(self.moves, self.journey.smooth(), lines_of_config(), section);
    }

    unsafe fn zones_changed(&self, me: &Movement) {
        Usual.zones_changed(me);
        if self.moves.now().place().is_some_and(|place| !me.may_stand(place, EPS_L)) {
            self.stay_near();
        }
        self.fighter.doubt_cover();
    }
}

/// Declared for C++ in `src/xrGame/xr_rs_stalker_game.h`.
#[allow(clippy::missing_safety_doc)]
mod ffi {
    

    macro_rules! entries {
        ($(fn $name:ident($him:ident $(, $arg:ident: $type:ty)*) $(-> $result:ty)? $body:block)*) => {$(
            #[no_mangle]
            pub unsafe extern "C-unwind" fn $name($him: &Parts $(, $arg: $type)*) $(-> $result)? $body
        )*};
    }

    entries! {
        // The cover in which he is, or null
    }
}

/// A function on the stack that scripts gave, with what it is told first. 0: none
pub(crate) unsafe fn chooser(l: *mut crate::scripts::lua::State, function: c_int, with: c_int) -> Callback {
    if function == 0 { Callback::default() } else { Callback::at(l, function, with) }
}
