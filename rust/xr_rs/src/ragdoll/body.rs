//! How the player, people and mutants are bodies: `CCharacterPhysicsSupport`. They walk as a character of the physics until they die.
//! Then a shell takes over, led by a recorded death at first or falling at once, and stiffens. This has the state of all that, what
//! happens when, how hits are shown, which death is played and the weapon that stays in the hand.
//!
//! The game has a [`Body`] in each `CCharacterPhysicsSupport` and reads its first fields. The C interface is
//! `src/xrGame/xr_rs_body.h`. What a body asks the game may come back here or throw, so nothing keeps a reference to it while it asks.

use super::death::{self, dying, feet, push, Blow, Flight, KillPush, Room};
use super::hits::{self, from, Fall, Flinch, Playing, Repeat};
use crate::game_sound::{item_by, item_count_by};
use crate::materials::is_true;
use crate::math::random::Shared;
use crate::math::{Matrix, Vec3};
use crate::stop::until_thrown;
use crate::weather_config::{Config, Section};
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of, take};
use core::ptr::null_mut;
use std::ffi::CString;

/// `BI_NONE`
const NO_BONE: u16 = u16::MAX;
/// How long a hit can be the cause of death, in milliseconds
const HIT_COUNTS: u32 = 1000;
/// How long a body with animations pushes things after somebody asked for it
const PUSHES: u32 = 3000;
/// Steps of the physics to fly back in
const FLIGHT_STEPS: u32 = 10;
/// The longest list or name in a config
const LONGEST: usize = 1024;

/// `CCharacterPhysicsSupport::EType`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Player,
    Person,
    Mutant,
}

/// `CCharacterPhysicsSupport::EState`
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Dead,
    Alive,
    Removed,
}

/// Things of C++: an object, a shell, a part of one, its shape, an animation that plays, and a bone that is held still
pub(super) type Object = *mut c_void;
pub(super) type Shell = *mut c_void;
pub(super) type Part = *mut c_void;
pub(super) type Geometry = *mut c_void;
pub(super) type Blend = *mut c_void;
pub(super) type Fix = *mut c_void;

/// `MotionID`
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion(pub(super) u32);

impl Motion {
    pub(super) const NONE: Motion = Motion(0xffff);

    fn found(self) -> Option<Motion> {
        (self != Motion::NONE).then_some(self)
    }
}

/// `XrRsBodyNow`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Now {
    pub(super) time: u32,
    pub(super) seconds: f32,
    /// How long a step of the physics is
    pub(super) step: f32,
    pub(super) died: u32,
    pub(super) is_alive: bool,
    /// `use_simplified_visual`
    pub(super) is_simple: bool,
}

/// `XrRsBodyHit`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Hit {
    pub(super) who: Object,
    pub(super) dir: Vec3,
    /// On the bone
    pub(super) point: Vec3,
    pub(super) power: f32,
    pub(super) impulse: f32,
    pub(super) kind: u32,
    pub(super) bone: u16,
    pub(super) weapon: u16,
}

/// Who killed somebody, and what with. `XrRsBodyKiller`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Killer {
    pub(super) place: Vec3,
    pub(super) is_player: bool,
    pub(super) has_shotgun: bool,
    /// Looks through a scope.
    pub(super) has_sniper: bool,
    pub(super) has_grenade: bool,
}

/// `hit_animation_global_params`
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Tuning {
    pub(super) power: f32,
    pub(super) turn_power: f32,
    pub(super) least_side: f32,
    pub(super) channel: f32,
    pub(super) block: f32,
    pub(super) weaken: f32,
    pub(super) weaker: f32,
}

/// How much of the screen somebody takes, and how far away they look. `XrRsBodyView`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct View {
    pub(super) size: f32,
    pub(super) least_size: f32,
    pub(super) distance: f32,
    pub(super) always_within: f32,
}

pub(super) type Do<R = ()> = unsafe extern "C-unwind" fn(*mut Body) -> R;
pub(super) type Of<T, R = ()> = unsafe extern "C-unwind" fn(*mut Body, T) -> R;

/// What a body needs of the game. `XrRsBodyGame`
#[repr(C)]
pub struct Game {
    pub(super) random: *const Shared,
    pub(super) now: unsafe extern "C-unwind" fn(*mut Body, &mut Now),
    /// `processing_deactivate`
    pub(super) sleep: Do,
    /// The place is no number: the game stops.
    pub(super) check_place: Do,

    // The model
    pub(super) has_model: Do<bool>,
    pub(super) is_animated: Do<bool>,
    pub(super) root: Do<u16>,
    pub(super) set_root: Of<u16>,
    pub(super) bone_count: Do<u16>,
    pub(super) bone: unsafe extern "C-unwind" fn(*mut Body, *const c_char) -> u16,
    pub(super) parent: Of<u16, u16>,
    /// Where a bone is in the model
    pub(super) bone_place: Of<u16, *const Matrix>,
    pub(super) free_bone: Of<u16>,
    /// `set_callback_overwrite`: the bone does not follow its animation.
    pub(super) overwrite: Of<u16>,
    /// `CalculateBones`: whatever has changed, or only if it is time
    pub(super) pose: Of<bool>,
    pub(super) fix_bone: Of<u16, Fix>,
    pub(super) unfix: unsafe extern "C-unwind" fn(Fix),

