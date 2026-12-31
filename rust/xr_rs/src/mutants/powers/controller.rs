//! Controllers: whom one controls, how it pulls the player near and strikes, how it turns its head, and the animations of
//! its legs and torso: `CController`, `CControllerPsyHit`, `CControllerDirection` and `CControllerAnimation`

use crate::core_code::text;
use crate::handles::{Sound, TWO_D};
use crate::math::angle::{difference, normalize, normalize_signed};
use crate::math::scalar::{clamp, deg2rad, is_zero, min};
use crate::math::{Vec3, EPS_S, PI, PI_DIV_3, PI_DIV_4, PI_DIV_6, PI_MUL_3};
use crate::mutants::body::direction_to;
use crate::mutants::control::{on_the_right, VelocityParam};
use crate::mutants::controls::host::{Ask, Part, Place, Somebody};
use crate::mutants::controls::{event, news, part, velocity, Motion, Signal, Turned};
use crate::mutants::kind::{noise, sound, Call, Deed, Shown};
use crate::mutants::settings::{self, change, read_velocity, FromScript, Settings};
use crate::mutants::states::Ask as Wish;
use crate::weather_config::Section;
use core::cell::{Cell, OnceCell, RefCell};
use core::ffi::{c_char, c_void, CStr};

/// `SController`: C++ sees only the head.
#[repr(C)]
pub struct Controller {
    /// `head_orientation`: where it looks
    head: Turned,
    pub(in crate::mutants) settings: Cell<settings::Controller>,
    /// The distance from the config, for the attack itself. The one in the settings can be changed by scripts.
    least_distance: Cell<f32>,
    /// By a script: it does not pull the player by itself.
    pub(crate) is_vetoed: Cell<bool>,
    /// How fast it goes on its way, forwards and backwards
    speeds: [Cell<VelocityParam>; 2],
    sounds: OnceCell<Sounds>,
    /// `m_friend_community_overrides`
    friends: OnceCell<Vec<Vec<u8>>>,
    /// When it struck from afar last
    fired: Cell<u32>,
    /// When it let the player go last
    let_go: Cell<u32>,
    /// Which motion of the attack that pulls the player
    stage: Cell<usize>,
    is_in_danger: Cell<bool>,
    /// It has taken the weapon away.
    holds_weapon: Cell<bool>,
    motions: [Cell<Motion>; MOTIONS.len()],
    controlled: RefCell<Vec<Somebody>>,
}

/// What scripts change
impl Controller {
    /// How it pulls the actor from afar
    pub(crate) fn set_pull(&self, [damage, see_time, delay, distance]: [f32; 4]) {
        change(&self.settings, |all| {
            all.tube_damage.take(damage);
            all.tube_see_time.take(see_time);
            all.tube_delay.take(delay);
            all.tube_distance.take(distance);
        });
    }

    pub(crate) fn set_stamina_hit(&self, value: f32) {
        change(&self.settings, |all| all.stamina_hit.take(value));
    }
}

/// `CControllerAnimation::load`, `CControllerPsyHit::reinit`: legs that steal in each of the [`WAYS`], the torso that steals
/// and attacks, and the four stages of the attack that pulls the actor
const MOTIONS: [&CStr; 12] = [
    c"new_walk_steal_0",
    c"new_walk_steal_beack_0",
    c"steal_fwd_ls",
    c"steal_fwd_rs",
    c"steal_bwd_ls",
    c"steal_bwd_rs",
    c"new_torso_steal_0",
    c"new_torso_attack_0",
    c"psy_attack_0",
    c"psy_attack_1",
    c"psy_attack_2",
    c"psy_attack_3",
];
const TORSO: usize = 6;
const TORSO_ATTACK: usize = 7;
const FIRST_STAGE: usize = 8;

/// How far from where it looks it goes
const WAYS: [f32; 6] = [0.0, PI, PI_DIV_4, -PI_DIV_4, PI - PI_DIV_4, -(PI - PI_DIV_4)];

/// In ms, between two attacks from afar
const FIRE_DELAY: u32 = 2000;

struct Sounds {
    /// Heard by whom it hits
    hit: Sound,
    prepare: Sound,
    start: Sound,
    pull: Sound,
    /// Around the player, with where
    ends: [(Sound, Vec3); 2],
}

