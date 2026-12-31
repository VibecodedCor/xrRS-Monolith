//! What the controls of a mutant ask and do: `CControlCall`

use super::super::controls::host::{About, Ask, Ground, Host, Line, Part, Place, Somebody, Trouble, Whom};
use super::super::controls::path::Follow;
use super::super::controls::motions::Blow;
use super::super::controls::Game as Steering;
use super::super::kind::Event;
use super::*;
use crate::area::{pick, target};
use crate::configs::log;
use crate::navigation::here::nearest_reachable;
use crate::navigation::steering::pitch_of_ground;

/// `EEventType`
const PATH_UPDATED: u32 = 20;
const MELEE_JUMP_ENDS: u32 = 18;
/// `MonsterSound::eMonsterSoundAttackHit`
const ATTACK_HITS: u32 = 4;
/// How far it looks for a cell that it can reach
const REACHES: f32 = 30.0;

unsafe extern "C-unwind" fn ask(ctx: *mut c_void, what: Ask, a: u32, b: u32) -> u32 {
    Beast::of(ctx).steering_asks(what, a, b)
}

unsafe extern "C-unwind" fn about(ctx: *mut c_void, what: About, place: &Vec3, a: u32) -> u32 {
    let beast = Beast::of(ctx);
    match what {
        About::IsAccessible => beast.zones().allow_place(*place).into(),
        About::NodeAhead => beast.zones().straight_on(beast.cell(), beast.place(), *place),
        About::FindsWay => beast.finds_way(*place, a).into(),
        About::JumpTime => beast.leap_time(place).to_bits(),
        About::Jump => {
            beast.leaps(place, f32::from_bits(a));
            0
        }
    }
}

unsafe extern "C-unwind" fn whom(ctx: *mut c_void, what: Whom, who: Somebody, a: u32) -> u32 {
    let beast = Beast::of(ctx);
    let object = beast.object;
    match what {
        Whom::IsJumpedAtOnce => beast.with_kind(|kind, call| kind.jumps_up(call, who)).unwrap_or(false).into(),
        Whom::IsHit => {
            let range = f32::from_bits(a);
            let hit = pick(center(object), object.direction(), range, target::OBJECT, &[object.address()]);
            hit.is_some_and(|hit| hit.object.cast_const() == who && hit.range < range).into()
        }
    }
}

unsafe extern "C-unwind" fn place_of(_: *mut c_void, what: Place, who: Somebody, place: &mut Vec3) {
    let object = object(who);
    *place = match what {
        Place::Feet => object.position(),
        Place::Middle => center(object),
        Place::Head => head_of(object),
        Place::RootBone => {
            let bones = bones(object);
            bone_place(object, bones, models::root(bones)).c
        }
    };
}

unsafe extern "C-unwind" fn enemy(ctx: *mut c_void) -> Somebody {
    Beast::of(ctx).knows.shown.enemy.get()
}

unsafe extern "C-unwind" fn motion_named(ctx: *mut c_void, name: *const c_char, is_cycle: u32) -> Motion {
    let moves = Beast::of(ctx).moves();
    if is_cycle != 0 { models::motion(moves, name) } else { models::any_motion(moves, name) }
}

unsafe extern "C-unwind" fn part_does(ctx: *mut c_void, which: u32, what: Part, a: u32, data: *const c_void) -> u32 {
    let beast = Beast::of(ctx);
    // A controller has its own orders for most of them.
    if which != part::PATH && !(which == part::ANIMATION_BASE && what == Part::Update) {
        if let Some(answer) = beast.with_kind(|kind, call| kind.steers(call, which, what, a, data)).flatten() {
            return answer;
        }
    }
    if which == part::PATH {
        match what {
            Part::BeginAgain => {
                beast.forgets_way();
                beast.controls.forget_orders();
            }
            Part::Update if a == 0 => beast.follows_orders(),
            _ => (),
        }
        return 1;
    }
    if which != part::ANIMATION_BASE {
        return 1;
    }
    beast.steers(|controls| match what {
        Part::BeginAgain => controls.begin_motions(beast.blows.get()),
        Part::Controls if a == part::ANIMATION => controls.get_motions(),
        Part::ControlsNoMore if a == part::ANIMATION => controls.lose_motions(),
        Part::Update if a != 0 => controls.update_motions(),
        Part::Hear => controls.motions_hear(a, data),
        _ => (),
    });
    1
}

unsafe extern "C-unwind" fn ends(blend: *mut models::Blend) {
    *(*blend).callback_param.cast::<bool>() = true;
}

unsafe extern "C-unwind" fn start_motion(ctx: *mut c_void, motion: Motion, of: u32) -> *mut Blend {
    let beast = Beast::of(ctx);
    models::play_part(beast.moves(), motion, ends, beast.controls.ended(of).as_ptr().cast()).cast()
}

