//! Crows circle over corpses or the player and caw, until somebody shoots them. From `ai/crow/ai_crow.cpp`.

use super::{put, HEARS, SEEN_BY_NPCS};
use crate::area::{self, target, RayDefs};
use crate::cdb::OPT_FULL_TEST;
use crate::crews;
use crate::file_system::game::files;
use crate::graphics::hands::{self as models, Blend, Moves};
use crate::handles::{Sound, ONCE};
use crate::items::bag::Carried;
use crate::materials;
use crate::math::{Matrix, Vec3};
use crate::mutants::settings::needed;
use crate::net_packet::NetPacket;
use crate::player::Player;
use crate::object::{Kind, Object};
use crate::physics::hands as bodies;
use crate::scripts::listeners::Event;
use crate::weather_config::Section;
use crate::things::owner;
use crate::whole::{everybody, Deed, Me, What, Whole};
use core::cell::Cell;
use core::ffi::CStr;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::mem::offset_of;
use std::ffi::CString;

/// `ECrowStates`
mod is {
    pub const UNDEFINED: i32 = -1;
    pub const DEATH_FALL: i32 = 0;
    pub const DEATH_DEAD: i32 = 1;
    pub const FLY_IDLE: i32 = 2;
    pub const FLY_UP: i32 = 3;
}

/// `flPassable` and `flActorObstacle` of a material
const PASSABLE: u32 = 1 << 7;
const ACTOR_OBSTACLE: u32 = 1 << 12;
/// `ID_Cycle_Safe`
const NO_MOTION: u32 = u32::MAX;
/// `MAX_ANIM_COUNT`, `MAX_SND_COUNT`
const MOST: usize = 8;

/// `name`, and `name_0` to `name_7`: at most eight of those that there are
fn all_of<T>(name: &str, find: impl Fn(&CStr) -> Option<T>) -> Vec<T> {
    let with = |ending: &str| CString::new(format!("{name}{ending}")).unwrap();
    let mut all: Vec<T> = find(&with("")).into_iter().collect();
    for i in 0..MOST {
        if all.len() < MOST {
            all.extend(find(&with(&format!("_{i}"))));
        }
    }
    assert!(!all.is_empty(), "a crow has no {name}");
    all
}

/// Motions of its model
#[derive(Default)]
struct Motions {
    fall: Vec<u32>,
    land: Vec<u32>,
    lie: Vec<u32>,
    fly_up: Vec<u32>,
    fly: Vec<u32>,
}

/// What a crow has in its config
#[derive(Clone, Copy)]
struct Nature {
    speed: f32,
    turn_speed: f32,
    goal_delta: f32,
    min_height: f32,
    goal_variety: Vec3,
    idle_sound_delta: f32,
}

/// `CAI_Crow`. The game may come back to it while it is asked for something, so all that changes then is in cells.
#[repr(C)]
pub struct Crow {
    // The rig looks at these: oracle/rules/creatures.cpp
    state: Cell<i32>,
    next_state: Cell<i32>,
    goal: Cell<Vec3>,
    /// Until it takes another goal
    goal_time: Cell<f32>,
    /// Until it caws
    idle_sound_time: Cell<f32>,
    /// Heading, pitch and bank in the air
    angles: Cell<Vec3>,
    /// By how much the heading changes
    turn: Cell<f32>,
    /// Where it was before it last flew on
    before: Cell<Vec3>,
    /// The last frame in which it was drawn
    seen_in: Cell<u32>,

    /// The last frame in which it flew on
    moved_in: Cell<u32>,
    /// It is to lie still from now on. Whoever moves the bones on says so, in any thread.
    has_landed: AtomicBool,
    nature: Nature,
    motions: Motions,
    caws: Vec<Sound>,
    me: Me,
}

const _: () = assert!(offset_of!(Crow, before) == 44 && offset_of!(Crow, seen_in) == 56);

impl Crow {
    fn new(me: Me) -> Crow {
        let nature = Nature {
            speed: 5.0,
            turn_speed: 0.2,
            goal_delta: 10.0,
            min_height: 40.0,
            goal_variety: Vec3::new(10.0, 10.0, 100.0),
            idle_sound_delta: 10.0,
        };
        // The last argument of the C++ was drawn first.
        let [z, y, x] = [(); 3].map(|_| 10.0 * (super::random().rand_f() - super::random().rand_f()));
        Crow {
            state: Cell::new(is::UNDEFINED),
            next_state: Cell::new(is::FLY_IDLE),
            goal: Cell::new(Vec3::new(x, y, z)),
            goal_time: Cell::new(0.0),
            idle_sound_time: Cell::new(nature.idle_sound_delta),
            angles: Cell::new(Vec3::ZERO),
            turn: Cell::new(0.0),
            before: Cell::new(Vec3::ZERO),
            seen_in: Cell::new(0),
            moved_in: Cell::new(0),
            has_landed: AtomicBool::new(false),
            nature,
            motions: Motions::default(),
            caws: Vec::new(),
            me,
        }
    }