impl Sounds {
    fn new(hit: settings::Name) -> Sounds {
        let made = |name| Sound::new(name);
        Sounds {
            hit: sound(hit, noise::WORLD),
            start: made(c"monsters\\controller\\controller_first_hit"),
            pull: made(c"monsters\\controller\\controller_whoosh"),
            ends: [
                (made(c"monsters\\controller\\controller_final_hit_l"), Vec3::new(-1.0, 0.0, 1.0)),
                (made(c"monsters\\controller\\controller_final_hit_r"), Vec3::new(1.0, 0.0, 1.0)),
            ],
            prepare: made(c"monsters\\controller\\controller_tube_prepare"),
        }
    }
}

/// `SGlimpse`: from where to where the player is pulled
#[repr(C)]
pub(in crate::mutants) struct Glimpse {
    /// Their camera
    pub(in crate::mutants) from: Vec3,
    /// The eyes of the controller, or where the camera goes
    pub(in crate::mutants) to: Vec3,
    /// In so many seconds
    pub(in crate::mutants) time: f32,
}

/// `CControlAnimation::eAnimationHit`
const HIT_SIGNAL: u32 = 0;
/// What the legs, the torso and the whole body have played to the end
const ENDS: [u32; 3] = [event::ANIMATION_END, event::TORSO_END, event::LEGS_END];
/// `eControllerVelocityParameterMoveFwd`, `eControllerVelocityParameterMoveBkwd`
const WAY_SPEEDS: [(&CStr, u32); 2] = [(c"Velocity_MoveFwd", velocity::CUSTOM << 1), (c"Velocity_MoveBkwd", velocity::CUSTOM << 2)];
/// [`Controller::steers`]: C++ does that.
const NOT_MINE: u32 = u32::MAX;

fn stop(sound: &Sound) {
    if sound.plays() {
        sound.stop();
    }
}

impl Controller {
    pub(in crate::mutants) fn new(settings: settings::Controller) -> Controller {
        let no = || Cell::new(false);
        Controller {
            head: Turned::new(),
            settings: settings.into(),
            least_distance: 0.0.into(),
            speeds: [const { Cell::new(VelocityParam::NONE) }; 2],
            sounds: OnceCell::new(),
            friends: OnceCell::new(),
            fired: 0.into(),
            let_go: 0.into(),
            stage: 0.into(),
            is_in_danger: no(),
            is_vetoed: no(),
            holds_weapon: no(),
            motions: Default::default(),
            controlled: Default::default(),
        }
    }

    pub(in crate::mutants) fn load(&self, from: &Section) {
        let settings = settings::Controller::read(from);
        self.least_distance.set(settings.tube_distance);
        self.settings.set(settings);
        self.sounds.get_or_init(|| Sounds::new(settings.hit_sound));
        for (speed, (line, _)) in self.speeds.iter().zip(WAY_SPEEDS) {
            speed.set(read_velocity(from, line, true).unwrap_or(VelocityParam::NONE));
        }
        self.friends.get_or_init(|| {
            // SAFETY: it is a text of the config, if it is there.
            let list = if settings.friends.is_null() { c"" } else { unsafe { CStr::from_ptr(settings.friends) } };
            text::items(list, b',')
        });
    }

    /// `reinit`
    pub(in crate::mutants) fn begins(&self, call: &Call) {
        call.ask(Deed::ReadyBody, 0, 0);
        self.fired.set(0);
        for (speed, (_, id)) in self.speeds.iter().zip(WAY_SPEEDS) {
            call.tells_of(Deed::LearnWaySpeed, id, &mut speed.get());
        }
    }

    // ---- whom it controls ---------------------------------------------------------------

    fn each_controlled(&self, f: impl Fn(Somebody)) {
        let controlled = |i: usize| self.controlled.borrow().get(i).copied();
        let mut i = 0;
        while let Some(whom) = controlled(i) {
            f(whom);
            i += 1;
        }
    }

    /// `UpdateControlled`: it controls its enemy if that is another mutant that lets itself be controlled.
    fn control(&self, enemy: Somebody, call: &Call) {
        let most = usize::from(self.settings.get().most_controlled);
        if call.is_about(Deed::MayObey, enemy) && self.controlled.borrow().len() < most {
            self.controlled.borrow_mut().push(enemy);
            call.about(Deed::Obey, 0, 0, enemy);
        }
    }