    // Animations
    pub(super) motion: unsafe extern "C-unwind" fn(*mut Body, *const c_char) -> Motion,
    pub(super) cycle: unsafe extern "C-unwind" fn(*mut Body, *const c_char),
    /// Mixes an animation in, with a power. Null if it does not play.
    pub(super) flinch: unsafe extern "C-unwind" fn(*mut Body, Motion, u32, f32) -> Blend,
    /// False if it has ended.
    pub(super) playing: unsafe extern "C-unwind" fn(Blend, &mut Playing) -> bool,
    pub(super) set_channel: unsafe extern "C-unwind" fn(*mut Body, u32, f32),
    pub(super) tuning: unsafe extern "C-unwind" fn() -> *const Tuning,
    pub(super) retune: unsafe extern "C-unwind" fn(),
    /// `animation_movement_controlled`
    pub(super) is_moved: Do<bool>,
    pub(super) stop_moving: Do,

    // Somebody who walks
    pub(super) has_character: Do<bool>,
    pub(super) make_character: Do,
    pub(super) drop_character: Do,
    pub(super) wake_character: Do,
    /// To the place of the body
    pub(super) put_character: Do,
    /// `SetVelocity(0)`
    pub(super) halt_character: Do,
    pub(super) character_speed: unsafe extern "C-unwind" fn(*mut Body, &mut Vec3),
    pub(super) hit_character: unsafe extern "C-unwind" fn(*mut Body, &Vec3, f32, u32),
    pub(super) update_character: Of<u32>,
    /// How fast somebody runs
    pub(super) speed: unsafe extern "C-unwind" fn(*mut Body, &mut Vec3),
    /// The two corners of the box of who walks, or of the model
    pub(super) bounds: unsafe extern "C-unwind" fn(*mut Body, bool, &mut Vec3, &mut Vec3),
    /// Finds room: size, center, whether people are no obstacle, whether it may turn
    pub(super) find_room: unsafe extern "C-unwind" fn(*mut Body, &Vec3, &Vec3, bool, bool, &mut Vec3),

    // People
    pub(super) is_wounded: Do<bool>,
    pub(super) is_in_cover: Do<bool>,
    /// The player sits in something.
    pub(super) is_seated: Do<bool>,
    pub(super) killer: unsafe extern "C-unwind" fn(*mut Body, &Hit, &mut Killer),
    pub(super) is_zone: unsafe extern "C-unwind" fn(Object) -> bool,
    pub(super) is_ground: unsafe extern "C-unwind" fn(&Vec3, f32) -> bool,
    /// `in_Hit` with the last hit
    pub(super) hit_again: Do,
    pub(super) has_last_hit: Do<bool>,
    /// `CPHDestroyable`
    pub(super) init_pieces: Do,
    pub(super) break_up: Do,
    pub(super) update_pieces: Of<u32>,
    /// `RespawnInit` of the skeleton and the pieces
    pub(super) forget: Do,

    // Feet, animations that touch things, and one that leads a dead body
    pub(super) make_feet: Do,
    pub(super) drop_feet: Do,
    pub(super) update_feet: Do,
    pub(super) view: unsafe extern "C-unwind" fn(*mut Body, &mut View),
    pub(super) is_seen: Do<bool>,
    /// The animation that stops when it touches something
    pub(super) make_pusher: Do,
    pub(super) update_pusher: Do,
    pub(super) drop_pusher: Do,
    pub(super) lead: unsafe extern "C-unwind" fn(*mut Body, Motion, f32),
    pub(super) play_lead: Do,
    pub(super) is_led: Do<bool>,
    pub(super) update_lead: Do,
    pub(super) drop_lead: Do,

    // The shell of the body
    pub(super) make_skeleton: Do,
    pub(super) has_skeleton: Do<bool>,
    pub(super) drop_skeleton: Do,
    /// The skeleton is the shell now, and takes over.
    pub(super) wear_skeleton: Do,
    /// Of a simple model
    pub(super) make_shell: Do,
    pub(super) has_shell: Do<bool>,
    pub(super) drop_shell: Do,
    pub(super) is_active: Do<bool>,
    pub(super) is_awake: Do<bool>,
    /// Of a simple model: all of it is there and nothing moves. `deactivate_physics_shell` ends that.
    pub(super) lies_still: Do<bool>,
    pub(super) rest: Do,
    pub(super) wake: Do,
    /// `SetDeadBody`, and all that a dead body does not touch
    pub(super) set_dead: Do,
    pub(super) ignore: Do,
    pub(super) collide: Of<bool>,
    pub(super) body_box: unsafe extern "C-unwind" fn(*mut Body, &mut Vec3, &mut Vec3),
    /// Moves the shell to the body, or the body to the shell
    pub(super) shell_to_body: Do,
    pub(super) body_to_shell: Do,
    pub(super) set_ragdoll: Do,
    pub(super) follow_shell: Do,
    pub(super) set_speed: unsafe extern "C-unwind" fn(*mut Body, &Vec3),
    pub(super) resist: Of<f32>,
    pub(super) hit_shell: unsafe extern "C-unwind" fn(*mut Body, &Hit),
    /// Nothing but this body moves, and only through the still world.
    pub(super) freeze_others: Do,
    pub(super) step_world: unsafe extern "C-unwind" fn(),
    pub(super) thaw_others: Do,
    /// The part that a bone belongs to
    pub(super) part_of: Of<u16, Part>,