    /// `Load`
    fn load(&mut self, from: &Section) {
        self.caws = all_of(r"monsters\crow\idle", |name| files().exists(Some(c"$game_sounds$"), &[name.to_bytes(), b".ogg"].concat()).then(|| Sound::new(name)));
        let part = self.random_half();
        let [x, y, z] = needed(from, c"goal_variability");
        self.nature = Nature {
            speed: needed(from, c"speed"),
            turn_speed: needed(from, c"angular_speed"),
            goal_delta: needed(from, c"goal_change_delta"),
            min_height: needed(from, c"min_height"),
            goal_variety: Vec3::new(x, y, z),
            idle_sound_delta: needed(from, c"idle_sound_delta"),
        };
        let delta = self.nature.idle_sound_delta;
        self.idle_sound_time.set(delta + delta * part);
    }

    /// `net_Spawn`
    fn begin(&mut self, is_alive: bool) {
        let model = unsafe { self.moves() };
        let motions = |name| {
            all_of(name, |name| {
                let motion = unsafe { models::motion(model, name.as_ptr()) };
                (motion != NO_MOTION).then_some(motion)
            })
        };
        self.motions = Motions {
            fall: motions("death"),
            land: motions("death_drop"),
            lie: motions("death_idle"),
            fly_up: motions("fly_fwd"),
            fly: motions("fly_idle"),
        };
        self.moved_in.set(0);
        self.seen_in.set(0);
        let (state, next) = if is_alive { (is::FLY_IDLE, is::FLY_IDLE) } else { (is::DEATH_FALL, is::DEATH_DEAD) };
        self.state.set(state);
        self.next_state.set(next);
    }