    /// `InitThink`: it sees what those see whom it controls.
    pub(in crate::mutants) fn thinks(&self, call: &Call) {
        self.each_controlled(|whom| {
            call.about(Deed::LearnEnemy, 0, 0, whom);
        });
    }

    /// `FreeFromControl`
    pub(in crate::mutants) fn free_all(&self, call: &Call) {
        self.each_controlled(|whom| {
            call.about(Deed::BeFree, 0, 0, whom);
        });
        self.controlled.borrow_mut().clear();
    }

    /// `OnFreedFromControl`: that one is gone by itself.
    fn forget(&self, whom: Somebody) {
        let mut all = self.controlled.borrow_mut();
        if let Some(i) = all.iter().position(|&one| one == whom) {
            all.swap_remove(i);
        }
    }

    // ---- what it does -------------------------------------------------------------------

    /// `shedule_Update`
    pub(in crate::mutants) fn goes(&self, call: &Call) {
        if !call.is(Deed::IsAlive) {
            return;
        }
        if let Some(enemy) = call.host.enemy() {
            self.control(enemy, call);
        }
        if !self.is_vetoed.get() {
            self.try_to_pull(call);
        }
    }

    /// `can_tube_fire`, `tube_fire`
    pub(in crate::mutants) fn try_to_pull(&self, call: &Call) -> bool {
        let s = self.settings.get();
        let Some(enemy) = call.host.enemy() else { return false };
        let may = call.ask(Deed::SeenFor, 0, 0) >= s.tube_see_time
            && self.may_pull(call)
            && !(call.host.place_of(Place::Feet, enemy).distance_to(call.host.place()) < s.tube_distance);
        if may {
            call.game().activate(part::CUSTOM);
        }
        may
    }

    /// It is about to go away, or dead. Nobody else would give the player the view, the weapon and the HUD back.
    pub(in crate::mutants) fn stops_pulling(&self, call: &Call) {
        let game = call.game();
        if game.is_active(part::CUSTOM) {
            call.ask(Deed::LetGoOfPlayer, 0, 0);
            game.deactivate(part::CUSTOM);
        }
    }

    /// `HitEntity`: the player drops the weapon if they are too tired.
    pub(in crate::mutants) fn tires(&self, call: &Call) {
        let hit = self.settings.get().stamina_hit;
        call.ask(Deed::TirePlayer, hit.to_bits(), 0);
        if f32::from_bits(call.ask(Deed::PlayerPower, 0, 0)) < hit && !call.is(Deed::DropWeapon) {
            call.ask(Deed::LoseWeapon, 0, 0);
        }
    }

    /// `CStateManagerController`
    pub(in crate::mutants) fn answers(&self, call: &Call, what: Wish, a: u32, place: Vec3) -> u32 {
        match what {
            Wish::DoFeelDanger if self.is_in_danger.replace(a != 0) != (a != 0) => self.switch(call),
            Wish::DoRunLooking => {
                let turned = f32::from_bits(call.ask(Deed::HeadTurned, 0, 0));
                let head = call.host.place_of(Place::Head, call.me);
                call.tells(Deed::TurnHead, &mut head_turn(head, place, call.game().heading(), turned));
            }
            _ => {}
        }
        0
    }