    // The weapon in the hand
    /// The bones that hold it. False if there is none.
    pub(super) grip: unsafe extern "C-unwind" fn(*mut Body, &mut [i32; 3]) -> bool,
    pub(super) weapon: Do<Object>,
    pub(super) weapon_shell: Of<Object, Shell>,
    pub(super) shell_of: unsafe extern "C-unwind" fn(Object) -> Shell,
    pub(super) drop_weapon_shell: unsafe extern "C-unwind" fn(Shell),
    pub(super) first_part: unsafe extern "C-unwind" fn(Shell) -> Part,
    pub(super) part_bone: unsafe extern "C-unwind" fn(Part) -> u16,
    pub(super) shape_count: unsafe extern "C-unwind" fn(Part) -> u16,
    pub(super) shape: unsafe extern "C-unwind" fn(Part, u16) -> Geometry,
    /// Takes a shape from one part and gives it to another. The other may be null: then it is gone.
    pub(super) move_shape: unsafe extern "C-unwind" fn(Geometry, Part, Part),
    pub(super) shape_place: unsafe extern "C-unwind" fn(Geometry, &mut Matrix),
    pub(super) part_place: unsafe extern "C-unwind" fn(Part, &mut Matrix),
    pub(super) put_part: unsafe extern "C-unwind" fn(Part, &Matrix),
    /// The second goes on as the first moves there
    pub(super) go_along: unsafe extern "C-unwind" fn(Part, Part),
}

/// `character_shell_control`: how hard a body falls, and how it stiffens
#[derive(Default)]
struct Control {
    most_resistance: f32,
    impulse: f32,
    joints_take: f32,
    joints_left: f32,
    up: f32,
    speed: f32,
    before: f32,
    passed: f32,
    can_be_wounded: bool,
    low: f32,
    was_wounded: bool,
}

/// The animations of a kind of hit, and what plays of them
#[derive(Clone, Copy)]
struct Flinches {
    /// Where the body is one: below it, only the legs give way.
    spine: u16,
    all: [(Motion, Blend); show::COUNT],
    /// Until then somebody flinches.
    until: u32,
}

/// What a hit is shown with
mod show {
    pub const FROM_RIGHT: usize = 0;
    pub const FROM_LEFT: usize = 1;
    pub const FROM_AHEAD: usize = 2;
    pub const FROM_BEHIND: usize = 3;
    pub const TURN_RIGHT: usize = 4;
    pub const TURN_LEFT: usize = 5;
    pub const DOWN_LEFT: usize = 6;
    pub const DOWN_RIGHT: usize = 7;
    pub const COUNT: usize = 8;

    pub const NAMES: [&core::ffi::CStr; COUNT] =
        [c"hitf_right17", c"hitf_left17", c"hitfront17", c"hitback17", c"hit_right_shoulder17", c"hit_left_shoulder17", c"hit_downl", c"hit_downr"];
}

/// Why somebody dies, in the order they are asked about
#[derive(Clone, Copy, PartialEq)]
enum Cause {
    /// Shot in the head while running at the player
    Running,
    Shotgun,
    Grenade,
    SniperHead,
    SniperBody,
    Head,
}

const CAUSES: [(Cause, &CStr); 6] = [
    (Cause::Running, c"kill_enertion"),
    (Cause::Shotgun, c"kill_shortgun"),
    (Cause::Grenade, c"kill_grenade"),
    (Cause::SniperHead, c"kill_sniper_headshot"),
    (Cause::SniperBody, c"kill_sniper_body"),
    (Cause::Head, c"kill_headshot"),
];

/// Animations to choose from
type Choice = Vec<Motion>;

/// `death_anims`
#[derive(Default)]
struct Deaths {
    /// For each cause, by where the hit comes from
    causes: Vec<[Choice; from::COUNT as usize]>,
    others: Choice,
}

/// The weapon that a dead hand holds: its shapes belong to the hand.
#[derive(Default)]
struct Held {
    shapes: Vec<Geometry>,
    fixes: Vec<Fix>,
}

/// `CCharacterPhysicsSupport`. The game reads the first fields: `XrRsBody`
#[repr(C)]
pub struct Body {
    game: &'static Game,
    /// Of the object
    pub(super) place: *mut Matrix,
    /// The weapon that a dead hand holds
    pub(super) weapon: Object,
    pub(super) kind: Kind,
    pub(super) state: State,
    /// What hits by things do to it
    pub(super) fall_damage: f32,
    /// `fl_specific_bonce_demager`
    pub(super) has_fall_damage: bool,
    /// `fl_use_hit_anims`
    pub(crate) flinches: bool,
    /// `fl_death_anim_on`: it falls freely.
    pub(crate) is_free: bool,
    pub(super) has_feet: bool,

    /// `fl_skeleton_in_shell`
    wears_skeleton: bool,
    /// `fl_block_hit`
    blocks_hits: bool,
    pub(super) has_pusher: bool,
    pushes_until: u32,
    hit_until: u32,
    control: Control,
    hits: Flinches,
    deaths: Deaths,
    hand: Part,
    held: Held,
}

const _: () = assert!(
    size_of::<Game>() == 104 * 8
        && size_of::<Now>() == 20
        && size_of::<Hit>() == 48
        && size_of::<Killer>() == 16
        && size_of::<Tuning>() == 28
        && size_of::<View>() == 16
        && size_of::<Body>() == 336
        && offset_of!(Body, has_feet) == 39
);

/// Asks the game something about a body, or tells it something.
macro_rules! game {
    ($b:expr, $what:ident $(, $arg:expr)*) => {
        ((*$b).game.$what)($($arg),*)
    };
}

/// Asks for something that the game writes to a place.
macro_rules! get {
    ($b:expr, $what:ident $(, $arg:expr)*) => {{
        let mut answer = Default::default();
        game!($b, $what $(, $arg)*, &mut answer);
        answer
    }};
}

unsafe fn now(b: *mut Body) -> Now {
    get!(b, now, b)
}

unsafe fn at(b: *mut Body) -> Vec3 {
    (*(*b).place).c
}