unsafe extern "C-unwind" fn step_with(ctx: *mut c_void, motion: Motion, blend: *mut Blend) {
    Beast::of(ctx).steps_with(motion, blend);
}

unsafe extern "C-unwind" fn play_effect(ctx: *mut c_void, name: *const c_char, amount: f32, may_be_missing: bool) {
    models::play_effect(Beast::of(ctx).moves(), name, amount, may_be_missing);
}

// ---- where it may go, for its search

extern "C" fn allow_place(ctx: *mut c_void, place: *const Vec3) -> i32 {
    // SAFETY: of these: the mutant asks, and gives itself.
    unsafe { Beast::of(ctx).zones().allow_place(*place).into() }
}

extern "C" fn allow_cell(ctx: *mut c_void, cell: u32) -> i32 {
    unsafe { Beast::of(ctx).zones().allow_cell(cell).into() }
}

extern "C" fn nearest(ctx: *mut c_void, place: *const Vec3, found: *mut Vec3) -> u32 {
    unsafe {
        let (cell, there) = Beast::of(ctx).zones().nearest_or(*place, *found);
        *found = there;
        cell
    }
}

extern "C" fn straight_on(ctx: *mut c_void, cell: u32, from: *const Vec3, to: *const Vec3) -> u32 {
    unsafe { Beast::of(ctx).zones().straight_on(cell, *from, *to) }
}

extern "C" fn cover(ctx: *mut c_void, place: *const Vec3, found: *mut Spot) -> i32 {
    let beast = unsafe { Beast::of(ctx) };
    let Some(covers) = beast.controls.wanted_covers() else { return 0 };
    let (least, most, deviation, radius) = (covers.nearest, covers.farthest, covers.aside, covers.radius);
    unsafe {
        let there = beast.cover(&CoverWish { from: beast.place(), place: *place, least, most, deviation, radius, is_close: true });
        there.inspect(|&there| *found = there).is_some().into()
    }
}

extern "C" fn reachable(ctx: *mut c_void, place: *const Vec3) -> u32 {
    unsafe { nearest_reachable(Beast::of(ctx).cell(), *place, REACHES) }.unwrap_or(NONE)
}

unsafe extern "C-unwind" fn ground(ctx: *mut c_void, ground: *mut Ground) {
    let beast = Beast::of(ctx);
    let npc = CNpc::new(ctx, allow_place, allow_cell, nearest, straight_on, cover, reachable, game().random());
    ground.write(Ground { level: here::shown(), npc, at: Spot { cell: beast.cell(), place: beast.place() } });
}

unsafe extern "C-unwind" fn body_velocity(ctx: *mut c_void, velocity: &mut Vec3) {
    *velocity = Beast::of(ctx).velocity();
}

unsafe extern "C-unwind" fn strike(ctx: *mut c_void, who: Somebody, blow: &Blow) {
    let beast = Beast::of(ctx);
    beast.strikes(who, blow.power, blow.impulse, blow.impulse_dir, crate::hit::kind::WOUND, true);
}

unsafe extern "C-unwind" fn line(_: *mut c_void, section: *const c_char, n: u32, line: &mut Line) -> bool {
    let found = game().line(section, n);
    if let Some((name, value)) = found {
        (line.name, line.value) = (name, value);
    }
    found.is_some()
}

unsafe extern "C-unwind" fn has_section(_: *mut c_void, section: *const c_char) -> bool {
    has_section_in(crate::whole::game_config(), text(section))
}

unsafe extern "C-unwind" fn complain(ctx: *mut c_void, what: Trouble, name: *const c_char) {
    let name = text(name).to_string_lossy();
    match what {
        Trouble::NoAnimation => {
            let who = Beast::of(ctx).object.name();
            panic!("Error! No animation: {name} for monster {}", who.c_str().unwrap_or_default().to_string_lossy())
        }
        Trouble::NoMotion => panic!("{name}"),
        Trouble::NoFittingSpeed => panic!("probably incompatible speed ranges"),
    }
}

impl Beast {
    /// `real_speed`: of its body, or as it walks if that does not move by itself
    pub(super) unsafe fn real_speed(&self) -> f32 {
        let speed = self.body_speed();
        if speed < 0.0 { self.controls.walks() } else { speed }
    }

    pub(super) unsafe fn steering_host(&self) -> Host {
        Host {
            ctx: self.ctx(),
            ask,
            about,
            whom,
            place_of,
            enemy,
            motion_named,
            part: part_does,
            start_motion,
            step_with,
            play_effect,
            ground,
            body_velocity,
            strike,
            line,
            has_section,
            complain,
            form: self.object.form().cast(),
            mutant: &*self.common,
            settings: self.nature.as_ptr(),
            now: game().now(),
            passed: (*self.present.get()).since_drawn.get() as f32 / 1000.0,
        }
    }