    /// What controls its body, where a controller is not like the others: its animations, its head, and the attack that pulls
    /// the player
    ///
    /// # Safety
    /// `data` must be what goes with the event if it hears one.
    pub(in crate::mutants) unsafe fn steers(&self, call: &Call, who: u32, what: Part, a: u32, data: *const c_void) -> u32 {
        let game = call.game();
        match (who, what) {
            (part::ANIMATION_BASE, Part::BeginAgain) => {
                self.is_in_danger.set(false);
                self.is_vetoed.set(false);
                for (motion, name) in self.motions.iter().zip(MOTIONS) {
                    motion.set(call.host.motion_named(name.as_ptr(), true));
                }
                call.ask(Deed::ReadyMotions, 0, 0);
                game.own.add_signal(self.motions[TORSO_ATTACK].get(), 0.5, HIT_SIGNAL);
            }
            (part::ANIMATION_BASE, Part::Controls) if a == part::ANIMATION => {
                ENDS.into_iter().for_each(|end| game.listen(who, end));
                self.switch(call);
            }
            (part::ANIMATION_BASE, Part::ControlsNoMore) if a == part::ANIMATION => {
                ENDS.into_iter().for_each(|end| game.stop_listening(who, end));
            }
            (part::ANIMATION_BASE, Part::Hear) => self.hear(a, unsafe { news(a, event::ANIMATION_SIGNAL, data) }, call),
            (part::ANIMATION_BASE, Part::Update) => return NOT_MINE,

            (part::DIRECTION_BASE, Part::BeginAgain) => {
                call.ask(Deed::ReadyHead, 0, 0);
                if let Some(body) = game.turned() {
                    self.head.turn_as(body);
                }
            }
            (part::DIRECTION_BASE, Part::Update) if a == 0 => {
                let turned = f32::from_bits(call.ask(Deed::HeadTurned, 0, 0));
                self.head.look(game.heading() + turned);
            }

            (part::CUSTOM, Part::BeginAgain) => {
                self.stage.set(0);
                self.let_go.set(0);
            }
            (part::CUSTOM, Part::MayStart) => return self.may_pull(call).into(),
            (part::CUSTOM, Part::Start) => self.prepare(call),
            (part::CUSTOM, Part::Stop) => self.end(call),
            (part::CUSTOM, Part::Hear) if a == event::ANIMATION_END => self.go_on(call),

            (part::ANIMATION_BASE | part::DIRECTION_BASE | part::CUSTOM, _) => {}
            _ => return NOT_MINE,
        }
        0
    }

    // ---- animations: legs and torso have their own --------------------------------------

    /// `select_legs_animation`: it always steals, forwards when it stands.
    fn select_legs(&self, call: &Call) {
        let game = call.game();
        let way = game.direction_of_way().map_or(0, |way| way_of(way, game.heading()));
        let Some(animation) = game.animation(part::ANIMATION_BASE) else { return };
        let (legs, motion) = (&animation.legs, self.motions[way].get());
        if legs.motion.get() != motion {
            legs.is_actual.set(false);
        }
        legs.motion.set(motion);
    }

    /// `select_torso_animation`
    fn select_torso(&self, call: &Call) {
        let Some(animation) = call.game().animation(part::ANIMATION_BASE) else { return };
        let fires = self.fires(call);
        let motion = self.motions[if fires { TORSO_ATTACK } else { TORSO }].get();
        if fires || animation.torso.motion.get() != motion {
            animation.torso.motion.set(motion);
            animation.torso.is_actual.set(false);
        }
    }

    /// Whom it sees, if that is its enemy
    fn seen_enemy(&self, call: &Call) -> Option<Somebody> {
        call.host.enemy().filter(|_| call.host.is(Ask::SeesEnemy, 0))
    }

    /// `can_psy_fire`
    fn fires(&self, call: &Call) -> bool {
        let now = call.host.now;
        let sees = || self.seen_enemy(call).is_some_and(|enemy| aims(call.host.place(), call.host.place_of(Place::Feet, enemy), self.head.yaw()));
        let fires = self.fired.get().wrapping_add(FIRE_DELAY) <= now && sees();
        if fires {
            self.fired.set(now);
        }
        fires
    }

    /// `CControllerAnimation::on_event`
    fn hear(&self, what: u32, signal: Option<Signal>, call: &Call) {
        let game = call.game();
        match what {
            event::ANIMATION_END => {
                game.start_motion(true);
                game.own.end_strike();
            }
            event::TORSO_END => self.select_torso(call),
            event::LEGS_END => self.select_legs(call),
            _ => {
                let Some(signal) = signal.filter(|signal| signal.id == HIT_SIGNAL) else { return };
                if signal.motion == self.motions[TORSO_ATTACK].get() {
                    self.fire(call);
                } else {
                    game.strike(signal.motion, signal.share);
                }
            }
        }
    }

    /// `on_switch_controller`
    fn switch(&self, call: &Call) {
        if self.is_in_danger.get() {
            self.select_torso(call);
            self.select_legs(call);
        } else {
            call.game().start_motion(true);
        }
    }