unsafe fn random(b: *mut Body) -> &'static Shared {
    &*(*b).game.random
}

// ---- flinching -----------------------------------------------------------------------------

/// `SetupHitMotions`
unsafe fn learn_flinches(b: *mut Body) {
    game!(b, retune);
    for (i, name) in show::NAMES.iter().enumerate() {
        (*b).hits.all[i] = (game!(b, motion, b, name.as_ptr()), null_mut());
    }
    (*b).hits.spine = game!(b, bone, b, c"bip01_spine1".as_ptr());
}

/// `play_cycle`
unsafe fn play(b: *mut Body, what: usize, channel: u32, power: f32) {
    let (motion, blend) = (*b).hits.all[what];
    let tuning = *game!(b, tuning);
    let mut playing = Playing::default();
    let plays = !blend.is_null() && game!(b, playing, blend, &mut playing);
    let mut repeat = Repeat {
        plays: plays.into(),
        time: playing.time,
        total: playing.total,
        block: tuning.block,
        weaken: tuning.weaken,
        weaker: tuning.weaker,
        power,
        starts: 0,
    };
    repeat.decide();
    if repeat.starts == 0 {
        return;
    }
    let blend = game!(b, flinch, b, motion, channel, repeat.power);
    if !blend.is_null() {
        (*b).hits.all[what].1 = blend;
    }
}

/// `PlayHitMotion`
unsafe fn flinch(b: *mut Body, hit: &Hit) {
    let spine = (*b).hits.spine;
    if hit.bone >= game!(b, bone_count, b) || spine == NO_BONE {
        return;
    }
    let tuning = *game!(b, tuning);
    let mut f = Flinch {
        pose: *(*b).place,
        spine: *game!(b, bone_place, b, spine),
        bone: *game!(b, bone_place, b, hit.bone),
        point: hit.point,
        dir: hit.dir,
        power: tuning.power,
        turn_power: tuning.turn_power,
        least_side: tuning.least_side,
        right: 0,
        turn: 0.0,
        side: 0,
        side_power: 0.0,
        front: 0,
        front_power: 0.0,
    };
    f.decide();
    let is_right = f.right != 0;
    play(b, if is_right { show::DOWN_RIGHT } else { show::DOWN_LEFT }, 3, 1.0);
    if is_below(b, spine, hit.bone) {
        play(b, if is_right { show::TURN_RIGHT } else { show::TURN_LEFT }, 2, f.turn);
        match f.side {
            1 => play(b, show::FROM_RIGHT, 2, f.side_power),
            2 => play(b, show::FROM_LEFT, 2, f.side_power),
            _ => {}
        }
        play(b, if f.front != 0 { show::FROM_AHEAD } else { show::FROM_BEHIND }, 2, f.front_power);
        game!(b, set_channel, b, 2, tuning.channel);
    }
    let mut playing = Vec::with_capacity(show::COUNT);
    for (_, blend) in (*b).hits.all {
        let mut one = Playing::default();
        if !blend.is_null() && game!(b, playing, blend, &mut one) {
            playing.push(one);
        }
    }
    (*b).hits.until = hits::end(&playing, now(b).time, (*b).hits.until);
}

/// `find_in_parents`: whether a bone is `top` or below it. The root counts as nothing.
unsafe fn is_below(b: *mut Body, top: u16, mut bone: u16) -> bool {
    let mut is = false;
    while bone != NO_BONE {
        let parent = game!(b, parent, b, bone);
        if bone == top && parent != NO_BONE {
            is = true;
        }
        bone = parent;
    }
    is
}

// ---- which way they die --------------------------------------------------------------------

/// `rnd_motion::setup`
unsafe fn choice(b: *mut Body, list: &[u8]) -> Choice {
    let motion = |i| {
        let name = CString::new(item_by(list, i, LONGEST, b',')).unwrap_or_default();
        game!(b, motion, b, name.as_ptr())
    };
    (0..item_count_by(list, b',')).map(motion).collect()
}

/// `death_anims::setup`. Those for no cause are never forgotten.
unsafe fn learn_deaths(b: *mut Body, from: &Section) {
    let mut causes = Vec::with_capacity(CAUSES.len());
    for (_, key) in CAUSES {
        let line = from.ask_text(key, false).map_or(&b""[..], CStr::to_bytes);
        let count = item_count_by(line, b'/');
        let mut ways: [Choice; from::COUNT as usize] = Default::default();
        for (i, way) in ways.iter_mut().enumerate().take(count) {
            *way = choice(b, item_by(line, i, LONGEST, b'/'));
        }
        causes.push(ways);
    }
    (*b).deaths.causes = causes;
    if let Some(list) = from.ask_text(c"random_death_animations", false) {
        let mut others = choice(b, list.to_bytes());
        (*b).deaths.others.append(&mut others);
    }
}

unsafe fn choose(b: *mut Body, choice: &Choice) -> Option<Motion> {
    if choice.is_empty() {
        return None;
    }
    choice[random(b).rand_i_range(0, choice.len() as i32) as usize].found()
}

/// `is_bone_head`
unsafe fn is_head(b: *mut Body, bone: u16) -> bool {
    let head = game!(b, bone, b, c"bip01_head".as_ptr());
    bone != NO_BONE && game!(b, bone, b, c"bip01_neck".as_ptr()) == bone || is_below(b, head, bone)
}