    fn one_of<'a, T>(&self, all: &'a [T]) -> &'a T {
        &all[super::random().rand_i_range(0, all.len() as i32) as usize]
    }

    fn play(&self, motions: &[u32], tells_end: bool) {
        let motion = *self.one_of(motions);
        let whom = if tells_end { (&raw const self.has_landed).cast_mut().cast() } else { null_mut() };
        unsafe { models::play_told(self.moves(), motion, true, motion_ends, whom) }
    }

    unsafe fn moves(&self) -> Moves {
        models::moves(self.me.model())
    }

    /// `switch2_*`: how it looks in a state
    fn show(&self, state: i32) {
        match state {
            is::FLY_UP => self.play(&self.motions.fly_up, false),
            is::FLY_IDLE => self.play(&self.motions.fly, false),
            is::DEATH_FALL => self.play(&self.motions.fall, true),
            is::DEATH_DEAD => {
                unsafe { self.me.object.set_in_tree(SEEN_BY_NPCS, true) }
                self.play(&self.motions.land, false)
            }
            _ => {}
        }
    }

    /// `UpdateWorkload`: it flies or falls on, once in a frame. SAFETY: `form` is its place.
    unsafe fn go_on(&self, form: *mut Matrix, frame: u32, dt: f32) {
        if self.moved_in.replace(frame) == frame {
            return;
        }
        match self.state.get() {
            is::FLY_IDLE | is::FLY_UP => *form = self.fly(&*form, dt),
            is::DEATH_FALL => self.fall_on(),
            _ => {}
        }
    }

    /// `state_Flying`
    fn fly(&self, form: &Matrix, dt: f32) -> Matrix {
        let (mut angles, mut turn) = (self.angles.get(), self.turn.get());
        let step = self.nature.turn_speed * dt;
        let position = form.c;
        let mut offset = self.goal.get().sub(position);

        if offset.y > 1.0 {
            angles.y += step;
            if angles.y > 0.8 {
                angles.y = 0.8;
            }
        } else if offset.y < -1.0 {
            angles.y -= step;
            if angles.y < -0.8 {
                angles.y = -0.8;
            }
        } else {
            angles.y *= 0.95;
        }

        let ahead = Vec3::new(form.k.x, 0.0, form.k.z).normalize();
        offset.y = 0.0;
        offset = offset.normalize();
        let bend = (1.0 - ahead.dot(offset)) / 2.0 * step * 10.0;

        // The C++ wrote the cross product over one of its factors, so its y was made with the new x, which
        // is nothing, in place of the offset's. Crows have always chosen the side to turn to like that.
        let new_x = offset.y * ahead.z - offset.z * ahead.y;
        let side = offset.z * ahead.x - new_x * ahead.z;
        if side > 0.01 {
            turn = (turn * 9.0 + bend) * 0.1;
        } else if side < 0.01 {
            turn = (turn * 9.0 - bend) * 0.1;
        }
        angles.x += turn;
        angles.z = -turn * 9.0;
        self.angles.set(angles);
        self.turn.set(turn);
        self.before.set(position);

        let mut form = Matrix::from_hpb(angles.x, angles.y, angles.z);
        form.c = position.mad(form.k, self.nature.speed * dt);
        form
    }

    /// `state_DeathFall`
    fn fall_on(&self) {
        let shell = unsafe { self.me.shell() };
        let falls = !shell.is_null() && {
            let mut speed = Vec3::ZERO;
            unsafe { bodies::speed(shell, &mut speed) }
            !(speed.y > -0.001)
        };
        if self.has_landed.load(Relaxed) {
            self.play(&self.motions.lie, false);
            self.has_landed.store(false, Relaxed);
        }
        if !falls {
            self.next_state.set(is::DEATH_DEAD);
        }
    }

    /// A corpse, or else the player, but not through walls
    fn choose_goal(&self, form: &Matrix) {
        self.goal_time.set(self.goal_time.get() + self.about(self.nature.goal_delta));

        let own = form.c;
        let mut corpses = area::touching(own, 300.0);
        corpses.retain(|who| who.is(Kind::EntityAlive) && !crews::is_alive(*who));
        let corpse = (!corpses.is_empty()).then(|| self.one_of(&corpses).position());
        let player = super::actor().position();
        let mut goal = corpse.unwrap_or(player);
        if corpse.is_none() && own.distance_to(player) > 500.0 {
            self.goal_time.set(30.0);
        }

        let to_player = player.sub(own);
        let range = to_player.magnitude();
        for direction in [to_player.normalize(), form.k] {
            if let Some(distance) = unsafe { self.looks(own, direction, range) } {
                goal = own.mad(direction, distance);
            }
        }

        goal.y += self.nature.min_height;
        let variety = self.nature.goal_variety;
        let x = goal.x + variety.x * self.random_half();
        let y = goal.y + variety.y * self.random_half();
        let z = goal.z + variety.z * self.random_half();
        self.goal.set(Vec3::new(x, y, z));
    }

    /// `shedule_Update`. SAFETY: `form` is its place.
    unsafe fn update(&self, form: *mut Matrix, frame: u32, dt: f32) {
        let now = *form;
        self.think(&now, dt);
        for caw in self.caws.iter().filter(|caw| caw.plays()) {
            caw.move_to(&now.c);
        }
        if self.seen_in.get() != frame.wrapping_sub(1) {
            self.go_on(form, frame, dt); // nobody has drawn it
        }
    }

    fn think(&self, form: &Matrix, dt: f32) {
        let next = self.next_state.get();
        if next != self.state.get() {
            self.show(next);
            self.state.set(next);
        }
        let before = self.before.get().y;
        match self.state.get() {
            is::FLY_IDLE if form.c.y > before => self.next_state.set(is::FLY_UP),
            is::FLY_UP if form.c.y <= before => self.next_state.set(is::FLY_IDLE),
            is::DEATH_FALL => return self.fall_on(),
            is::DEATH_DEAD => return,
            _ => {}
        }
        if self.goal_time.get() <= 0.0 {
            self.choose_goal(form);
        }
        self.goal_time.set(self.goal_time.get() - dt);
        if self.idle_sound_time.get() <= 0.0 {
            self.idle_sound_time.set(self.about(self.nature.idle_sound_delta));
            unsafe { self.one_of(&self.caws).play_by_at(self.me.object.address(), &form.c, ONCE) }
        }
        self.idle_sound_time.set(self.idle_sound_time.get() - dt);
    }

    /// `GetPickResult`: how far away something is that it does not see through
    unsafe fn looks(&self, from: Vec3, dir: Vec3, range: f32) -> Option<f32> {
        let player = owner().filter(|who| who.is(Kind::Actor));
        let driver = player.and_then(Player::of);
        let is_none = |object: Object| {
            let is_useless = |kind| object.is(kind) && !Carried::of(object).is_useful();
            is_useless(Kind::ExplosiveRocket) || is_useless(Kind::Missile) || Some(object) == player || driver.is_some_and(|who| who.drives(object))
        };
        let ray = RayDefs { start: from, dir, range, flags: OPT_FULL_TEST, target: target::DYNAMIC | target::STATIC };
        let mut found = None;
        area::each_hit(&ray, self.me.object.address(), |hit| {
            let goes_on = match Object::new(hit.object) {
                Some(object) => is_none(object),
                None => materials::at(area::wall_material(hit.element)).is_some_and(|wall| wall.numbers().flags & (PASSABLE | ACTOR_OBSTACLE) != 0),
            };
            if !goes_on {
                found = Some(hit.range);
            }
            goes_on
        });
        found
    }

    /// `HitSignal`: it falls, or twitches if it lies there already.
    fn hit(&self) {
        if self.state.get() == is::DEATH_DEAD {
            self.play(&self.motions.land, false);
        } else {
            self.next_state.set(is::DEATH_FALL);
        }
    }

    fn random_half(&self) -> f32 {
        super::random().rand_f_range(-0.5, 0.5)
    }

    /// `delta`, and up to half of it more or less
    fn about(&self, delta: f32) -> f32 {
        delta + delta * self.random_half()
    }
}