    /// `draw_fire_particles`, `play_control_sound_hit`
    fn fire(&self, call: &Call) {
        let Some(enemy) = self.seen_enemy(call) else { return };
        let head = call.host.place_of(Place::Head, call.me);
        let way = direction_to(head, call.host.place_of(Place::Head, enemy), -0.5);
        call.shows(self.settings.get().hit_particles, head, way, Shown::Once).leave();

        let mut place = call.host.place_of(Place::Feet, enemy);
        place.y += 1.5;
        if let Some(Sounds { hit, .. }) = self.sounds.get() {
            stop(hit);
            // SAFETY: it has just been seen.
            unsafe { hit.play_from(enemy.cast_mut(), &place, 0) };
        }
    }

    // ---- the attack that pulls the player -----------------------------------------------

    /// `check_start_conditions`
    fn may_pull(&self, call: &Call) -> bool {
        const WHO: u32 = part::CUSTOM;
        let game = call.game();
        !game.is_active(WHO)
            && !game.is_body_taken()
            && !call.is(Deed::IsPlayerPulled)
            && call.is(Deed::SeesPlayer)
            && self.let_go.get().wrapping_add(self.settings.get().tube_delay) < call.host.now
            && !(call.host.place().distance_to(call.actor().1) < self.least_distance.get())
    }

    fn play_stage(&self, stage: usize, call: &Call) {
        self.stage.set(stage);
        call.game().play(part::CUSTOM, self.motions[FIRST_STAGE + stage].get());
    }

    fn play_around(&self, call: &Call, which: impl Fn(&Sounds) -> &Sound) {
        if let Some(sounds) = self.sounds.get() {
            // SAFETY: that is the player.
            unsafe { which(sounds).play_from(call.actor().0.cast_mut(), &Vec3::ZERO, TWO_D) };
        }
    }

    fn face_player(&self, call: &Call) {
        let game = call.game();
        if let Some(direction) = game.direction(part::CUSTOM) {
            direction.speed.set(3.0);
            direction.heading.set(game.heading_to(call.actor().1));
        }
    }

    /// `activate`
    fn prepare(&self, call: &Call) {
        const WHO: u32 = part::CUSTOM;
        let game = call.game();
        game.capture_body(WHO);
        game.listen(WHO, event::ANIMATION_END);
        game.go(WHO, false);
        game.stand(WHO);
        self.face_player(call);
        self.play_stage(0, call);
        self.holds_weapon.set(false);
        self.play_around(call, |sounds| &sounds.prepare);
    }

    /// `deactivate`
    fn end(&self, call: &Call) {
        let game = call.game();
        game.release_body(part::CUSTOM);
        game.stop_listening(part::CUSTOM, event::ANIMATION_END);
        if self.holds_weapon.get() {
            call.ask(Deed::HideWeapon, 0, 0);
        }
        if let Some(Sounds { start, pull, prepare, .. }) = self.sounds.get() {
            [start, pull, prepare].into_iter().for_each(stop);
        }
    }

    /// `on_event`: a motion of the attack is over.
    fn go_on(&self, call: &Call) {
        let stage = self.stage.get() + 1;
        if stage >= 4 {
            call.game().deactivate(part::CUSTOM);
            return;
        }
        self.play_stage(stage, call);
        match stage {
            1 => self.pull(call),
            2 => {
                if let Some(Sounds { start, pull, .. }) = self.sounds.get() {
                    [start, pull].into_iter().for_each(stop);
                }
            }
            _ => self.strike(call),
        }
    }

    /// `death_glide_start`
    fn pull(&self, call: &Call) {
        let game = call.game();
        let may = call.is(Deed::MayPullPlayer)
            && !(call.host.place().distance_to_xz(call.actor().1) < self.least_distance.get() - 2.0)
            && call.is(Deed::SeesPlayer);
        if !may {
            game.deactivate(part::CUSTOM);
            return;
        }
        let mut glimpse = Glimpse { from: Vec3::ZERO, to: Vec3::ZERO, time: 0.0 };
        call.tells(Deed::SeizePlayer, &mut glimpse);
        let (to, push) = glide(glimpse.from, glimpse.to);
        glimpse.to = to;
        glimpse.time = call.host.float(Ask::MotionTime, self.motions[FIRST_STAGE + 1].get());
        call.tells(Deed::PullPlayer, &mut glimpse);
        self.fire(call);
        call.at(Deed::PushPlayer, 0, 0, push);

        if let Some(sounds) = self.sounds.get() {
            stop(&sounds.prepare);
        }
        self.play_around(call, |sounds| &sounds.start);
        self.play_around(call, |sounds| &sounds.pull);
        call.ask(Deed::HideWeapon, 1, 0);
        self.holds_weapon.set(true);
        self.face_player(call);
    }