/// `death_anims::motion`: the animation, and how far it is turned to fit the hit
unsafe fn death_of(b: *mut Body, hit: &Hit) -> (Option<Motion>, f32) {
    let killer: Killer = get!(b, killer, b, hit);
    let mut angle = 0.0;
    if killer.is_player && !(*b).deaths.causes.is_empty() {
        for (i, (cause, _)) in CAUSES.into_iter().enumerate() {
            if let Some(motion) = death_by(b, hit, &killer, cause, i, &mut angle) {
                return (Some(motion), angle);
            }
        }
    }
    (choose(b, &(*b).deaths.others), 0.0)
}

/// `type_motion::predicate`
unsafe fn death_by(b: *mut Body, hit: &Hit, killer: &Killer, cause: Cause, i: usize, angle: &mut f32) -> Option<Motion> {
    let is_far = |most| hits::is_far(killer.place, &*(*b).place, &*game!(b, bone_place, b, hit.bone), hit.point, most);
    let mut side = || {
        let place = *(*b).place;
        let mut fall = Fall { dir: hit.dir, right: place.i, ahead: place.k, angle: *angle, ..Default::default() };
        fall.decide(random(b));
        *angle = fall.angle;
        fall.from
    };
    let fits = match cause {
        Cause::Running => {
            is_head(b, hit.bone)
                && (*b).kind != Kind::Mutant
                && hits::runs_at(get!(b, speed, b), at(b), killer.place)
                && side() == from::FRONT
                && !is_far(30.0)
        }
        Cause::Shotgun => killer.has_shotgun && !is_far(20.0),
        Cause::Grenade => hit.kind == super::kind::EXPLOSION || killer.has_grenade,
        Cause::SniperHead => is_head(b, hit.bone) && killer.has_sniper,
        Cause::SniperBody => killer.has_sniper && !is_head(b, hit.bone),
        Cause::Head => is_head(b, hit.bone),
    };
    if !fits {
        return None;
    }
    let from = if cause == Cause::Running { from::FRONT } else { side() };
    choose(b, &(&(*b).deaths.causes)[i][from as usize])
}

// ---- the weapon in the hand ----------------------------------------------------------------

/// `bone_chain_disable`: the bones from one up to a part of the body no longer follow their animation.
unsafe fn hold_still(b: *mut Body, mut bone: u16, end: u16) {
    while bone != end && bone != game!(b, root, b) {
        let fix = game!(b, fix_bone, b, bone);
        if !fix.is_null() {
            (*b).held.fixes.push(fix);
        }
        bone = game!(b, parent, b, bone);
    }
}

unsafe fn unfix_bones(b: *mut Body) {
    for fix in take(&mut (*b).held.fixes) {
        game!(b, unfix, fix);
    }
}

/// `AddActiveWeaponCollision`
unsafe fn hold_weapon(b: *mut Body) {
    let mut bones = [-1; 3];
    if (*b).kind != Kind::Person || !game!(b, grip, b, &mut bones) {
        return;
    }
    let [left, right, right2] = bones;
    if right == -1 {
        return;
    }
    let weapon = game!(b, weapon, b);
    let shell = game!(b, weapon_shell, b, weapon);
    let hand = game!(b, part_of, b, right as u16);
    let hand_bone = game!(b, part_bone, hand);
    hold_still(b, right as u16, hand_bone);
    let holding = death::holding(left, right, right2);
    if holding & 1 != 0 {
        let end = game!(b, part_bone, game!(b, part_of, b, left as u16));
        hold_still(b, left as u16, end);
    }
    if holding & 2 != 0 {
        hold_still(b, right2 as u16, hand_bone);
    }
    let part = game!(b, first_part, shell);
    let shapes: Vec<_> = (0..game!(b, shape_count, part)).map(|i| game!(b, shape, part, i)).collect();
    for &shape in &shapes {
        game!(b, move_shape, shape, part, hand);
    }
    (*b).held.shapes = shapes;
    ((*b).hand, (*b).weapon) = (hand, weapon);
    game!(b, drop_weapon_shell, shell);
}

/// `RemoveActiveWeaponCollision`: the weapon has a shell of its own and falls out of the hand.
unsafe fn let_weapon_go(b: *mut Body) {
    let shapes = take(&mut (*b).held.shapes);
    let (hand, weapon) = ((*b).hand, (*b).weapon);
    let part = game!(b, first_part, game!(b, shell_of, weapon));
    if let Some(&first) = shapes.first() {
        let held: Matrix = get!(b, shape_place, first);
        let own: Matrix = get!(b, shape_place, game!(b, shape, part, 0));
        let place: Matrix = get!(b, part_place, part);
        game!(b, put_part, part, &death::dropped(&held, &own, &place));
    }
    for shape in shapes {
        game!(b, move_shape, shape, hand, null_mut());
    }
    game!(b, go_along, hand, part);
    ((*b).hand, (*b).weapon) = (null_mut(), null_mut());
    unfix_bones(b);
}

// ---- how a body falls ----------------------------------------------------------------------

/// `CollisionCorrectObjPos`: moves the body, or who walks, to where there is room.
unsafe fn find_room(b: *mut Body, walks: bool) {
    let mut room = Room { position: at(b), is_body: (!walks && game!(b, has_shell, b)).into(), ..Default::default() };
    if room.is_body != 0 {
        game!(b, body_box, b, &mut room.least, &mut room.most);
        game!(b, collide, b, false);
    } else {
        game!(b, bounds, b, walks, &mut room.least, &mut room.most);
    }
    room.decide();
    let passes_people = !touches_people(b) && !walks;
    let mut found = Vec3::ZERO;
    game!(b, find_room, b, &room.size, &room.center, passes_people, !walks, &mut found);
    (*(*b).place).c = found.sub(room.shift);
    if game!(b, has_shell, b) {
        game!(b, collide, b, true);
    }
}