    /// Has the controls do something, with the game as it is now.
    pub(super) unsafe fn steers<R>(&self, act: impl FnOnce(Steering) -> R) -> R {
        act(Steering { own: &self.controls, host: &self.steering_host() })
    }

    /// `CControlPathBuilder::update_schedule`
    unsafe fn follows_orders(&self) {
        // Its zones may have changed: it waits until it is sent to a place that it may go to.
        if let Some(Spot { cell, place }) = self.controls.ordered_place() {
            if !self.zones().allow_place(place) || cell != NONE && !self.zones().allow_cell(cell) {
                return;
            }
        }
        let is_cell = self.controls.ordered_place().is_some_and(|to| level(|graph| graph.valid(to.cell)));
        match self.controls.follow_orders(self.place(), is_cell) {
            Follow::Stays => return,
            Follow::Goes => (),
            Follow::HasBadTarget => {
                let name = self.object.name();
                let name = name.c_str().unwrap_or_default().to_bytes();
                log(&[b"! ignoring invalid level vertex id for object [", name, b"]"].concat());
            }
        }
        self.looks_for_way();
        self.steers(|controls| controls.tell_with(PATH_UPDATED, null()));
    }

    /// `build_special`: does it find a way straight to a place, right now?
    unsafe fn finds_way(&self, to: Vec3, velocities: u32) -> bool {
        if !self.zones().allow_place(to) {
            return false;
        }
        let cell = self.zones().straight_on(self.cell(), self.place(), to);
        if !level(|graph| graph.valid(cell)) || !self.zones().allow_cell(cell) {
            return false;
        }
        self.controls.go_at_once(self.place(), to, cell, velocities);
        self.looks_for_way();
        self.controls.has_new_way(game().now())
    }

    unsafe fn steering_asks(&self, what: Ask, a: u32, b: u32) -> u32 {
        let game = game();
        match what {
            Ask::IsAlive => self.life().is_alive().into(),
            Ask::IsScripted => self.is_scripted().into(),
            Ask::Wants => self.may_try(a).into(),
            Ask::TellActive => self.happens(Event::Starts, a, 0),
            Ask::CallScript => {
                self.tells_scripts(if a == MELEE_JUMP_ENDS { "_G.CMonsterOnMeleeJumpEnd" } else { "_G.CMonsterOnRunAttackEnd" });
                0
            }
            Ask::Roll => game.random().rand_i_range(0, a as i32) as u32,
            Ask::RollBetween => game.random().rand_i_range(a as i32, b as i32) as u32,
            Ask::SeesEnemy => self.sees_enemy().into(),

            Ask::MotionTime | Ask::MotionLength => {
                let moves = self.moves();
                (models::length(moves, a) / models::usual_speed(moves, a)).to_bits()
            }
            Ask::MotionSpeed => models::usual_speed(self.moves(), a).to_bits(),
            Ask::FindModel => 0, // It is asked for whenever it is needed.
            Ask::HasModel => (!self.object.visual().is_null()).into(),
            Ask::MoveTracks => {
                models::go_on(self.moves());
                0
            }

            Ask::GoWithSpeed => {
                (*self.present.get()).speed.set(f32::from_bits(a));
                0
            }
            Ask::IsMovedByMotion => self.object.is_led().into(),
            Ask::PitchOfGround => level(|graph| pitch_of_ground(graph, self.cell(), self.place(), self.object.direction())).to_bits(),
            Ask::IsNodeValid => level(|graph| graph.valid(a)).into(),
            Ask::IsNodeAccessible => self.zones().allow_cell(a).into(),
            Ask::IsGroundNear => {
                let range = f32::from_bits(a);
                let hit = pick(center(self.object), Vec3::new(0.0, -1.0, 0.0), range, target::STATIC, &[self.object.address()]);
                hit.is_some_and(|hit| hit.range < range).into()
            }
            Ask::IgnoreHits => {
                self.common.ignores_strikes.set(a != 0);
                0
            }
            Ask::SteerInAir => {
                self.steers_in_air(f32::from_bits(a));
                0
            },
            Ask::EndWound => {
                self.ends_wound();
                0
            },
            Ask::Threaten => self.happens(Event::Threatens, 0, 0),
            Ask::RealSpeed => self.real_speed().to_bits(),
            Ask::StrikeSound => {
                self.says(ATTACK_HITS, 0);
                0
            },
            Ask::NoteStrike => {
                self.melee.after_strike(a != 0);
                0
            }
            Ask::FightsArmedActor => self.fights_armed_player().into(),
            Ask::AimedPastBy => self.aimed_past_by().to_bits(),
            Ask::ShakeAim => self.shakes_aim().to_bits(),
            Ask::StopShaking => {
                self.stops_shaking();
                0
            }
        }
    }
}