/// The motion of its fall is over. SAFETY: whom it tells is null, or [`Crow::has_landed`] of the crow whose model this is.
unsafe extern "C-unwind" fn motion_ends(blend: *mut Blend) {
    if let Some(has_landed) = (*blend).callback_param.cast::<AtomicBool>().as_ref() {
        has_landed.store(true, Relaxed);
    }
}

impl Whole for Crow {
    const IS: u32 = crate::whole::is::WITHOUT_CELLS;

    const WANTS: u32 = What::Reads.bit() | What::Dies.bit() | What::Drawn.bit();

    unsafe fn new(me: Me) -> Crow {
        Crow::new(me)
    }

    unsafe fn does(it: *mut Crow, deed: Deed) -> bool {
        let me = (*it).me;
        let object = me.object;
        match deed.what {
            What::Reads => {
                me.usual(deed);
                object.set_in_tree(SEEN_BY_NPCS | HEARS, false);
                me.with_section_of_game(deed.text(), |section| (*it).load(section));
            }
            What::Comes => {
                if !me.usual(deed) {
                    return false;
                }
                me.show(true, true);
                models::keep_near(object.visual().cast(), true);
                let is_alive = super::health(object) > 0.0;
                (*it).begin(is_alive);
                // It has frames only once it is dead and has a body that falls.
                me.work(!is_alive);
                if !is_alive {
                    make_body(me);
                }
            }
            What::Dies => {
                me.usual(deed);
                me.work(true); // before the body, which also starts and stops the frames
                make_body(me);
                object.tell_death(Object::new(deed.with()));
            }
            What::Frame => {
                me.usual(deed);
                let shell = me.shell();
                if !shell.is_null() {
                    bodies::update(shell);
                    object.set_place(*bodies::frame(shell));
                }
            }
            What::Drawn => {
                let (frame, dt) = (super::frame(), me.now().1);
                (*it).go_on(&raw mut (*object.form()).place, frame, dt);
                (*it).seen_in.set(frame);
                me.usual(deed);
            }
            What::Think => {
                object.set_in_tree(SEEN_BY_NPCS, false);
                me.usual(deed);
                (*it).update(&raw mut (*object.form()).place, super::frame(), deed.which as f32 / 1000.0);
            }
            What::Exports => send(object, deed.packet()),
            What::Struck => {
                super::set_health(object, 0.0);
                (*it).hit();
            }
            What::Hit => {
                let mut hit = *deed.blow();
                let who = hit.who;
                hit.impulse /= 100.0;
                me.usual(Deed::hit_with(&mut hit));
                object.call_back_with_me(Event::Hit, who);
            }
            _ => return me.usual(deed),
        }
        true
    }
}

/// `CreateSkeleton`
unsafe fn make_body(me: Me) {
    let model = me.model();
    let shell = me.make_shell(false);
    bodies::set_material(shell, models::material(model, models::root(model)));
}

/// `net_Export`
unsafe fn send(object: Object, packet: &mut NetPacket) {
    put(packet.w_float(super::health(object)));
    put(packet.w_u32(everybody().server_time()));
    put(packet.w_u8(0));
    let place = object.place();
    put(packet.w_vec3([place.c.x, place.c.y, place.c.z]));
    let (yaw, pitch, _) = place.hpb();
    for angle in [yaw, yaw, pitch, 0.0] {
        put(packet.w_float(angle));
    }
    super::put_group(object, packet);
}