/// `DoCharacterShellCollide`: who lay wounded is no obstacle.
unsafe fn touches_people(b: *mut Body) -> bool {
    (*b).kind != Kind::Person || !game!(b, is_wounded, b)
}

/// `TestForWounded`: somebody whose hips are near the ground lay wounded.
unsafe fn look_if_wounded(b: *mut Body) {
    (*b).control.was_wounded = false;
    if !(*b).control.can_be_wounded {
        return;
    }
    game!(b, pose, b, false);
    let hips = game!(b, bone, b, c"bip01_pelvis".as_ptr());
    let place = (*(*b).place).mul(&*game!(b, bone_place, b, hips));
    (*b).control.was_wounded = game!(b, is_ground, &place.c, (*b).control.low);
}

/// `destroy_animation_collision`
unsafe fn stop_pushing(b: *mut Body) {
    if take(&mut (*b).has_pusher) {
        game!(b, drop_pusher, b);
    }
    (*b).pushes_until = u32::MAX;
}

unsafe fn drop_feet(b: *mut Body) {
    if take(&mut (*b).has_feet) {
        game!(b, drop_feet, b);
    }
}

unsafe fn make_feet(b: *mut Body) {
    game!(b, make_feet, b);
    (*b).has_feet = true;
}

/// `CreateShell`: the shell takes over from who walked. How fast that was; nothing if there is a shell already.
unsafe fn become_body(b: *mut Body) -> Vec3 {
    stop_pushing(b);
    let is_moved = game!(b, is_moved, b);
    let root = game!(b, root, b);
    if is_moved {
        game!(b, stop_moving, b);
        game!(b, overwrite, b, root);
    }
    // The hips lead the shell, but the animations begin at the root.
    let has_hips = (*b).kind != Kind::Mutant;
    let hips = if has_hips { game!(b, bone, b, c"bip01_pelvis".as_ptr()) } else { root };
    let lead_from = |bone| {
        if has_hips {
            game!(b, set_root, b, bone);
        }
    };
    lead_from(hips);
    if !game!(b, has_skeleton, b) {
        game!(b, make_skeleton, b);
    }
    if (*b).kind == Kind::Player && (game!(b, is_seated, b) || (*b).state == State::Removed) {
        return Vec3::ZERO;
    }

    lead_from(root);
    for bone in (0..game!(b, bone_count, b)).rev() {
        game!(b, free_bone, b, bone);
    }
    if is_moved {
        game!(b, overwrite, b, root);
    }
    game!(b, pose, b, true);
    lead_from(hips);
    if game!(b, has_shell, b) {
        return Vec3::ZERO;
    }

    let speed = get!(b, character_speed, b);
    game!(b, drop_character, b);
    game!(b, wear_skeleton, b);
    if is_moved {
        game!(b, overwrite, b, root);
    }
    if !touches_people(b) {
        game!(b, set_dead, b);
    }
    lead_from(root);
    game!(b, pose, b, true);
    lead_from(hips);
    ((*b).is_free, (*b).state, (*b).wears_skeleton) = (false, State::Dead, true);
    game!(b, ignore, b);
    hold_weapon(b);
    speed
}

/// `FlyTo`: finding room moved the body. It flies back until it touches something.
unsafe fn fly(b: *mut Body, way: Vec3) {
    let mut flight = Flight { step: now(b).step, way, ..Default::default() };
    flight.decide();
    if flight.flies == 0 {
        return;
    }
    game!(b, freeze_others, b);
    for _ in 0..FLIGHT_STEPS {
        game!(b, set_speed, b, &flight.speed);
        game!(b, step_world);
    }
    game!(b, thaw_others, b);
}

/// `EndActivateFreeShell`: `was` is where it was before, `speed` how fast it went.
unsafe fn fall(b: *mut Body, who: Object, was: Vec3, speed: Vec3) {
    find_room(b, false);
    game!(b, shell_to_body, b);
    fly(b, was.sub(at(b)));
    let speed = death::start_speed(speed, (*b).control.speed, game!(b, is_zone, who));
    game!(b, set_speed, b, &speed);
    game!(b, body_to_shell, b);
    game!(b, pose, b, true);
}

/// `ActivateShell`
unsafe fn fall_down(b: *mut Body) {
    game!(b, check_place, b);
    let was = at(b);
    let speed = become_body(b);
    if !game!(b, has_shell, b) {
        return;
    }
    fall(b, null_mut(), was, speed);
    game!(b, wake, b);
    game!(b, set_speed, b, &Vec3::new(0.0, -1.0, 0.0));
}

/// `KillHit`
unsafe fn kill(b: *mut Body, hit: *mut Hit) {
    look_if_wounded(b);
    let was = at(b);
    let speed = become_body(b);
    if !game!(b, has_shell, b) {
        return;
    }
    let (motion, angle) = death_of(b, &*hit);
    match motion.filter(|_| (*b).kind != Kind::Person || !(game!(b, is_wounded, b) || game!(b, is_in_cover, b))) {
        Some(motion) => game!(b, lead, b, motion, angle),
        None => drop_feet(b),
    }
    if game!(b, is_led, b) {
        game!(b, play_lead, b);
    }
    let control = &(*b).control;
    (*hit).impulse = death::fatal_impulse((*hit).impulse, (*hit).kind, control.impulse, control.was_wounded);
    if !game!(b, is_led, b) {
        fall(b, (*hit).who, was, speed);
        (*b).blocks_hits = true;
    }
}