    /// `death_glide_end`
    fn strike(&self, call: &Call) {
        self.fire(call);
        for (sound, place) in self.sounds.get().iter().flat_map(|sounds| &sounds.ends) {
            // SAFETY: that is the player.
            unsafe { sound.play_from(call.actor().0.cast_mut(), place, TWO_D) };
        }
        call.ask(Deed::HurtPlayer, self.settings.get().tube_damage.to_bits(), 0);
        self.let_go.set(call.host.now);
        call.ask(Deed::LetGoOfPlayer, 0, 0);
    }
}

/// `get_path_rotation`: the legs that fit best to where it goes when it looks somewhere else
fn way_of(way: Vec3, heading: f32) -> usize {
    let target = normalize(-way.h());
    let aside = difference(heading, target);
    let aside = normalize(if on_the_right(target, heading) { -aside } else { aside });
    let mut best = (0, f32::MAX);
    for (i, &angle) in WAYS.iter().enumerate() {
        let away = difference(normalize(angle), aside);
        if away < best.1 {
            best = (i, away);
        }
    }
    best.0
}

/// Does the head look at the enemy?
fn aims(from: Vec3, to: Vec3, head_yaw: f32) -> bool {
    !(difference(head_yaw, normalize(-to.sub(from).h())) > deg2rad(5.0))
}

/// The camera flies almost to the controller, and the body is pushed up and away from it.
fn glide(from: Vec3, to: Vec3) -> (Vec3, Vec3) {
    let way = to.sub(from);
    let end = to.mad(way.normalize(), -min(3.5, way.magnitude() * 0.75));
    let (h, p) = from.sub(end).normalize().hp();
    (end, Vec3::from_hp(h, p + PI_DIV_3))
}

/// `SHeadTurn`: how far the bones turn the head, and how fast
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HeadTurn {
    pub torso: f32,
    pub head: f32,
    pub speed: f32,
}

/// `CControllerDirection::head_look_point`: the head does a third of the turn, the torso two.
fn head_turn(head: Vec3, to: Vec3, heading: f32, turned: f32) -> HeadTurn {
    const HEAD: f32 = PI_DIV_6;
    const TORSO: f32 = PI_DIV_3;
    let yaw = normalize(-to.sub(head).h());
    let away = normalize_signed(yaw - heading).abs();
    let side = if on_the_right(yaw, heading) { 1.0 } else { -1.0 };
    let part = |limit: f32| clamp(limit / (HEAD + TORSO) * away, 0.0, limit) * side;
    let (head, torso) = (part(HEAD), part(TORSO));

    let slowest = deg2rad(10.0);
    let speed = if is_zero((head + torso).abs(), EPS_S) {
        slowest
    } else {
        slowest + PI_MUL_3 * ((turned - (head + torso)).abs() / (2.0 * (HEAD + TORSO)))
    };
    HeadTurn { torso, head, speed }
}

// ---- C interface: src/xrGame/ai/monsters/controller/controller.cpp -------------------------

#[no_mangle]
pub extern "C" fn xr_rs_mutant_controller_forgets(controller: &Controller, whom: Somebody) {
    controller.forget(whom);
}

/// `is_community_friend_overrides`: whom it leaves alone
///
/// # Safety
/// `community` must be a text.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_mutant_controller_likes(controller: &Controller, community: *const c_char) -> bool {
    let community = unsafe { CStr::from_ptr(community) }.to_bytes();
    controller.friends.get().is_some_and(|friends| friends.iter().any(|friend| friend == community))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whom_it_controls() {
        // SAFETY: these are numbers, flags and texts that are not there.
        let controller = Controller::new(unsafe { core::mem::zeroed() });
        let who = [1, 2, 3].map(|i: usize| i as Somebody);
        controller.controlled.borrow_mut().extend(who);
        controller.forget(who[0]);
        assert_eq!(*controller.controlled.borrow(), [who[2], who[1]]);
        controller.forget(who[0]);
        assert_eq!(controller.controlled.borrow().len(), 2);
    }
}