/// `UpdateDeathAnims`: the recorded death is over.
unsafe fn let_loose(b: *mut Body) {
    if !(*b).is_free && !game!(b, is_led, b) {
        drop_feet(b);
        game!(b, cycle, b, c"death_init".as_ptr());
        (*b).is_free = true;
    }
}

/// `UpdateFrictionAndJointResistanse`
unsafe fn stiffen(b: *mut Body) {
    let c = &mut (*b).control;
    let resistance;
    (c.joints_left, resistance) = death::stiffen(c.joints_left, c.passed, c.joints_take, c.most_resistance);
    game!(b, resist, b, resistance);
}

unsafe fn create_character(b: *mut Body) {
    if !game!(b, has_character, b) {
        find_room(b, true);
        game!(b, make_character, b);
    }
}

// ---- the C interface -----------------------------------------------------------------------

/// # Safety
/// Like all that follow: `b` is a body, and `game` stays.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_body_make(b: *mut Body, game: &'static Game, place: *mut Matrix, kind: Kind) {
    b.write(Body {
        game,
        place,
        weapon: null_mut(),
        kind,
        state: State::Alive,
        fall_damage: 1.0,
        has_fall_damage: false,
        flinches: true,
        is_free: false,
        has_feet: false,
        wears_skeleton: false,
        blocks_hits: false,
        has_pusher: false,
        pushes_until: u32::MAX,
        hit_until: u32::MAX,
        control: Control { speed: 1.0, ..Default::default() },
        hits: Flinches { spine: NO_BONE, all: [(Motion::NONE, null_mut()); show::COUNT], until: 0 },
        deaths: Deaths::default(),
        hand: null_mut(),
        held: Held::default(),
    });
}

#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_drop(b: *mut Body) {
    if (*b).wears_skeleton {
        game!(b, drop_skeleton, b);
    }
    unfix_bones(b);
    b.drop_in_place();
}

/// `in_Load`
#[no_mangle]
pub unsafe extern "C" fn xr_rs_body_load(b: *mut Body, config: &Config, section: *const c_char) {
    until_thrown(|| {
        let from = Section::new(config, CStr::from_ptr(section));
        let c = &mut (*b).control;
        c.most_resistance = from.float(c"ph_skeleton_hinger_factor1");
        c.joints_take = from.float(c"ph_skeleton_ddelay");
        c.joints_left = c.joints_take;
        c.impulse = from.float(c"ph_skel_fatal_impulse_factor");
        c.can_be_wounded = is_true(from.text(c"ph_character_have_wounded_state"));
        c.low = from.float(c"ph_pelvis_factor_low_pose_detect");
        c.up = from.float_if(c"ph_skel_shot_up_factor").unwrap_or(c.up);
        c.speed = from.float_if(c"ph_after_death_velocity_factor").unwrap_or(c.speed);
        // It asks for one line and reads another.
        let has_own = from.ask_text(c"bonce_damage_factor", false).is_some();
        let damage = if has_own { from } else { from.other(c"collision_damage") };
        (*b).has_fall_damage = true;
        (*b).fall_damage = damage.float(c"bonce_damage_factor_for_objects");
    });
}

/// Learns its animations, for `in_NetSpawn` and `in_ChangeVisual`.
#[no_mangle]
pub unsafe extern "C" fn xr_rs_body_learn(b: *mut Body, config: &Config, section: *const c_char) {
    until_thrown(|| learn_deaths(b, &Section::new(config, CStr::from_ptr(section))));
}

/// `in_NetSpawn`, before `CPHSkeleton::Spawn`. False if the model is simple: then that is all.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_appear(b: *mut Body) -> bool {
    let now = now(b);
    if now.is_simple {
        (*b).is_free = true;
        game!(b, pose, b, true);
        find_room(b, false);
        game!(b, make_shell, b);
        game!(b, pose, b, true);
        return false;
    }
    game!(b, init_pieces, b);
    if !now.is_alive && (*b).kind == Kind::Person {
        game!(b, cycle, b, c"waunded_1_idle_0".as_ptr());
    } else if !now.is_alive || !game!(b, is_moved, b) {
        // Some mutants have no other animation when they appear.
        game!(b, cycle, b, c"death_init".as_ptr());
    }
    game!(b, pose, b, true);
    true
}

/// `in_NetSpawn`, after `CPHSkeleton::Spawn`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_appeared(b: *mut Body) {
    game!(b, wake_character, b);
    game!(b, put_character, b);
    game!(b, halt_character, b);
    if (*b).kind != Kind::Player {
        ((*b).has_fall_damage, (*b).fall_damage) = (true, 1.0);
    }
    if (*b).kind == Kind::Person {
        learn_flinches(b);
    }
}

/// `SpawnInitPhysics`. `has_feet`: the model says so. `is_left`: it does not have to find room.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_begin(b: *mut Body, has_feet: bool, is_left: bool) {
    if !now(b).is_alive {
        fall_down(b);
        return;
    }
    if (*b).kind != Kind::Mutant || has_feet {
        make_feet(b);
    }
    if !is_left {
        create_character(b);
    }
}

/// `in_NetDestroy`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_leave(b: *mut Body) {
    game!(b, drop_lead, b);
    game!(b, drop_character, b);
    game!(b, drop_skeleton, b);
    game!(b, drop_shell, b);
    (*b).wears_skeleton = false;
    game!(b, forget, b);
    (*b).state = State::Alive;
    stop_pushing(b);
    drop_feet(b);
}

/// `SetRemoved`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_remove(b: *mut Body) {
    (*b).state = State::Removed;
    if (*b).wears_skeleton {
        if game!(b, has_shell, b) && game!(b, is_awake, b) {
            game!(b, sleep, b);
        }
        game!(b, drop_shell, b);
    } else {
        game!(b, drop_skeleton, b);
        game!(b, sleep, b);
    }
}

/// `in_ChangeVisual`, after [`xr_rs_body_learn`] if the new model has animations
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_change(b: *mut Body) {
    let is_animated = game!(b, is_animated, b);
    if (*b).has_feet {
        drop_feet(b);
        if is_animated {
            make_feet(b);
        }
    }
    stop_pushing(b);
    game!(b, drop_lead, b);
    if is_animated && (*b).kind != Kind::Mutant {
        learn_flinches(b);
    }

    // `RecreateSkeleton`
    if !game!(b, has_shell, b) {
        return;
    }
    if game!(b, has_skeleton, b) {
        game!(b, sleep, b);
        game!(b, drop_skeleton, b);
    }
    let has_model = game!(b, has_model, b);
    if has_model {
        game!(b, make_skeleton, b);
    }
    game!(b, drop_shell, b);
    if has_model {
        fall_down(b);
    }
}

/// `in_Hit`. Changes the hit when it kills.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_hit(b: *mut Body, hit: *mut Hit, kills: bool) {
    let now = now(b);
    (*b).hit_until = now.time.wrapping_add(HIT_COUNTS);
    let mut blow = Blow {
        untouchable: (now.is_simple || (*b).state == State::Removed).into(),
        now: now.time,
        died: now.died,
        alive: now.is_alive.into(),
        kills: kills.into(),
        kind: (*hit).kind,
        damage: (*hit).power,
        blocked: (*b).blocks_hits.into(),
        ..Default::default()
    };
    blow.decide();
    (*b).blocks_hits = blow.blocked != 0;
    if blow.counts == 0 {
        return;
    }
    if blow.breaks != 0 {
        game!(b, break_up, b);
    }
    if blow.is_last != 0 {
        let mut push = KillPush { kind: (*hit).kind, up: (*b).control.up, dir: (*hit).dir };
        push.decide();
        (*hit).dir = push.dir;
    }
    if kills && !game!(b, has_shell, b) {
        kill(b, hit);
    }
    if (*b).flinches && (*b).kind != Kind::Mutant && !(*b).is_free {
        flinch(b, &*hit);
    }
    let has_body = game!(b, has_shell, b) && game!(b, is_active, b);
    match death::pushed(has_body, kills, self::now(b).is_alive) {
        push::WALKER => game!(b, hit_character, b, &(*hit).dir, (*hit).impulse, (*hit).kind),
        push::BODY => game!(b, hit_shell, b, &*hit),
        _ => {}
    }
}

/// `in_Die`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_die(b: *mut Body, by_hit: bool) {
    let now = now(b);
    match death::die((*b).hit_until, now.time, game!(b, has_last_hit, b), now.is_simple, by_hit) {
        dying::FALLS => {
            fall_down(b);
            game!(b, drop_character, b);
        }
        dying::HIT => game!(b, hit_again, b),
        _ => {}
    }
}

/// `in_UpdateCL`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_update(b: *mut Body) {
    if (*b).state == State::Removed {
        return;
    }
    let now = now(b);
    if (*b).has_pusher {
        game!(b, update_pusher, b);
        if now.time > (*b).pushes_until {
            stop_pushing(b);
        }
    }
    let control = &mut (*b).control;
    control.passed = death::time_passed(control.before, now.seconds);
    control.before = now.seconds;
    if game!(b, has_shell, b) {
        game!(b, set_ragdoll, b);
        if game!(b, is_led, b) {
            game!(b, update_lead, b);
        } else {
            game!(b, follow_shell, b);
        }
        let_loose(b);
        stiffen(b);
    } else if (*b).has_feet {
        let view: View = get!(b, view, b);
        let feet = death::feet(view.size, view.least_size, view.distance, view.always_within);
        if feet == feet::YES || feet == feet::IF_SEEN && game!(b, is_seen, b) {
            game!(b, update_feet, b);
        }
    }
}

/// `in_shedule_Update`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_think(b: *mut Body, time: u32) {
    if !now(b).is_simple {
        game!(b, update_pieces, b, time);
    } else if game!(b, has_shell, b) && game!(b, lies_still, b) {
        game!(b, rest, b);
    }
    game!(b, update_character, b, time);
}

/// `create_animation_collision`: somebody asks that it pushes things while an animation moves it.
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_push(b: *mut Body) {
    (*b).pushes_until = now(b).time.wrapping_add(PUSHES);
    if !(*b).has_pusher {
        game!(b, make_pusher, b);
        (*b).has_pusher = true;
    }
}

/// `CreateCharacterSafe`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_walk(b: *mut Body) {
    create_character(b);
}

/// `ForceTransform`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_put(b: *mut Body, place: &Matrix) {
    if !now(b).is_alive {
        return;
    }
    *(*b).place = *place;
    if game!(b, has_character, b) {
        game!(b, wake_character, b);
    }
    find_room(b, true);
    game!(b, put_character, b);
    game!(b, halt_character, b);
}

/// `on_child_shell_activate`: something that it carries falls.
pub(crate) unsafe fn drops(b: *mut Body, thing: Object) {
    if !(*b).weapon.is_null() && (*b).weapon == thing {
        let_weapon_go(b);
    }
}

/// `is_hit_anim_playing`
#[no_mangle]
pub unsafe extern "C-unwind" fn xr_rs_body_is_flinching(b: *mut Body) -> bool {
    now(b).time < (*b).hits.until
}
